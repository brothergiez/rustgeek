use std::fmt;
use std::marker::PhantomData;
use std::time::Duration;

use tokio::time::Instant;

use crate::dialect::Dialect;
use crate::driver::{BoxFuture, Driver, ExecResult};
use crate::error::DbError;
use crate::pool::{Pool, PoolOptions, PooledConnection};
use crate::row::{FromRow, Row};
use crate::statement::{Statement, ToStatement};
use crate::value::Value;

/// A database: a connection pool with a query API.
///
/// `Database` is cheap to clone and is meant to be shared, for example as a
/// singleton service.
///
/// ```ignore
/// #[derive(Deserialize)]
/// struct User {
///     id: i64,
///     email: String,
/// }
///
/// let user: User = db
///     .query("SELECT id, email FROM users WHERE id = $1")
///     .bind(user_id)
///     .fetch_one()
///     .await?;
///
/// let active: Vec<User> = db
///     .query(Select::from("users").filter(col("active").eq(true)))
///     .fetch_all()
///     .await?;
/// ```
#[derive(Clone)]
pub struct Database {
    pool: Pool,
    slow_query_threshold: Option<Duration>,
}

impl Database {
    /// Creates a database without opening any connection yet.
    pub fn new(driver: impl Driver, options: PoolOptions) -> Self {
        Self::from_pool(Pool::new(driver, options))
    }

    /// Creates a database and verifies that it is reachable by opening
    /// `min_connections` connections (at least one).
    pub async fn connect(driver: impl Driver, options: PoolOptions) -> Result<Self, DbError> {
        let database = Self::new(driver, options);
        database.pool.warm_up().await?;
        Ok(database)
    }

    /// Wraps an existing pool.
    pub fn from_pool(pool: Pool) -> Self {
        Self {
            pool,
            slow_query_threshold: None,
        }
    }

    /// Logs statements slower than `threshold` at the `WARN` level.
    pub fn slow_query_threshold(mut self, threshold: Option<Duration>) -> Self {
        self.slow_query_threshold = threshold;
        self
    }

    /// The connection pool.
    pub fn pool(&self) -> &Pool {
        &self.pool
    }

    /// The SQL dialect of the database.
    pub fn dialect(&self) -> Dialect {
        self.pool.dialect()
    }

