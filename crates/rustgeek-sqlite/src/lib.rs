//! SQLite driver for the RustGeek database layer.
//!
//! `rustgeek-sqlite` implements the [`rustgeek_database::driver`] contract on
//! top of [`rusqlite`]. Pooling, transactions, query building and row decoding
//! come from `rustgeek-database`. Statements use `?` placeholders.
//!
//! ```no_run
//! use rustgeek_database::PoolOptions;
//! use serde::Deserialize;
//!
//! #[derive(Deserialize)]
//! struct User {
//!     id: i64,
//!     email: String,
//! }
//!
//! # async fn run() -> Result<(), rustgeek_database::DbError> {
//! let db = rustgeek_sqlite::connect("sqlite:app.db", PoolOptions::new()).await?;
//! let user: User = db
//!     .query("SELECT id, email FROM users WHERE id = ?")
//!     .bind(1)
//!     .fetch_one()
//!     .await?;
//! # Ok(())
//! # }
//! ```
//!
//! A `sqlite::memory:` database belongs to the connection that opened it. Keep
//! the pool at one connection, or use a file.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection as SqlConnection, ErrorCode, OpenFlags, params_from_iter};
use rustgeek_database::driver::{BoxFuture, Connection, Driver, ExecResult};
use rustgeek_database::{
    ConstraintKind, Database, DbError, Dialect, PoolOptions, Row, Statement, Value,
};

/// Connects to `url` and returns a pooled [`Database`].
///
/// The URL is `sqlite:app.db`, `sqlite:///var/lib/app.db` or
/// `sqlite::memory:`.
pub async fn connect(url: &str, options: PoolOptions) -> Result<Database, DbError> {
    Database::connect(SqliteDriver::new(url)?, options).await
}

/// Opens SQLite connections.
#[derive(Debug, Clone)]
pub struct SqliteDriver {
    target: Target,
}

#[derive(Debug, Clone)]
enum Target {
    Memory,
    File(PathBuf),
}

impl SqliteDriver {
    /// Creates a driver from a `sqlite:` URL.
    pub fn new(url: &str) -> Result<Self, DbError> {
        Ok(Self {
            target: parse_url(url)?,
        })
    }
}

fn parse_url(url: &str) -> Result<Target, DbError> {
    let url = url.trim();
    let rest = url
        .strip_prefix("sqlite://")
        .or_else(|| url.strip_prefix("sqlite:"))
        .ok_or_else(|| DbError::config("SQLite URLs start with sqlite:"))?;
    let rest = rest.split('?').next().unwrap_or(rest);
    if rest.is_empty() || rest == ":memory:" || rest == "/:memory:" {
        return Ok(Target::Memory);
    }
    let path = rest.strip_prefix('/').filter(|_| rest.starts_with("//"));
    let path = path.unwrap_or(rest);
    if path.is_empty() {
        return Err(DbError::config("SQLite URL is missing a path"));
    }
    Ok(Target::File(PathBuf::from(path)))
}

impl Driver for SqliteDriver {
    fn name(&self) -> &'static str {
        "sqlite"
    }

    fn dialect(&self) -> Dialect {
        Dialect::Sqlite
    }

    fn connect(&self) -> BoxFuture<'_, Result<Box<dyn Connection>, DbError>> {
        let target = self.target.clone();
        Box::pin(async move {
            let conn = tokio::task::spawn_blocking(move || open(&target))
                .await
                .map_err(|error| DbError::connect("cannot connect to SQLite", error))??;
            Ok(Box::new(SqliteConnection {
                conn: Arc::new(Mutex::new(conn)),
                broken: Arc::new(AtomicBool::new(false)),
            }) as Box<dyn Connection>)
        })
    }
}

fn open(target: &Target) -> Result<SqlConnection, DbError> {
    let conn = match target {
        Target::Memory => SqlConnection::open_in_memory(),
        Target::File(path) => SqlConnection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_FULL_MUTEX,
        ),
    }
    .map_err(|error| DbError::connect("cannot connect to SQLite", error))?;
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(|error| DbError::connect("cannot connect to SQLite", error))?;
    conn.pragma_update(None, "foreign_keys", true)
        .map_err(|error| DbError::connect("cannot connect to SQLite", error))?;
    Ok(conn)
}

