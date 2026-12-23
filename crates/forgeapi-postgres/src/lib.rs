//! PostgreSQL driver for the ForgeApi database layer.
//!
//! `forgeapi-postgres` implements the [`forgeapi_database::driver`] contract on
//! top of [`tokio_postgres`]. Pooling, transactions, query building and row
//! decoding come from `forgeapi-database`.
//!
//! ```no_run
//! use forgeapi_database::PoolOptions;
//! use serde::Deserialize;
//!
//! #[derive(Deserialize)]
//! struct User {
//!     id: i64,
//!     email: String,
//! }
//!
//! # async fn run() -> Result<(), forgeapi_database::DbError> {
//! let db = forgeapi_postgres::connect(
//!     "postgres://app:secret@localhost:5432/app",
//!     PoolOptions::new().max_connections(20),
//! )
//! .await?;
//!
//! let user: User = db
//!     .query("SELECT id, email FROM users WHERE id = $1")
//!     .bind(1)
//!     .fetch_one()
//!     .await?;
//! # Ok(())
//! # }
//! ```
//!
//! # Types
//!
//! Parameters whose type matches the column are sent in binary; anything else is
//! sent as text and converted by the server, so strings bind to `uuid`,
//! `numeric`, `date`, `timestamptz`, `inet` and enum parameters. `numeric`,
//! `uuid`, date/time and network values are returned as text in their canonical
//! format, `json`/`jsonb` as JSON and arrays as arrays.
//!
//! # TLS
//!
//! | Connection string | Behaviour |
//! |---|---|
//! | no `sslmode`, or `sslmode=prefer` | Encrypts when the server offers it, without checking who it is |
//! | `sslmode=require`, `verify-ca` or `verify-full` | Requires TLS with a valid certificate for the host |
//! | `sslmode=disable` | No encryption |
//!
//! Set `sslmode=require` whenever the network is not trusted. Certificates are
//! checked against the public root authorities; for a private authority, such
//! as a managed database's, add `sslrootcert=/path/to/ca.pem`, which also
//! requires TLS. Unlike libpq, `require` and `verify-ca` check the host name.

mod decode;
mod encode;
mod tls;

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use forgeapi_database::driver::{BoxFuture, Connection, Driver, ExecResult};
use forgeapi_database::{
    ConstraintKind, Database, DbError, Dialect, PoolOptions, Row, Statement, Value,
};
use tokio_postgres::config::SslMode;
use tokio_postgres::types::ToSql;
use tokio_postgres::{Client, Config};
use tokio_postgres_rustls::MakeRustlsConnect;

use crate::decode::Cell;
use crate::encode::Param;
use crate::tls::TlsOptions;

/// Prepared statements kept per connection.
const STATEMENT_CACHE_CAPACITY: usize = 256;

/// Connects to `url` and returns a pooled [`Database`].
///
/// The URL uses the libpq format, for example
/// `postgres://user:password@host:5432/database?sslmode=require`. See the
/// [crate documentation](crate) for TLS.
pub async fn connect(url: &str, options: PoolOptions) -> Result<Database, DbError> {
    Database::connect(PgDriver::new(url)?, options).await
}

/// Opens PostgreSQL connections.
#[derive(Clone)]
pub struct PgDriver {
    config: Config,
    tls: MakeRustlsConnect,
}

impl PgDriver {
    /// Creates a driver from a `postgres://` URL or a `key=value` connection
    /// string. A 10 second connect timeout and the application name `forgeapi`
    /// are used unless set.
    pub fn new(url: &str) -> Result<Self, DbError> {
        let (url, options) = TlsOptions::extract(url);
        let mut config = url
            .parse::<Config>()
            .map_err(|error| DbError::config(format!("invalid PostgreSQL URL: {error}")))?;
        if options.verify || options.root_cert.is_some() {
            if config.get_ssl_mode() == SslMode::Disable {
                return Err(DbError::config("sslrootcert contradicts sslmode=disable"));
            }
            config.ssl_mode(SslMode::Require);
        }
        let verify = config.get_ssl_mode() == SslMode::Require;
        let tls = tls::connector(verify, options.root_cert.as_deref())?;
        if config.get_connect_timeout().is_none() {
            config.connect_timeout(Duration::from_secs(10));
        }
        if config.get_application_name().is_none() {
            config.application_name("forgeapi");
        }
        Ok(Self { config, tls })
    }
}

impl fmt::Debug for PgDriver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The configuration hides the password.
        f.debug_struct("PgDriver")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl Driver for PgDriver {
    fn name(&self) -> &'static str {
        "postgres"
    }

    fn dialect(&self) -> Dialect {
        Dialect::Postgres
    }

    fn connect(&self) -> BoxFuture<'_, Result<Box<dyn Connection>, DbError>> {
        Box::pin(async move {
            let (client, connection) = self
                .config
                .connect(self.tls.clone())
                .await
                .map_err(|error| DbError::connect("cannot connect to PostgreSQL", error))?;
            tokio::spawn(async move {
                if let Err(error) = connection.await {
                    tracing::debug!(%error, "PostgreSQL connection closed");
                }
            });
            Ok(Box::new(PgConnection {
                client,
                statements: HashMap::new(),
            }) as Box<dyn Connection>)
        })
    }
}

