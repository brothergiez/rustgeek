//! Databases: the SQL layer of `rustgeek-database` and its drivers.
//!
//! Enable a driver with the `postgres`, `mysql`, `mssql` or `sqlite` feature,
//! or the MongoDB adapter with `mongodb`. [`connect`] picks the SQL driver from
//! the URL of the `[database]` configuration section:
//!
//! ```toml
//! [database]
//! url = "${DATABASE_URL}"          # postgres://…, mysql://…, mssql://… or sqlite:…
//! max_connections = 10
//! min_connections = 1
//! acquire_timeout = 30            # seconds
//! idle_timeout = 600              # seconds, 0 keeps idle connections forever
//! max_lifetime = 1800             # seconds, 0 never recycles connections
//! slow_query_threshold = 1000     # milliseconds, 0 disables slow query warnings
//! ```
//!
//! ```ignore
//! let settings: DatabaseSettings = config.get_or_default("database")?;
//! let db = rustgeek::database::connect(&settings).await?;
//! Migrator::from_dir("migrations")?.run(&db).await?;
//!
//! // Handlers and services receive the pool through dependency injection.
//! app.services().instance(db);
//! ```

use std::time::Duration;

use rustgeek_config::Secret;
use rustgeek_middleware::Metrics;
use serde::Deserialize;

pub use rustgeek_database::*;

#[cfg(feature = "mongodb")]
pub use rustgeek_mongodb as mongodb;
#[cfg(feature = "mssql")]
pub use rustgeek_mssql as mssql;
#[cfg(feature = "mysql")]
pub use rustgeek_mysql as mysql;
#[cfg(feature = "postgres")]
pub use rustgeek_postgres as postgres;
#[cfg(feature = "sqlite")]
pub use rustgeek_sqlite as sqlite;

/// The `[database]` configuration section.
///
/// The URL is a [`Secret`], so it never appears in logs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct DatabaseSettings {
    /// The connection URL, such as `postgres://app:secret@localhost:5432/app`.
    pub url: Secret<String>,
    /// Maximum open connections. Defaults to `10`.
    pub max_connections: u32,
    /// Connections opened at startup and kept open. Defaults to `1`.
    pub min_connections: u32,
    /// Seconds to wait for a free connection. Defaults to `30`.
    pub acquire_timeout: u64,
    /// Seconds after which an idle connection is closed; `0` disables. Defaults to `600`.
    pub idle_timeout: u64,
    /// Seconds after which a connection is recycled; `0` disables. Defaults to `1800`.
    pub max_lifetime: u64,
    /// Milliseconds after which a query is logged as slow; `0` disables. Defaults to `1000`.
    pub slow_query_threshold: u64,
}

impl Default for DatabaseSettings {
    fn default() -> Self {
        Self {
            url: Secret::default(),
            max_connections: 10,
            min_connections: 1,
            acquire_timeout: 30,
            idle_timeout: 600,
            max_lifetime: 1800,
            slow_query_threshold: 1000,
        }
    }
}

impl DatabaseSettings {
    /// Settings for `url` with default pool settings.
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: Secret::new(url.into()),
            ..Self::default()
        }
    }

    /// The pool options described by these settings.
    pub fn pool_options(&self) -> PoolOptions {
        let seconds = |value: u64| (value > 0).then(|| Duration::from_secs(value));
        PoolOptions::new()
            .max_connections(self.max_connections)
            .min_connections(self.min_connections)
            .acquire_timeout(Duration::from_secs(self.acquire_timeout))
            .idle_timeout(seconds(self.idle_timeout))
            .max_lifetime(seconds(self.max_lifetime))
    }

    /// The slow query threshold, or `None` when disabled.
    pub fn slow_query_threshold(&self) -> Option<Duration> {
        (self.slow_query_threshold > 0).then(|| Duration::from_millis(self.slow_query_threshold))
    }

    /// The URL scheme, such as `postgres` or `sqlite`.
    pub fn scheme(&self) -> Option<&str> {
        let url = self.url.expose();
        if url.starts_with("sqlite:") {
            Some("sqlite")
        } else {
            url.split_once("://").map(|(scheme, _)| scheme)
        }
    }
}