struct SqliteConnection {
    conn: Arc<Mutex<SqlConnection>>,
    broken: Arc<AtomicBool>,
}

impl SqliteConnection {
    async fn run<T, F>(&self, work: F) -> Result<T, DbError>
    where
        T: Send + 'static,
        F: FnOnce(&SqlConnection) -> Result<T, DbError> + Send + 'static,
    {
        let conn = Arc::clone(&self.conn);
        let broken = Arc::clone(&self.broken);
        tokio::task::spawn_blocking(move || {
            let guard = conn
                .lock()
                .map_err(|_| DbError::query(None, "SQLite connection lock was poisoned"))?;
            match work(&guard) {
                Ok(value) => Ok(value),
                Err(error) => {
                    if matches!(error, DbError::Driver(_)) {
                        broken.store(true, Ordering::SeqCst);
                    }
                    Err(error)
                }
            }
        })
        .await
        .map_err(|error| DbError::connect("SQLite task failed", error))?
    }
}

fn bind(statement: &Statement) -> Result<Vec<SqlValue>, DbError> {
    statement.params().iter().map(encode).collect()
}

fn encode(value: &Value) -> Result<SqlValue, DbError> {
    Ok(match value {
        Value::Null => SqlValue::Null,
        Value::Bool(value) => SqlValue::Integer(i64::from(*value)),
        Value::Int(value) => SqlValue::Integer(*value),
        Value::UInt(value) => SqlValue::Integer(i64::try_from(*value).map_err(|_| {
            DbError::query(None, "SQLite integers must fit in a signed 64-bit value")
        })?),
        Value::Float(value) => SqlValue::Real(*value),
        Value::Text(value) => SqlValue::Text(value.clone()),
        Value::Bytes(value) => SqlValue::Blob(value.clone()),
        Value::Json(value) => SqlValue::Text(value.to_string()),
        Value::Array(_) => SqlValue::Text(value.to_json().to_string()),
        _ => SqlValue::Text(value.to_json().to_string()),
    })
}

fn decode(value: SqlValue) -> Value {
    match value {
        SqlValue::Null => Value::Null,
        SqlValue::Integer(value) => Value::Int(value),
        SqlValue::Real(value) => Value::Float(value),
        SqlValue::Text(value) => Value::Text(value),
        SqlValue::Blob(value) => Value::Bytes(value),
    }
}

fn map_error(error: rusqlite::Error) -> DbError {
    let rusqlite::Error::SqliteFailure(failure, message) = &error else {
        return DbError::Driver(Box::new(error));
    };
    let message = message.clone().unwrap_or_else(|| error.to_string());
    let kind = match failure.extended_code {
        rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE | rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY => {
            ConstraintKind::Unique
        }
        rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY => ConstraintKind::ForeignKey,
        rusqlite::ffi::SQLITE_CONSTRAINT_NOTNULL => ConstraintKind::NotNull,
        rusqlite::ffi::SQLITE_CONSTRAINT_CHECK => ConstraintKind::Check,
        _ if failure.code == ErrorCode::ConstraintViolation => {
            return DbError::query(Some(failure.extended_code.to_string()), message);
        }
        _ => return DbError::query(Some(failure.extended_code.to_string()), message),
    };
    DbError::constraint(kind, constraint_name(kind, &message), message)
}

fn constraint_name(kind: ConstraintKind, message: &str) -> Option<String> {
    // UNIQUE constraint failed: users.email
    // NOT NULL constraint failed: users.email
    let prefix = match kind {
        ConstraintKind::Unique => "UNIQUE constraint failed: ",
        ConstraintKind::NotNull => "NOT NULL constraint failed: ",
        ConstraintKind::ForeignKey => return None,
        ConstraintKind::Check => "CHECK constraint failed: ",
        _ => return None,
    };
    message
        .find(prefix)
        .map(|index| message[index + prefix.len()..].trim().to_owned())
        .filter(|name| !name.is_empty())
}

