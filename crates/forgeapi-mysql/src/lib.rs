//! MySQL driver for the ForgeApi database layer.
//!
//! `forgeapi-mysql` implements the [`forgeapi_database::driver`] contract on top
//! of [`mysql_async`]. Pooling, transactions, query building and row decoding
//! come from `forgeapi-database`. Statements use `?` placeholders.
//!
//! ```no_run
//! use forgeapi_database::PoolOptions;
//! use serde::Deserialize;
//!
//! #[derive(Deserialize)]
//! struct User {
//!     id: u64,
//!     email: String,
//! }
//!
//! # async fn run() -> Result<(), forgeapi_database::DbError> {
//! let db = forgeapi_mysql::connect(
//!     "mysql://app:secret@localhost:3306/app",
//!     PoolOptions::new().max_connections(20),
//! )
//! .await?;
//!
//! let user: User = db
//!     .query("SELECT id, email FROM users WHERE id = ?")
//!     .bind(1)
//!     .fetch_one()
//!     .await?;
//! # Ok(())
//! # }
//! ```
//!
//! # Types
//!
//! `DECIMAL`, date and time values decode to their text form (`2026-12-22`,
//! `2026-12-22T14:00:26.5`), `JSON` to JSON, `BIT` to integers and binary
//! strings to bytes. Arrays are sent as JSON. DDL statements commit implicitly
//! in MySQL, so they cannot be rolled back.
//!
//! # TLS
//!
//! Connections are **not encrypted** unless the URL says `require_ssl=true`,
//! which also checks the server's certificate and host name against the public
//! root authorities. For a private authority, such as a managed database's, add
//! `ssl_ca=/path/to/ca.pem`, which implies `require_ssl=true`.

mod convert;

use std::path::PathBuf;
use std::sync::Arc;

use forgeapi_database::driver::{BoxFuture, Connection, Driver, ExecResult};
use forgeapi_database::{
    ConstraintKind, Database, DbError, Dialect, PoolOptions, Row, Statement, Value,
};
use mysql_async::prelude::Queryable;
use mysql_async::{Conn, Opts, OptsBuilder, Params, SslOpts};
use percent_encoding::percent_decode_str;
use rustls::crypto::{CryptoProvider, aws_lc_rs};

/// Connects to `url` and returns a pooled [`Database`].
///
/// The URL has the form
/// `mysql://user:password@host:3306/database?require_ssl=true`. See the
/// [crate documentation](crate) for TLS.
pub async fn connect(url: &str, options: PoolOptions) -> Result<Database, DbError> {
    Database::connect(MySqlDriver::new(url)?, options).await
}

/// Opens MySQL connections.
#[derive(Debug, Clone)]
pub struct MySqlDriver {
    opts: Opts,
}

impl MySqlDriver {
    /// Creates a driver from a `mysql://` URL.
    pub fn new(url: &str) -> Result<Self, DbError> {
        let (url, root_cert) = take_root_cert(url);
        let mut opts = Opts::from_url(&url)
            .map_err(|error| DbError::config(format!("invalid MySQL URL: {error}")))?;
        if let Some(path) = root_cert {
            if let Err(error) = std::fs::metadata(&path) {
                return Err(DbError::config(format!(
                    "ssl_ca {}: {error}",
                    path.display()
                )));
            }
            let ssl = opts.ssl_opts().cloned().unwrap_or_else(SslOpts::default);
            let ssl = ssl.with_root_certs(vec![path.into()]);
            opts = OptsBuilder::from_opts(opts).ssl_opts(ssl).into();
        }
        // Without it the other settings are ignored and nothing is encrypted.
        if opts.ssl_opts().is_none() && asks_for_verification(&url) {
            return Err(DbError::config(
                "verify_ca and verify_identity need require_ssl=true",
            ));
        }
        // `mysql_async` takes rustls' process-wide provider, which rustls cannot
        // choose by itself when the application's dependencies enable several.
        if opts.ssl_opts().is_some() && CryptoProvider::get_default().is_none() {
            // Losing a race to install one is fine.
            let _ = aws_lc_rs::default_provider().install_default();
        }
        Ok(Self { opts })
    }
}

