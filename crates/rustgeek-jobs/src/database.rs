use std::time::Duration;

use rustgeek_core::BoxFuture;
use rustgeek_database::{Database, DbError, Dialect};
use serde::Deserialize;

use crate::queue::QueueError;
use crate::store::{FailedJob, NewJob, QueueSize, QueueStore, ReservedJob, lease_deadline};

/// The default table.
const TABLE: &str = "geek_jobs";

/// A queue in a PostgreSQL or MySQL 8 table. Workers take jobs with
/// `FOR UPDATE SKIP LOCKED`, so they do not wait for each other.
///
/// Create the table once with [`install`](Self::install), or copy its statements
/// into a migration.
///
/// ```no_run
/// use rustgeek_database::Database;
/// use rustgeek_jobs::{DatabaseQueue, Queue, QueueError};
///
/// # async fn example(db: Database) -> Result<(), QueueError> {
/// let store = DatabaseQueue::new(db);
/// store.install().await?;
/// let queue = Queue::new(store);
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct DatabaseQueue {
    db: Database,
    table: String,
}

#[derive(Deserialize)]
struct JobRow {
    id: String,
    name: String,
    payload: String,
    attempts: i64,
    max_attempts: i64,
    timeout_ms: i64,
}

#[derive(Deserialize)]
struct FailedRow {
    id: String,
    name: String,
    payload: String,
    attempts: i64,
    error: String,
    failed_at: i64,
}

#[derive(Deserialize)]
struct SizeRow {
    pending: i64,
    reserved: i64,
    failed: i64,
}

fn failure(error: DbError) -> QueueError {
    QueueError::store(error)
}

