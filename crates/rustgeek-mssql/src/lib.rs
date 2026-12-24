//! SQL Server driver for the RustGeek database layer.
//!
//! `rustgeek-mssql` implements the [`rustgeek_database::driver`] contract on top
//! of [`tiberius`]. Pooling, transactions, query building and row decoding come
//! from `rustgeek-database`. Statements use `@P1`, `@P2`, … placeholders.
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
//! let db = rustgeek_mssql::connect(
//!     "mssql://sa:secret@localhost:1433/app?trust_server_certificate=true",
//!     PoolOptions::new().max_connections(20),
//! )
//! .await?;
//!
//! let user: User = db
//!     .query("SELECT id, email FROM users WHERE id = @P1")
//!     .bind(1)
//!     .fetch_one()
//!     .await?;
//! # Ok(())
//! # }
//! ```
//!
//! # Types
//!
//! `DECIMAL`, `UNIQUEIDENTIFIER`, date and time values decode to their text
//! form (`19.99`, `67e55044-10b1-426f-9247-bb680e5fe0c8`, `2026-12-22`,
//! `2026-12-22T14:00:26.5`). JSON is stored as text. Arrays are sent as JSON.
//!
//! # TLS
//!
//! Connections encrypt the session and check the server certificate. For a
//! server with a self-signed certificate, such as the local Docker image, add
//! `trust_server_certificate=true`. `encrypt=false` turns encryption off.

mod convert;

use std::sync::Arc;
use std::time::Duration;

use percent_encoding::percent_decode_str;
use rustgeek_database::driver::{BoxFuture, Connection, Driver, ExecResult};
use rustgeek_database::{
    ConstraintKind, Database, DbError, Dialect, PoolOptions, Row, Statement, Value,
};
use tiberius::{AuthMethod, Client, Config, EncryptionLevel, Query};
use tokio::net::TcpStream;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

type SqlClient = Client<Compat<TcpStream>>;

/// Connects to `url` and returns a pooled [`Database`].
///
/// The URL has the form
/// `mssql://user:password@host:1433/database?trust_server_certificate=true`.
/// `sqlserver://` is accepted too. See the [crate documentation](crate) for TLS.
pub async fn connect(url: &str, options: PoolOptions) -> Result<Database, DbError> {
    Database::connect(MsSqlDriver::new(url)?, options).await
}

/// Opens SQL Server connections.
#[derive(Debug, Clone)]
pub struct MsSqlDriver {
    config: Config,
}

impl MsSqlDriver {
    /// Creates a driver from an `mssql://` or `sqlserver://` URL.
    pub fn new(url: &str) -> Result<Self, DbError> {
        Ok(Self {
            config: parse_url(url)?,
        })
    }
}

impl Driver for MsSqlDriver {
    fn name(&self) -> &'static str {
        "mssql"
    }

    fn dialect(&self) -> Dialect {
        Dialect::SqlServer
    }

    fn connect(&self) -> BoxFuture<'_, Result<Box<dyn Connection>, DbError>> {
        Box::pin(async move {
            let config = self.config.clone();
            let addr = config.get_addr();
            let tcp = tokio::time::timeout(Duration::from_secs(15), TcpStream::connect(&addr))
                .await
                .map_err(|_| {
                    DbError::connect(
                        "cannot connect to SQL Server",
                        std::io::Error::new(std::io::ErrorKind::TimedOut, "connect timed out"),
                    )
                })?
                .map_err(|error| DbError::connect("cannot connect to SQL Server", error))?;
            tcp.set_nodelay(true)
                .map_err(|error| DbError::connect("cannot connect to SQL Server", error))?;
            let client = Client::connect(config, tcp.compat_write())
                .await
                .map_err(|error| DbError::connect("cannot connect to SQL Server", error))?;
            Ok(Box::new(MsSqlConnection {
                client,
                broken: false,
            }) as Box<dyn Connection>)
        })
    }
}

struct MsSqlConnection {
    client: SqlClient,
    /// Set after an I/O or protocol error, after which the connection is not reused.
    broken: bool,
}

impl MsSqlConnection {
    fn fail(&mut self, error: tiberius::error::Error) -> DbError {
        if error.code().is_none() {
            self.broken = true;
        }
        map_error(error)
    }

    fn query_of(statement: &Statement) -> Result<Query<'static>, DbError> {
        let mut query = Query::new(statement.sql().to_owned());
        for value in statement.params() {
            convert::bind(&mut query, convert::encode(value)?);
        }
        Ok(query)
    }
}