fn parameters(url: &str) -> impl Iterator<Item = &str> {
    url.split_once('?')
        .map_or("", |(_, query)| query)
        .split('&')
}

/// Takes `ssl_ca`, which `mysql_async` does not read, out of the URL.
fn take_root_cert(url: &str) -> (String, Option<PathBuf>) {
    let mut root_cert = None;
    let kept: Vec<&str> = parameters(url)
        .filter(|parameter| match parameter.strip_prefix("ssl_ca=") {
            Some(path) => {
                let path = percent_decode_str(path).decode_utf8_lossy();
                root_cert = Some(PathBuf::from(path.as_ref()));
                false
            }
            None => !parameter.is_empty(),
        })
        .collect();
    let mut rest = url.split('?').next().unwrap_or_default().to_owned();
    if !kept.is_empty() {
        rest.push('?');
        rest.push_str(&kept.join("&"));
    }
    (rest, root_cert)
}

fn asks_for_verification(url: &str) -> bool {
    parameters(url).any(|parameter| matches!(parameter, "verify_ca=true" | "verify_identity=true"))
}

impl Driver for MySqlDriver {
    fn name(&self) -> &'static str {
        "mysql"
    }

    fn dialect(&self) -> Dialect {
        Dialect::MySql
    }

    fn connect(&self) -> BoxFuture<'_, Result<Box<dyn Connection>, DbError>> {
        Box::pin(async move {
            let conn = Conn::new(self.opts.clone())
                .await
                .map_err(|error| DbError::connect("cannot connect to MySQL", error))?;
            Ok(Box::new(MySqlConnection {
                conn,
                broken: false,
            }) as Box<dyn Connection>)
        })
    }
}

struct MySqlConnection {
    conn: Conn,
    /// Set after an I/O or protocol error, after which the connection is
    /// not reused.
    broken: bool,
}

impl MySqlConnection {
    fn fail(&mut self, error: mysql_async::Error) -> DbError {
        if !matches!(error, mysql_async::Error::Server(_)) {
            self.broken = true;
        }
        map_error(error)
    }
}

fn params(statement: &Statement) -> Params {
    if statement.params().is_empty() {
        Params::Empty
    } else {
        Params::Positional(statement.params().iter().map(convert::encode).collect())
    }
}