/// Times and counts are stored as signed integers.
fn signed(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn unsigned<T: TryFrom<i64> + Default>(value: i64) -> T {
    T::try_from(value).unwrap_or_default()
}

impl DatabaseQueue {
    /// A queue in the table `geek_jobs`.
    pub fn new(db: Database) -> Self {
        Self {
            db,
            table: TABLE.to_owned(),
        }
    }

    /// Uses another table.
    ///
    /// # Panics
    ///
    /// Panics unless the name consists of ASCII letters, digits and `_`, and
    /// starts with a letter.
    #[must_use]
    pub fn table(mut self, table: &str) -> Self {
        assert!(
            table.starts_with(|c: char| c.is_ascii_alphabetic())
                && table.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
            "invalid table name `{table}`"
        );
        self.table = table.to_owned();
        self
    }

    /// The statements creating the table and its index, if they do not exist.
    pub fn schema(&self) -> Vec<String> {
        let table = &self.table;
        let columns = "id VARCHAR(191) PRIMARY KEY, \
             queue VARCHAR(100) NOT NULL, \
             name VARCHAR(191) NOT NULL, \
             payload {text} NOT NULL, \
             attempts BIGINT NOT NULL, \
             max_attempts BIGINT NOT NULL, \
             timeout_ms BIGINT NOT NULL, \
             available_at BIGINT NOT NULL, \
             reserved_until BIGINT NOT NULL, \
             token VARCHAR(191), \
             failed_at BIGINT, \
             error {text}";
        if self.db.dialect() == Dialect::MySql {
            // MySQL cannot create an index only if it is missing.
            let columns = columns.replace("{text}", "LONGTEXT");
            vec![format!(
                "CREATE TABLE IF NOT EXISTS {table} ({columns}, \
                 INDEX {table}_ready (queue, failed_at, available_at)) \
                 DEFAULT CHARSET = utf8mb4"
            )]
        } else {
            let columns = columns.replace("{text}", "TEXT");
            vec![
                format!("CREATE TABLE IF NOT EXISTS {table} ({columns})"),
                format!(
                    "CREATE INDEX IF NOT EXISTS {table}_ready \
                     ON {table} (queue, failed_at, available_at)"
                ),
            ]
        }
    }

    /// Creates the table if it does not exist.
    pub async fn install(&self) -> Result<(), QueueError> {
        for statement in self.schema() {
            self.db.batch(&statement).await.map_err(failure)?;
        }
        Ok(())
    }

    /// Writes `?` placeholders the way the database expects them, and fills in
    /// the table name.
    fn sql(&self, text: &str) -> String {
        let text = text.replace("{table}", &self.table);
        let mut parts = text.split('?');
        let mut sql = parts.next().unwrap_or_default().to_owned();
        for (index, part) in parts.enumerate() {
            sql.push_str(&self.db.dialect().placeholder(index + 1));
            sql.push_str(part);
        }
        sql
    }

    async fn take(&self, queue: &str, now: u64) -> Result<Option<ReservedJob>, DbError> {
        let mut tx = self.db.begin().await?;
        let row: Option<JobRow> = tx
            .query(self.sql(
                "SELECT id, name, payload, attempts, max_attempts, timeout_ms FROM {table} \
                 WHERE queue = ? AND failed_at IS NULL AND available_at <= ? \
                 AND reserved_until <= ? \
                 ORDER BY available_at, id LIMIT 1 FOR UPDATE SKIP LOCKED",
            ))
            .bind(queue)
            .bind(signed(now))
            .bind(signed(now))
            .fetch_optional()
            .await?;
        let Some(row) = row else {
            tx.commit().await?;
            return Ok(None);
        };

        let timeout = Duration::from_millis(unsigned(row.timeout_ms));
        let attempts = row.attempts + 1;
        // The attempt number makes the token of each reservation different.
        let token = format!("{}-{attempts}-{now}", row.id);
        tx.sql(
            self.sql("UPDATE {table} SET attempts = ?, reserved_until = ?, token = ? WHERE id = ?"),
        )
        .bind(attempts)
        .bind(signed(lease_deadline(now, timeout)))
        .bind(token.as_str())
        .bind(row.id.as_str())
        .execute()
        .await?;
        tx.commit().await?;

        Ok(Some(ReservedJob {
            id: row.id,
            name: row.name,
            payload: row.payload,
            attempts: unsigned(attempts),
            max_attempts: unsigned(row.max_attempts),
            timeout,
            token,
        }))
    }
}

impl QueueStore for DatabaseQueue {
    fn push<'a>(&'a self, queue: &'a str, job: NewJob) -> BoxFuture<'a, Result<(), QueueError>> {
        Box::pin(async move {
            let timeout = u64::try_from(job.timeout.as_millis()).unwrap_or(u64::MAX);
            self.db
                .sql(self.sql(
                    "INSERT INTO {table} (id, queue, name, payload, attempts, max_attempts, \
                     timeout_ms, available_at, reserved_until) \
                     VALUES (?, ?, ?, ?, 0, ?, ?, ?, 0)",
                ))
                .bind(job.id)
                .bind(queue)
                .bind(job.name)
                .bind(job.payload)
                .bind(i64::from(job.max_attempts))
                .bind(signed(timeout))
                .bind(signed(job.available_at))
                .execute()
                .await
                .map_err(failure)?;
            Ok(())
        })
    }

    fn reserve<'a>(
        &'a self,
        queue: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<Option<ReservedJob>, QueueError>> {
        Box::pin(async move { self.take(queue, now).await.map_err(failure) })
    }

    fn complete<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let result = self
                .db
                .sql(self.sql("DELETE FROM {table} WHERE queue = ? AND id = ? AND token = ?"))
                .bind(queue)
                .bind(id)
                .bind(token)
                .execute()
                .await
                .map_err(failure)?;
            Ok(result.rows_affected() > 0)
        })
    }

    fn release<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
        available_at: u64,
        error: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let result = self
                .db
                .sql(self.sql(
                    "UPDATE {table} SET available_at = ?, reserved_until = 0, token = NULL, \
                     error = ? WHERE queue = ? AND id = ? AND token = ?",
                ))
                .bind(signed(available_at))
                .bind(error)
                .bind(queue)
                .bind(id)
                .bind(token)
                .execute()
                .await
                .map_err(failure)?;
            Ok(result.rows_affected() > 0)
        })
    }

    fn postpone<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
        available_at: u64,
        error: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let result = self
                .db
                .sql(self.sql(
                    "UPDATE {table} SET attempts = attempts - 1, available_at = ?, \
                     reserved_until = 0, token = NULL, error = ? \
                     WHERE queue = ? AND id = ? AND token = ?",
                ))
                .bind(signed(available_at))
                .bind(error)
                .bind(queue)
                .bind(id)
                .bind(token)
                .execute()
                .await
                .map_err(failure)?;
            Ok(result.rows_affected() > 0)
        })
    }

    fn fail<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
        error: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let result = self
                .db
                .sql(self.sql(
                    "UPDATE {table} SET failed_at = ?, reserved_until = 0, token = NULL, \
                     error = ? WHERE queue = ? AND id = ? AND token = ?",
                ))
                .bind(signed(now))
                .bind(error)
                .bind(queue)
                .bind(id)
                .bind(token)
                .execute()
                .await
                .map_err(failure)?;
            Ok(result.rows_affected() > 0)
        })
    }

    fn failed<'a>(
        &'a self,
        queue: &'a str,
        limit: usize,
    ) -> BoxFuture<'a, Result<Vec<FailedJob>, QueueError>> {
        Box::pin(async move {
            let limit = i64::try_from(limit).unwrap_or(i64::MAX);
            let rows: Vec<FailedRow> = self
                .db
                .query(self.sql(
                    "SELECT id, name, payload, attempts, COALESCE(error, '') AS error, failed_at \
                     FROM {table} WHERE queue = ? AND failed_at IS NOT NULL \
                     ORDER BY failed_at DESC, id LIMIT ?",
                ))
                .bind(queue)
                .bind(limit)
                .fetch_all()
                .await
                .map_err(failure)?;
            Ok(rows
                .into_iter()
                .map(|row| FailedJob {
                    id: row.id,
                    name: row.name,
                    payload: row.payload,
                    attempts: unsigned(row.attempts),
                    error: row.error,
                    failed_at: unsigned(row.failed_at),
                })
                .collect())
        })
    }

    fn retry<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let result = self
                .db
                .sql(self.sql(
                    "UPDATE {table} SET failed_at = NULL, attempts = 0, available_at = ?, \
                     error = NULL WHERE queue = ? AND id = ? AND failed_at IS NOT NULL",
                ))
                .bind(signed(now))
                .bind(queue)
                .bind(id)
                .execute()
                .await
                .map_err(failure)?;
            Ok(result.rows_affected() > 0)
        })
    }

    fn forget<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let result = self
                .db
                .sql(self.sql(
                    "DELETE FROM {table} WHERE queue = ? AND id = ? AND failed_at IS NOT NULL",
                ))
                .bind(queue)
                .bind(id)
                .execute()
                .await
                .map_err(failure)?;
            Ok(result.rows_affected() > 0)
        })
    }

    fn size<'a>(
        &'a self,
        queue: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<QueueSize, QueueError>> {
        Box::pin(async move {
            // `COUNT` is an integer in both databases, unlike `SUM`.
            let row: SizeRow = self
                .db
                .query(self.sql(
                    "SELECT \
                     COUNT(CASE WHEN failed_at IS NULL AND reserved_until <= ? THEN 1 END) \
                     AS pending, \
                     COUNT(CASE WHEN failed_at IS NULL AND reserved_until > ? THEN 1 END) \
                     AS reserved, \
                     COUNT(failed_at) AS failed \
                     FROM {table} WHERE queue = ?",
                ))
                .bind(signed(now))
                .bind(signed(now))
                .bind(queue)
                .fetch_one()
                .await
                .map_err(failure)?;
            Ok(QueueSize {
                pending: unsigned(row.pending),
                reserved: unsigned(row.reserved),
                failed: unsigned(row.failed),
            })
        })
    }
}