    /// Prepares a query whose rows decode into `T`.
    ///
    /// `statement` is raw SQL, in the placeholder syntax of the database (`$1` for
    /// PostgreSQL, `?` for MySQL), or a query builder such as
    /// [`Select`](crate::Select).
    pub fn query<T: FromRow>(&self, statement: impl ToStatement) -> Query<'_, T> {
        Query::new(
            Executor::Database(self),
            statement.to_statement(self.dialect()),
        )
    }

    /// Prepares a statement returning untyped [`Row`]s, or nothing, as for
    /// `INSERT`, `UPDATE` and `DELETE` run with [`Query::execute`].
    pub fn sql(&self, statement: impl ToStatement) -> Query<'_, Row> {
        self.query(statement)
    }

    /// Runs one or more `;`-separated statements without parameters.
    pub async fn batch(&self, sql: &str) -> Result<(), DbError> {
        let mut connection = self.pool.acquire().await?;
        let started = Instant::now();
        let result = connection.batch(sql).await;
        self.log(sql, started, &result, |()| 0);
        result
    }

    /// Checks that the database is reachable.
    pub async fn ping(&self) -> Result<(), DbError> {
        let mut connection = self.pool.acquire().await?;
        connection.ping().await
    }

    /// Starts a transaction on a dedicated connection.
    ///
    /// The transaction rolls back unless [`Transaction::commit`] is called.
    pub async fn begin(&self) -> Result<Transaction, DbError> {
        let mut connection = self.pool.acquire().await?;
        connection.batch(self.dialect().begin_transaction()).await?;
        Ok(Transaction {
            connection: Some(connection),
            database: self.clone(),
        })
    }

    /// Runs `work` in a transaction, committing when it returns `Ok` and rolling
    /// back when it returns `Err`.
    ///
    /// ```ignore
    /// let order_id = db
    ///     .transaction(|tx| Box::pin(async move {
    ///         let id: i64 = tx.query("INSERT INTO orders (user_id) VALUES ($1) RETURNING id")
    ///             .bind(user_id)
    ///             .fetch_one()
    ///             .await?;
    ///         tx.sql("UPDATE carts SET checked_out = true WHERE user_id = $1")
    ///             .bind(user_id)
    ///             .execute()
    ///             .await?;
    ///         Ok::<_, DbError>(id)
    ///     }))
    ///     .await?;
    /// ```
    pub async fn transaction<R, E, F>(&self, work: F) -> Result<R, E>
    where
        F: for<'t> FnOnce(&'t mut Transaction) -> BoxFuture<'t, Result<R, E>>,
        E: From<DbError>,
    {
        let mut transaction = self.begin().await?;
        match work(&mut transaction).await {
            Ok(value) => {
                transaction.commit().await?;
                Ok(value)
            }
            Err(error) => {
                if let Err(rollback) = transaction.rollback().await {
                    tracing::warn!(error = %rollback, "failed to roll back a transaction");
                }
                Err(error)
            }
        }
    }

    /// Closes the pool.
    pub fn close(&self) {
        self.pool.close();
    }

    fn log<T>(
        &self,
        sql: &str,
        started: Instant,
        result: &Result<T, DbError>,
        rows: impl FnOnce(&T) -> u64,
    ) {
        let elapsed = started.elapsed();
        let elapsed_ms = elapsed.as_secs_f64() * 1000.0;
        match result {
            Ok(value) => {
                let rows = rows(value);
                if self
                    .slow_query_threshold
                    .is_some_and(|threshold| elapsed >= threshold)
                {
                    tracing::warn!(sql, elapsed_ms, rows, "slow query");
                } else {
                    tracing::debug!(sql, elapsed_ms, rows, "query");
                }
            }
            Err(error) => tracing::debug!(sql, elapsed_ms, %error, "query failed"),
        }
    }
}

impl fmt::Debug for Database {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Database")
            .field("pool", &self.pool)
            .finish_non_exhaustive()
    }
}

/// A database transaction on a dedicated connection.
///
/// Statements run through [`Transaction::query`] and [`Transaction::sql`] are
/// part of the transaction. Dropping a transaction without calling
/// [`Transaction::commit`] rolls it back.
pub struct Transaction {
    connection: Option<PooledConnection>,
    database: Database,
}

impl Transaction {
    /// Prepares a query in this transaction. See [`Database::query`].
    pub fn query<T: FromRow>(&mut self, statement: impl ToStatement) -> Query<'_, T> {
        let statement = statement.to_statement(self.database.dialect());
        Query::new(Executor::Transaction(self), statement)
    }

    /// Prepares an untyped statement in this transaction. See [`Database::sql`].
    pub fn sql(&mut self, statement: impl ToStatement) -> Query<'_, Row> {
        self.query(statement)
    }

    /// Runs `;`-separated statements without parameters in this transaction.
    pub async fn batch(&mut self, sql: &str) -> Result<(), DbError> {
        self.connection()?.batch(sql).await
    }

    /// The SQL dialect of the database.
    pub fn dialect(&self) -> Dialect {
        self.database.dialect()
    }

    /// Commits the transaction.
    pub async fn commit(mut self) -> Result<(), DbError> {
        self.finish("COMMIT").await
    }

    /// Rolls the transaction back.
    pub async fn rollback(mut self) -> Result<(), DbError> {
        self.finish("ROLLBACK").await
    }

    async fn finish(&mut self, sql: &str) -> Result<(), DbError> {
        let mut connection = self.connection.take().ok_or(DbError::PoolClosed)?;
        let result = connection.batch(sql).await;
        if result.is_err() {
            connection.discard();
        }
        result
    }

    fn connection(&mut self) -> Result<&mut PooledConnection, DbError> {
        self.connection.as_mut().ok_or(DbError::PoolClosed)
    }
}

impl Drop for Transaction {
    fn drop(&mut self) {
        let Some(mut connection) = self.connection.take() else {
            return;
        };
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                runtime.spawn(async move {
                    if let Err(error) = connection.batch("ROLLBACK").await {
                        tracing::warn!(%error, "failed to roll back a dropped transaction");
                        connection.discard();
                    }
                });
            }
            Err(_) => connection.discard(),
        }
    }
}