impl Connection for SqliteConnection {
    fn query<'a>(
        &'a mut self,
        statement: &'a Statement,
    ) -> BoxFuture<'a, Result<Vec<Row>, DbError>> {
        let sql = statement.sql().to_owned();
        let params = bind(statement);
        Box::pin(async move {
            let params = params?;
            self.run(move |conn| {
                let mut stmt = conn.prepare(&sql).map_err(map_error)?;
                let columns: Arc<[String]> = stmt
                    .column_names()
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
                    .into();
                let mut rows = stmt
                    .query(params_from_iter(params.iter()))
                    .map_err(map_error)?;
                let mut out = Vec::new();
                while let Some(row) = rows.next().map_err(map_error)? {
                    let mut values = Vec::with_capacity(columns.len());
                    for index in 0..columns.len() {
                        let value = row.get::<_, SqlValue>(index).map_err(map_error)?;
                        values.push(decode(value));
                    }
                    out.push(Row::new(Arc::clone(&columns), values));
                }
                Ok(out)
            })
            .await
        })
    }

    fn execute<'a>(
        &'a mut self,
        statement: &'a Statement,
    ) -> BoxFuture<'a, Result<ExecResult, DbError>> {
        let sql = statement.sql().to_owned();
        let params = bind(statement);
        Box::pin(async move {
            let params = params?;
            self.run(move |conn| {
                let changed = conn
                    .execute(&sql, params_from_iter(params.iter()))
                    .map_err(map_error)?;
                let id = conn.last_insert_rowid();
                Ok(ExecResult::new(
                    changed as u64,
                    (id != 0).then_some(id as u64),
                ))
            })
            .await
        })
    }

    fn batch<'a>(&'a mut self, sql: &'a str) -> BoxFuture<'a, Result<(), DbError>> {
        let sql = sql.to_owned();
        Box::pin(async move {
            self.run(move |conn| conn.execute_batch(&sql).map_err(map_error))
                .await
        })
    }

    fn ping(&mut self) -> BoxFuture<'_, Result<(), DbError>> {
        Box::pin(async move {
            self.run(|conn| {
                conn.query_row("SELECT 1", [], |_| Ok(()))
                    .map_err(map_error)
            })
            .await
        })
    }

    fn is_closed(&self) -> bool {
        self.broken.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sqlite_urls() {
        assert!(matches!(
            parse_url("sqlite::memory:").unwrap(),
            Target::Memory
        ));
        assert!(matches!(
            parse_url("sqlite://:memory:").unwrap(),
            Target::Memory
        ));
        match parse_url("sqlite:app.db").unwrap() {
            Target::File(path) => assert_eq!(path, PathBuf::from("app.db")),
            Target::Memory => panic!("expected a file"),
        }
        match parse_url("sqlite:///var/lib/app.db").unwrap() {
            Target::File(path) => assert_eq!(path, PathBuf::from("/var/lib/app.db")),
            Target::Memory => panic!("expected a file"),
        }
        assert!(parse_url("postgres://localhost").is_err());
    }

    #[tokio::test]
    async fn stores_and_reads_rows() {
        let db = connect(
            "sqlite::memory:",
            PoolOptions::new().max_connections(1).min_connections(1),
        )
        .await
        .unwrap();
        db.batch(
            "CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT NOT NULL UNIQUE, active INTEGER NOT NULL)",
        )
        .await
        .unwrap();
        let inserted = db
            .sql("INSERT INTO users (email, active) VALUES (?, ?)")
            .bind("ana@example.com")
            .bind(true)
            .execute()
            .await
            .unwrap();
        assert_eq!(inserted.rows_affected(), 1);

        #[derive(Debug, serde::Deserialize, PartialEq)]
        struct User {
            email: String,
            active: bool,
        }
        let user: User = db
            .query("SELECT email, active FROM users WHERE email = ?")
            .bind("ana@example.com")
            .fetch_one()
            .await
            .unwrap();
        assert_eq!(
            user,
            User {
                email: "ana@example.com".into(),
                active: true,
            }
        );

        let error = db
            .sql("INSERT INTO users (email, active) VALUES (?, ?)")
            .bind("ana@example.com")
            .bind(false)
            .execute()
            .await
            .unwrap_err();
        assert_eq!(error.constraint_kind(), Some(ConstraintKind::Unique));
    }
}