/// Failed jobs kept outside the queue that ran them, such as SQS.
///
/// The table is `geek_failed_jobs`. Create it with [`install`](Self::install).
#[derive(Debug, Clone)]
pub struct FailedJobs {
    db: Database,
    table: String,
}

impl FailedJobs {
    /// Failed jobs in `geek_failed_jobs`.
    pub fn new(db: Database) -> Self {
        Self {
            db,
            table: "geek_failed_jobs".to_owned(),
        }
    }

    /// The statements creating the table, if it does not exist.
    pub fn schema(&self) -> Vec<String> {
        let table = &self.table;
        let columns = "id VARCHAR(191) PRIMARY KEY, \
             queue VARCHAR(100) NOT NULL, \
             name VARCHAR(191) NOT NULL, \
             payload {text} NOT NULL, \
             attempts BIGINT NOT NULL, \
             error {text} NOT NULL, \
             failed_at BIGINT NOT NULL";
        if self.db.dialect() == Dialect::MySql {
            let columns = columns.replace("{text}", "LONGTEXT");
            vec![format!(
                "CREATE TABLE IF NOT EXISTS {table} ({columns}, \
                 INDEX {table}_queue (queue, failed_at)) DEFAULT CHARSET = utf8mb4"
            )]
        } else {
            let columns = columns.replace("{text}", "TEXT");
            vec![
                format!("CREATE TABLE IF NOT EXISTS {table} ({columns})"),
                format!("CREATE INDEX IF NOT EXISTS {table}_queue ON {table} (queue, failed_at)"),
            ]
        }
    }