impl fmt::Debug for Transaction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Transaction")
            .field("active", &self.connection.is_some())
            .finish_non_exhaustive()
    }
}

enum Executor<'e> {
    Database(&'e Database),
    Transaction(&'e mut Transaction),
}

/// A prepared query, run with one of its `fetch` methods or [`Query::execute`].
#[must_use = "a query does nothing until it is fetched or executed"]
pub struct Query<'e, T> {
    executor: Executor<'e>,
    statement: Result<Statement, DbError>,
    _row: PhantomData<fn() -> T>,
}

impl<'e, T: FromRow> Query<'e, T> {
    fn new(executor: Executor<'e>, statement: Result<Statement, DbError>) -> Self {
        Self {
            executor,
            statement,
            _row: PhantomData,
        }
    }

    /// Binds the next parameter.
    pub fn bind(mut self, value: impl Into<Value>) -> Self {
        if let Ok(statement) = &mut self.statement {
            statement.bind(value);
        }
        self
    }

    /// Runs the query and decodes every row.
    pub async fn fetch_all(self) -> Result<Vec<T>, DbError> {
        self.rows().await?.into_iter().map(T::from_row).collect()
    }

    /// Runs the query and decodes the first row, failing with
    /// [`DbError::NotFound`] when there is none.
    pub async fn fetch_one(self) -> Result<T, DbError> {
        self.fetch_optional().await?.ok_or(DbError::NotFound)
    }

    /// Runs the query and decodes the first row, if any.
    pub async fn fetch_optional(self) -> Result<Option<T>, DbError> {
        self.rows()
            .await?
            .into_iter()
            .next()
            .map(T::from_row)
            .transpose()
    }

    /// Runs a statement that returns no rows, such as `UPDATE` or `DELETE`.
    pub async fn execute(self) -> Result<ExecResult, DbError> {
        let statement = self.statement?;
        let started = Instant::now();
        let (result, database) = match self.executor {
            Executor::Database(database) => {
                let mut connection = database.pool.acquire().await?;
                (connection.execute(&statement).await, database)
            }
            Executor::Transaction(transaction) => {
                let result = match transaction.connection() {
                    Ok(connection) => connection.execute(&statement).await,
                    Err(error) => Err(error),
                };
                (result, &transaction.database)
            }
        };
        database.log(statement.sql(), started, &result, |result| {
            result.rows_affected()
        });
        result
    }

    async fn rows(self) -> Result<Vec<Row>, DbError> {
        let statement = self.statement?;
        let started = Instant::now();
        let (result, database) = match self.executor {
            Executor::Database(database) => {
                let mut connection = database.pool.acquire().await?;
                (connection.query(&statement).await, database)
            }
            Executor::Transaction(transaction) => {
                let result = match transaction.connection() {
                    Ok(connection) => connection.query(&statement).await,
                    Err(error) => Err(error),
                };
                (result, &transaction.database)
            }
        };
        database.log(statement.sql(), started, &result, |rows| rows.len() as u64);
        result
    }
}