/// Exports the query and pool statistics of `database` with the request
/// metrics, as `database_queries_total`, `database_query_errors_total`,
/// `database_query_seconds_total`, `database_connections`,
/// `database_connections_idle` and `database_connections_max`.
///
/// ```ignore
/// app.metrics(rustgeek::database::observe(Metrics::new(), &db));
/// ```
///
/// # Panics
///
/// Panics when `metrics` already observes a database.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn observe(metrics: Metrics, database: &Database) -> Metrics {
    let db = || database.clone();
    let (queries, errors, seconds) = (db(), db(), db());
    let (connections, idle, max) = (db(), db(), db());
    metrics
        .counter("database_queries_total", "Statements run.", move || {
            queries.statistics().queries as f64
        })
        .counter(
            "database_query_errors_total",
            "Statements that failed.",
            move || errors.statistics().errors as f64,
        )
        .counter(
            "database_query_seconds_total",
            "Time spent running statements.",
            move || seconds.statistics().query_time.as_secs_f64(),
        )
        .gauge("database_connections", "Open connections.", move || {
            f64::from(connections.statistics().connections)
        })
        .gauge(
            "database_connections_idle",
            "Idle connections.",
            move || f64::from(idle.statistics().idle_connections),
        )
        .gauge(
            "database_connections_max",
            "Largest number of connections.",
            move || f64::from(max.statistics().max_connections),
        )
}

/// Connects to the SQL database described by `settings`, choosing the driver
/// from the URL (`postgres`, `postgresql`, `mysql`, `mssql`, `sqlserver` or
/// `sqlite`), and checks that it is reachable.
///
/// Fails with [`DbError::Config`] when the URL is missing or its driver is not
/// enabled.
pub async fn connect(settings: &DatabaseSettings) -> Result<Database, DbError> {
    let url = settings.url.expose();
    if url.is_empty() {
        return Err(DbError::config("database.url is not set"));
    }
    #[allow(unused_variables)]
    let options = settings.pool_options();
    let database: Result<Database, DbError> = match settings.scheme().unwrap_or_default() {
        #[cfg(feature = "postgres")]
        "postgres" | "postgresql" => rustgeek_postgres::connect(url, options).await,
        #[cfg(feature = "mysql")]
        "mysql" => rustgeek_mysql::connect(url, options).await,
        #[cfg(feature = "mssql")]
        "mssql" | "sqlserver" => rustgeek_mssql::connect(url, options).await,
        #[cfg(feature = "sqlite")]
        "sqlite" => rustgeek_sqlite::connect(url, options).await,
        scheme => Err(DbError::config(format!(
            "no SQL driver for `{scheme}` URLs; enable the `postgres`, `mysql`, \
             `mssql` or `sqlite` feature of rustgeek"
        ))),
    };
    database.map(|database| database.slow_query_threshold(settings.slow_query_threshold()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_the_url() {
        let settings = DatabaseSettings::new("postgres://app:hunter2@db/app");
        let debug = format!("{settings:?}");
        assert!(!debug.contains("hunter2"), "{debug}");
        assert_eq!(settings.scheme(), Some("postgres"));
    }

    #[test]
    fn builds_pool_options() {
        let settings = DatabaseSettings {
            max_connections: 4,
            acquire_timeout: 5,
            idle_timeout: 0,
            slow_query_threshold: 0,
            ..DatabaseSettings::default()
        };
        let options = settings.pool_options();
        assert_eq!(options.get_max_connections(), 4);
        assert_eq!(options.get_min_connections(), 1);
        assert_eq!(options.get_acquire_timeout(), Duration::from_secs(5));
        assert_eq!(settings.slow_query_threshold(), None);
    }

    #[cfg(feature = "postgres")]
    #[test]
    fn exports_statistics_without_connecting() {
        let driver = rustgeek_postgres::PgDriver::new("postgres://app@localhost/app").unwrap();
        let database = Database::new(driver, PoolOptions::new().max_connections(3));
        let metrics = observe(Metrics::new(), &database).render();
        assert!(metrics.contains("database_queries_total 0\n"), "{metrics}");
        assert!(
            metrics.contains("database_connections_max 3\n"),
            "{metrics}"
        );
    }

    #[tokio::test]
    async fn rejects_missing_and_unknown_urls() {
        let error = connect(&DatabaseSettings::default()).await.unwrap_err();
        assert!(error.to_string().contains("database.url is not set"));

        let error = connect(&DatabaseSettings::new("redis://localhost"))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("no SQL driver for `redis`"));
    }

    #[test]
    fn reads_a_sqlite_scheme_without_slashes() {
        let settings = DatabaseSettings::new("sqlite:app.db");
        assert_eq!(settings.scheme(), Some("sqlite"));
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn connects_to_sqlite() {
        let settings = DatabaseSettings {
            max_connections: 1,
            min_connections: 1,
            ..DatabaseSettings::new("sqlite::memory:")
        };
        let db = connect(&settings).await.unwrap();
        db.sql("CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT NOT NULL)")
            .execute()
            .await
            .unwrap();
    }
}