impl Connection for MsSqlConnection {
    fn query<'a>(
        &'a mut self,
        statement: &'a Statement,
    ) -> BoxFuture<'a, Result<Vec<Row>, DbError>> {
        Box::pin(async move {
            let query = MsSqlConnection::query_of(statement)?;
            let collected = collect_rows(&mut self.client, query).await;
            let results = match collected {
                Ok(results) => results,
                Err(error) => return Err(self.fail(error)),
            };
            let rows = pick_rows(results);
            rows.into_iter().map(decode_row).collect()
        })
    }

    fn execute<'a>(
        &'a mut self,
        statement: &'a Statement,
    ) -> BoxFuture<'a, Result<ExecResult, DbError>> {
        Box::pin(async move {
            let query = MsSqlConnection::query_of(statement)?;
            match query.execute(&mut self.client).await {
                Ok(result) => Ok(ExecResult::new(result.total(), None)),
                Err(error) => Err(self.fail(error)),
            }
        })
    }

    fn batch<'a>(&'a mut self, sql: &'a str) -> BoxFuture<'a, Result<(), DbError>> {
        Box::pin(async move {
            let collected = run_batch(&mut self.client, sql).await;
            match collected {
                Ok(()) => Ok(()),
                Err(error) => Err(self.fail(error)),
            }
        })
    }

    fn ping(&mut self) -> BoxFuture<'_, Result<(), DbError>> {
        Box::pin(async move {
            let statement = Statement::new("SELECT 1");
            self.query(&statement).await.map(drop)
        })
    }

    fn is_closed(&self) -> bool {
        self.broken
    }
}

async fn collect_rows(
    client: &mut SqlClient,
    query: Query<'static>,
) -> Result<Vec<Vec<tiberius::Row>>, tiberius::error::Error> {
    let stream = query.query(client).await?;
    stream.into_results().await
}

async fn run_batch(client: &mut SqlClient, sql: &str) -> Result<(), tiberius::error::Error> {
    let stream = client.simple_query(sql).await?;
    stream.into_results().await?;
    Ok(())
}

/// Uses the last result set that has rows when a batch returns several, such as
/// the migration lock. A single empty `SELECT` stays empty.
fn pick_rows(mut results: Vec<Vec<tiberius::Row>>) -> Vec<tiberius::Row> {
    match results.len() {
        0 => Vec::new(),
        1 => results.pop().unwrap_or_default(),
        _ => results
            .into_iter()
            .rev()
            .find(|rows| !rows.is_empty())
            .unwrap_or_default(),
    }
}

fn decode_row(row: tiberius::Row) -> Result<Row, DbError> {
    let columns: Arc<[String]> = row
        .columns()
        .iter()
        .map(|column| column.name().to_owned())
        .collect();
    let values = row
        .cells()
        .map(|(column, data)| {
            convert::decode(data).map_err(|message| DbError::decode(Some(column.name()), message))
        })
        .collect::<Result<Vec<Value>, DbError>>()?;
    Ok(Row::new(columns, values))
}

fn map_error(error: tiberius::error::Error) -> DbError {
    let Some(code) = error.code() else {
        return DbError::Driver(Box::new(error));
    };
    let message = match &error {
        tiberius::error::Error::Server(server) => server.message().to_owned(),
        _ => error.to_string(),
    };
    let kind = match code {
        2627 | 2601 => ConstraintKind::Unique,
        547 if message.contains("FOREIGN KEY") => ConstraintKind::ForeignKey,
        547 => ConstraintKind::Check,
        515 => ConstraintKind::NotNull,
        _ => return DbError::query(Some(code.to_string()), message),
    };
    DbError::constraint(kind, constraint_name(&message), message)
}

/// Extracts a constraint or column name from a SQL Server error message.
fn constraint_name(message: &str) -> Option<String> {
    let quoted = |start: &str| {
        let rest = &message[message.find(start)? + start.len()..];
        let end = rest.find(['\'', '"'])?;
        Some(rest[..end].to_owned())
    };
    quoted("constraint '")
        .or_else(|| quoted("constraint \""))
        .or_else(|| quoted("column '"))
}