impl<T> fmt::Debug for Query<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sql = self.statement.as_ref().map(Statement::sql).ok();
        f.debug_struct("Query")
            .field("sql", &sql)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde::Deserialize;

    use super::*;
    use crate::expr::col;
    use crate::testing::{MockDriver, MockState};
    use crate::{Select, Update};

    fn database(state: &Arc<MockState>) -> Database {
        Database::new(MockDriver::new(state.clone()), PoolOptions::new())
    }

    fn row(columns: &[&str], values: Vec<Value>) -> Row {
        let columns: Vec<String> = columns.iter().map(|&column| column.to_owned()).collect();
        Row::new(columns.into(), values)
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct User {
        id: i64,
        name: String,
    }

    #[tokio::test]
    async fn fetches_typed_rows() {
        let state = MockState::new();
        let db = database(&state);
        state.push_rows(vec![
            row(&["id", "name"], vec![Value::Int(1), Value::from("Ana")]),
            row(&["id", "name"], vec![Value::Int(2), Value::from("Budi")]),
        ]);

        let users: Vec<User> = db
            .query(Select::from("users").filter(col("active").eq(true)))
            .fetch_all()
            .await
            .unwrap();
        assert_eq!(users.len(), 2);
        assert_eq!(users[1].name, "Budi");
        assert_eq!(
            state.log(),
            [r#"1: query SELECT * FROM "users" WHERE "active" = $1"#]
        );
    }

    #[tokio::test]
    async fn distinguishes_missing_rows() {
        let state = MockState::new();
        let db = database(&state);

        let missing = db
            .query::<User>("SELECT * FROM users WHERE id = $1")
            .bind(9)
            .fetch_one()
            .await;
        assert!(missing.unwrap_err().is_not_found());

        let optional = db
            .query::<User>("SELECT * FROM users WHERE id = $1")
            .bind(9)
            .fetch_optional()
            .await
            .unwrap();
        assert_eq!(optional, None);

        state.push_rows(vec![row(&["count"], vec![Value::Int(42)])]);
        let count: i64 = db
            .query("SELECT COUNT(*) FROM users")
            .fetch_one()
            .await
            .unwrap();
        assert_eq!(count, 42);
    }

    #[tokio::test]
    async fn reports_builder_errors_when_run() {
        let state = MockState::new();
        let db = database(&state);
        let error = db
            .sql(Update::table("users").set("active", false))
            .execute()
            .await
            .unwrap_err();
        assert!(matches!(error, DbError::Build { .. }), "{error}");
        assert!(state.log().is_empty());
    }

    #[tokio::test]
    async fn commits_transactions() {
        let state = MockState::new();
        let db = database(&state);

        let mut tx = db.begin().await.unwrap();
        tx.sql("UPDATE accounts SET balance = balance - $1 WHERE id = $2")
            .bind(10)
            .bind(1)
            .execute()
            .await
            .unwrap();
        tx.commit().await.unwrap();

        assert_eq!(
            state.log(),
            [
                "1: batch BEGIN",
                "1: execute UPDATE accounts SET balance = balance - $1 WHERE id = $2",
                "1: batch COMMIT",
            ]
        );
        assert_eq!(db.pool().num_idle(), 1);
    }

    #[tokio::test]
    async fn rolls_back_failed_work() {
        let state = MockState::new();
        let db = database(&state);
        state.push_rows(Vec::new());
        state.push_error(DbError::Query {
            code: None,
            message: "boom".into(),
        });

        let result = db
            .transaction(|tx| {
                Box::pin(async move {
                    tx.sql("INSERT INTO a DEFAULT VALUES").execute().await?;
                    tx.sql("INSERT INTO b DEFAULT VALUES").execute().await?;
                    Ok::<_, DbError>(())
                })
            })
            .await;
        assert!(result.is_err());
        assert_eq!(state.log().last().unwrap(), "1: batch ROLLBACK");

        let value = db
            .transaction(|tx| {
                Box::pin(async move {
                    tx.sql("DELETE FROM sessions WHERE expired")
                        .execute()
                        .await?;
                    Ok::<_, DbError>(7)
                })
            })
            .await
            .unwrap();
        assert_eq!(value, 7);
        assert_eq!(state.log().last().unwrap(), "1: batch COMMIT");
    }

    #[test]
    fn futures_are_send() {
        fn assert_send<T: Send>(_: T) {}

        let state = MockState::new();
        let db = database(&state);
        assert_send(db.query::<User>("SELECT 1").fetch_all());
        assert_send(db.sql("DELETE FROM a WHERE id = 1").execute());
        assert_send(db.begin());
        assert_send(db.transaction(|tx| {
            Box::pin(async move {
                tx.sql("SELECT 1").execute().await?;
                Ok::<_, DbError>(())
            })
        }));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn rolls_back_dropped_transactions() {
        let state = MockState::new();
        let db = database(&state);

        let tx = db.begin().await.unwrap();
        drop(tx);
        for _ in 0..50 {
            if db.pool().num_idle() == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(state.log(), ["1: batch BEGIN", "1: batch ROLLBACK"]);
        assert_eq!(db.pool().num_idle(), 1);
    }
}