    /// Creates the table if it does not exist.
    pub async fn install(&self) -> Result<(), QueueError> {
        for statement in self.schema() {
            self.db.batch(&statement).await.map_err(failure)?;
        }
        Ok(())
    }

    /// Keeps `job` as failed, replacing an earlier record with the same id.
    pub async fn keep(&self, queue: &str, job: &FailedJob) -> Result<(), QueueError> {
        self.forget(queue, &job.id).await?;
        self.db
            .sql(self.sql(
                "INSERT INTO {table} (id, queue, name, payload, attempts, error, failed_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
            ))
            .bind(job.id.as_str())
            .bind(queue)
            .bind(job.name.as_str())
            .bind(job.payload.as_str())
            .bind(signed(u64::from(job.attempts)))
            .bind(job.error.as_str())
            .bind(signed(job.failed_at))
            .execute()
            .await
            .map_err(failure)?;
        Ok(())
    }

    /// Up to `limit` failed jobs, the most recent first.
    pub async fn list(&self, queue: &str, limit: usize) -> Result<Vec<FailedJob>, QueueError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows: Vec<FailedRow> = self
            .db
            .query(self.sql(
                "SELECT id, name, payload, attempts, error, failed_at FROM {table} \
                 WHERE queue = ? ORDER BY failed_at DESC, id DESC LIMIT ?",
            ))
            .bind(queue)
            .bind(limit)
            .fetch_all()
            .await
            .map_err(failure)?;
        Ok(rows
            .into_iter()
            .map(|row| FailedJob {
                id: row.id,
                name: row.name,
                payload: row.payload,
                attempts: unsigned(row.attempts),
                error: row.error,
                failed_at: unsigned(row.failed_at),
            })
            .collect())
    }

    /// Removes a failed job and returns it.
    pub async fn take(&self, queue: &str, id: &str) -> Result<Option<FailedJob>, QueueError> {
        let row: Option<FailedRow> = self
            .db
            .query(self.sql(
                "SELECT id, name, payload, attempts, error, failed_at FROM {table} \
                 WHERE queue = ? AND id = ?",
            ))
            .bind(queue)
            .bind(id)
            .fetch_optional()
            .await
            .map_err(failure)?;
        let Some(row) = row else {
            return Ok(None);
        };
        if !self.forget(queue, id).await? {
            return Ok(None);
        }
        Ok(Some(FailedJob {
            id: row.id,
            name: row.name,
            payload: row.payload,
            attempts: unsigned(row.attempts),
            error: row.error,
            failed_at: unsigned(row.failed_at),
        }))
    }

    /// Deletes a failed job. Returns whether there was one.
    pub async fn forget(&self, queue: &str, id: &str) -> Result<bool, QueueError> {
        let result = self
            .db
            .sql(self.sql("DELETE FROM {table} WHERE queue = ? AND id = ?"))
            .bind(queue)
            .bind(id)
            .execute()
            .await
            .map_err(failure)?;
        Ok(result.rows_affected() > 0)
    }

    /// How many failed jobs `queue` holds.
    pub async fn count(&self, queue: &str) -> Result<u64, QueueError> {
        let row: (i64,) = self
            .db
            .query(self.sql("SELECT COUNT(*) FROM {table} WHERE queue = ?"))
            .bind(queue)
            .fetch_one()
            .await
            .map_err(failure)?;
        Ok(unsigned(row.0))
    }

    fn sql(&self, text: &str) -> String {
        let text = text.replace("{table}", &self.table);
        let mut parts = text.split('?');
        let mut sql = parts.next().unwrap_or_default().to_owned();
        for (index, part) in parts.enumerate() {
            sql.push_str(&self.db.dialect().placeholder(index + 1));
            sql.push_str(part);
        }
        sql
    }
}