fn parse_url(url: &str) -> Result<Config, DbError> {
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| DbError::config("invalid SQL Server URL"))?;
    if scheme != "mssql" && scheme != "sqlserver" {
        return Err(DbError::config(
            "SQL Server URLs start with mssql:// or sqlserver://",
        ));
    }
    let (authority, path_and_query) = rest.split_once('/').unwrap_or((rest, ""));
    let (path, query) = path_and_query
        .split_once('?')
        .unwrap_or((path_and_query, ""));
    let (userinfo, hostport) = authority
        .rsplit_once('@')
        .ok_or_else(|| DbError::config("SQL Server URL needs user:password@host"))?;
    let (user, password) = userinfo.split_once(':').unwrap_or((userinfo, ""));
    let user = decode(user);
    let password = decode(password);
    if user.is_empty() {
        return Err(DbError::config("SQL Server URL needs a user"));
    }
    let (host, port) = split_host(hostport)?;
    if host.is_empty() {
        return Err(DbError::config("SQL Server URL needs a host"));
    }
    let database = decode(path.trim_matches('/'));

    let mut config = Config::new();
    config.host(host);
    config.port(port);
    if !database.is_empty() {
        config.database(database);
    }
    config.authentication(AuthMethod::sql_server(user, password));
    config.encryption(EncryptionLevel::Required);

    for parameter in query.split('&').filter(|parameter| !parameter.is_empty()) {
        let (key, value) = parameter.split_once('=').unwrap_or((parameter, ""));
        let key = key.to_ascii_lowercase();
        let value = decode(value);
        match key.as_str() {
            "encrypt" => match value.to_ascii_lowercase().as_str() {
                "true" | "yes" | "1" | "require" | "required" => {
                    config.encryption(EncryptionLevel::Required);
                }
                "false" | "no" | "0" | "disable" => {
                    config.encryption(EncryptionLevel::NotSupported);
                }
                _ => {
                    return Err(DbError::config(format!("invalid encrypt value `{value}`")));
                }
            },
            "trust_server_certificate" | "trustservercertificate" => {
                if matches!(
                    value.to_ascii_lowercase().as_str(),
                    "true" | "yes" | "1" | ""
                ) {
                    config.trust_cert();
                }
            }
            _ => {
                return Err(DbError::config(format!(
                    "unknown SQL Server URL parameter `{key}`"
                )));
            }
        }
    }
    Ok(config)
}

fn split_host(hostport: &str) -> Result<(String, u16), DbError> {
    if let Some(rest) = hostport.strip_prefix('[') {
        let (host, port) = rest
            .split_once(']')
            .ok_or_else(|| DbError::config("invalid SQL Server host"))?;
        let port = match port.strip_prefix(':') {
            Some(port) => parse_port(port)?,
            None if port.is_empty() => 1433,
            None => return Err(DbError::config("invalid SQL Server host")),
        };
        return Ok((host.to_owned(), port));
    }
    match hostport.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => Ok((decode(host), parse_port(port)?)),
        _ => Ok((decode(hostport), 1433)),
    }
}

fn parse_port(port: &str) -> Result<u16, DbError> {
    port.parse()
        .map_err(|_| DbError::config(format!("invalid SQL Server port `{port}`")))
}

fn decode(value: &str) -> String {
    percent_decode_str(value).decode_utf8_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_constraint_names() {
        assert_eq!(
            constraint_name(
                "Violation of UNIQUE KEY constraint 'UQ_users_email'. Cannot insert duplicate key in object 'dbo.users'."
            )
            .as_deref(),
            Some("UQ_users_email")
        );
        assert_eq!(
            constraint_name(
                "The INSERT statement conflicted with the FOREIGN KEY constraint \"FK_posts_users\"."
            )
            .as_deref(),
            Some("FK_posts_users")
        );
        assert_eq!(
            constraint_name(
                "Cannot insert the value NULL into column 'email', table 'app.dbo.users'; column does not allow nulls."
            )
            .as_deref(),
            Some("email")
        );
        assert_eq!(constraint_name("odd"), None);
    }

    #[test]
    fn parses_urls() {
        let driver = MsSqlDriver::new(
            "mssql://sa:Geek_test1@localhost:51433/master?trust_server_certificate=true",
        )
        .unwrap();
        assert_eq!(driver.config.get_addr(), "localhost:51433");
        MsSqlDriver::new("sqlserver://sa:p%40ss@127.0.0.1/app?encrypt=false").unwrap();
        MsSqlDriver::new("mssql://sa:secret@[::1]:1433/app").unwrap();
        for url in [
            "postgres://localhost",
            "mssql://localhost/app",
            "mssql://sa:secret@localhost/app?encrypt=maybe",
            "mssql://sa:secret@localhost/app?foo=1",
        ] {
            let error = MsSqlDriver::new(url).unwrap_err();
            assert!(matches!(error, DbError::Config { .. }), "{url}: {error:?}");
        }
    }
}