impl Connection for MySqlConnection {
    fn query<'a>(
        &'a mut self,
        statement: &'a Statement,
    ) -> BoxFuture<'a, Result<Vec<Row>, DbError>> {
        Box::pin(async move {
            let rows: Vec<mysql_async::Row> =
                match self.conn.exec(statement.sql(), params(statement)).await {
                    Ok(rows) => rows,
                    Err(error) => return Err(self.fail(error)),
                };
            let Some(first) = rows.first() else {
                return Ok(Vec::new());
            };
            let meta = first.columns();
            let columns: Arc<[String]> = meta
                .iter()
                .map(|column| column.name_str().into_owned())
                .collect();
            rows.into_iter()
                .map(|row| {
                    let values = row
                        .unwrap()
                        .into_iter()
                        .zip(meta.iter())
                        .map(|(value, column)| {
                            convert::decode(column, value).map_err(|message| {
                                DbError::decode(Some(&column.name_str()), message)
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
        Box::pin(async move {
            if let Err(error) = self
                .conn
                .exec_drop(statement.sql(), params(statement))
                .await
            {
                return Err(self.fail(error));
            }
            let last_insert_id = self.conn.last_insert_id().filter(|&id| id != 0);
            Ok(ExecResult::new(self.conn.affected_rows(), last_insert_id))
        })
    }

    fn batch<'a>(&'a mut self, sql: &'a str) -> BoxFuture<'a, Result<(), DbError>> {
        Box::pin(async move {
            match self.conn.query_drop(sql).await {
                Ok(()) => Ok(()),
                Err(error) => Err(self.fail(error)),
            }
        })
    }

    fn ping(&mut self) -> BoxFuture<'_, Result<(), DbError>> {
        Box::pin(async move {
            match self.conn.ping().await {
                Ok(()) => Ok(()),
                Err(error) => Err(self.fail(error)),
            }
        })
    }

    fn is_closed(&self) -> bool {
        self.broken
    }
}

fn map_error(error: mysql_async::Error) -> DbError {
    let mysql_async::Error::Server(server) = &error else {
        return DbError::Driver(Box::new(error));
    };
    let kind = match server.code {
        1062 | 1586 => ConstraintKind::Unique,
        1216 | 1217 | 1451 | 1452 => ConstraintKind::ForeignKey,
        1048 | 1364 => ConstraintKind::NotNull,
        3819 => ConstraintKind::Check,
        code => {
            return DbError::Query {
                code: Some(code.to_string()),
                message: server.message.clone(),
            };
        }
    };
    DbError::Constraint {
        kind,
        constraint: constraint_name(kind, &server.message),
        message: server.message.clone(),
    }
}

/// Extracts the constraint name from a MySQL error message.
fn constraint_name(kind: ConstraintKind, message: &str) -> Option<String> {
    let between = |start: &str, end: char| {
        let rest = &message[message.find(start)? + start.len()..];
        Some(rest[..rest.find(end)?].to_owned())
    };
    match kind {
        // Duplicate entry 'a@b.c' for key 'users.email'
        ConstraintKind::Unique => between("for key '", '\''),
        // ... CONSTRAINT `posts_user_id_fk` FOREIGN KEY ...
        ConstraintKind::ForeignKey => between("CONSTRAINT `", '`'),
        // Check constraint 'users_chk_1' is violated.
        ConstraintKind::Check => between("constraint '", '\''),
        // Column 'email' cannot be null
        _ => between("Column '", '\''),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_constraint_names() {
        assert_eq!(
            constraint_name(
                ConstraintKind::Unique,
                "Duplicate entry 'ana@example.com' for key 'users.email'"
            )
            .as_deref(),
            Some("users.email")
        );
        assert_eq!(
            constraint_name(
                ConstraintKind::ForeignKey,
                "Cannot add or update a child row: a foreign key constraint fails \
                 (`app`.`posts`, CONSTRAINT `posts_user_fk` FOREIGN KEY (`user_id`))"
            )
            .as_deref(),
            Some("posts_user_fk")
        );
        assert_eq!(
            constraint_name(
                ConstraintKind::Check,
                "Check constraint 'users_chk_1' is violated."
            )
            .as_deref(),
            Some("users_chk_1")
        );
        assert_eq!(
            constraint_name(ConstraintKind::NotNull, "Column 'email' cannot be null").as_deref(),
            Some("email")
        );
        assert_eq!(constraint_name(ConstraintKind::Unique, "odd"), None);
    }

    #[test]
    fn reads_tls_settings() {
        let (url, root) = take_root_cert("mysql://u@db/app?ssl_ca=%2Fca.pem&require_ssl=true");
        assert_eq!(url, "mysql://u@db/app?require_ssl=true");
        assert_eq!(root, Some(PathBuf::from("/ca.pem")));

        let plain = MySqlDriver::new("mysql://u@db/app").unwrap();
        assert!(plain.opts.ssl_opts().is_none());
        let required = MySqlDriver::new("mysql://u@db/app?require_ssl=true").unwrap();
        assert!(required.opts.ssl_opts().is_some());
        for url in [
            "mysql://u@db/app?verify_ca=true",
            "mysql://u@db/app?verify_identity=true",
            "mysql://u@db/app?ssl_ca=missing.pem",
        ] {
            let error = MySqlDriver::new(url).unwrap_err();
            assert!(matches!(error, DbError::Config { .. }), "{url}: {error:?}");
        }
    }

    #[test]
    fn rejects_invalid_urls() {
        let error = MySqlDriver::new("postgres://localhost").unwrap_err();
        assert!(matches!(error, DbError::Config { .. }), "{error:?}");
    }
}