struct PgConnection {
    client: Client,
    statements: HashMap<String, tokio_postgres::Statement>,
}

impl PgConnection {
    async fn prepare(&mut self, sql: &str) -> Result<tokio_postgres::Statement, DbError> {
        if let Some(statement) = self.statements.get(sql) {
            return Ok(statement.clone());
        }
        let statement = self.client.prepare(sql).await.map_err(map_error)?;
        if self.statements.len() >= STATEMENT_CACHE_CAPACITY {
            self.statements.clear();
        }
        self.statements.insert(sql.to_owned(), statement.clone());
        Ok(statement)
    }

    // Both methods prepare the statement again once when the cached plan went
    // stale after a schema change.

    async fn fetch(
        &mut self,
        statement: &Statement,
    ) -> Result<(tokio_postgres::Statement, Vec<tokio_postgres::Row>), DbError> {
        let params: Vec<Param<'_>> = statement.params().iter().map(Param).collect();
        let params: Vec<&(dyn ToSql + Sync)> = params.iter().map(|p| p as _).collect();
        let mut retried = false;
        loop {
            let prepared = self.prepare(statement.sql()).await?;
            match self.client.query(&prepared, &params).await {
                Err(error) if !retried && is_stale_plan(&error) => {
                    self.statements.remove(statement.sql());
                    retried = true;
                }
                result => return result.map(|rows| (prepared, rows)).map_err(map_error),
            }
        }
    }

    async fn run(&mut self, statement: &Statement) -> Result<u64, DbError> {
        let params: Vec<Param<'_>> = statement.params().iter().map(Param).collect();
        let params: Vec<&(dyn ToSql + Sync)> = params.iter().map(|p| p as _).collect();
        let mut retried = false;
        loop {
            let prepared = self.prepare(statement.sql()).await?;
            match self.client.execute(&prepared, &params).await {
                Err(error) if !retried && is_stale_plan(&error) => {
                    self.statements.remove(statement.sql());
                    retried = true;
                }
                result => return result.map_err(map_error),
            }
        }
    }
}

impl Connection for PgConnection {
    fn query<'a>(
        &'a mut self,
        statement: &'a Statement,
    ) -> BoxFuture<'a, Result<Vec<Row>, DbError>> {
        Box::pin(async move {
            let (prepared, rows) = self.fetch(statement).await?;
            let columns: Arc<[String]> = prepared
                .columns()
                .iter()
                .map(|column| column.name().to_owned())
                .collect();
            rows.iter()
                .map(|row| {
                    let values = (0..columns.len())
                        .map(|index| {
                            row.try_get::<_, Cell>(index)
                                .map(|cell| cell.0)
                                .map_err(|error| {
                                    DbError::decode(Some(&columns[index]), decode_message(&error))
                                })
                        })
                        .collect::<Result<Vec<Value>, DbError>>()?;
                    Ok(Row::new(columns.clone(), values))
                })
                .collect()
        })
    }

    fn execute<'a>(
        &'a mut self,
        statement: &'a Statement,
    ) -> BoxFuture<'a, Result<ExecResult, DbError>> {
        Box::pin(async move { Ok(ExecResult::new(self.run(statement).await?, None)) })
    }

    fn batch<'a>(&'a mut self, sql: &'a str) -> BoxFuture<'a, Result<(), DbError>> {
        Box::pin(async move { self.client.batch_execute(sql).await.map_err(map_error) })
    }

    fn ping(&mut self) -> BoxFuture<'_, Result<(), DbError>> {
        Box::pin(async move { self.client.check_connection().await.map_err(map_error) })
    }

    fn is_closed(&self) -> bool {
        self.client.is_closed()
    }
}

/// `cached plan must not change result type` or a missing prepared statement.
fn is_stale_plan(error: &tokio_postgres::Error) -> bool {
    error
        .code()
        .is_some_and(|code| matches!(code.code(), "0A000" | "26000"))
}

fn decode_message(error: &tokio_postgres::Error) -> String {
    std::error::Error::source(error).map_or_else(|| error.to_string(), ToString::to_string)
}

fn map_error(error: tokio_postgres::Error) -> DbError {
    if let Some(db) = error.as_db_error() {
        let code = db.code().code();
        let kind = match code {
            "23505" => Some(ConstraintKind::Unique),
            "23503" => Some(ConstraintKind::ForeignKey),
            "23502" => Some(ConstraintKind::NotNull),
            "23514" => Some(ConstraintKind::Check),
            _ => None,
        };
        return match kind {
            Some(kind) => DbError::Constraint {
                kind,
                constraint: db.constraint().map(str::to_owned),
                message: db.message().to_owned(),
            },
            None => DbError::Query {
                code: Some(code.to_owned()),
                message: db.message().to_owned(),
            },
        };
    }
    let message = error.to_string();
    if message.starts_with("error serializing parameter") {
        let detail = std::error::Error::source(&error).map(ToString::to_string);
        return DbError::encode(detail.unwrap_or(message));
    }
    DbError::Driver(Box::new(error))
}
