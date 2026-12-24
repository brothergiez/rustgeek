//! Background jobs.
//!
//! Enable the `jobs` feature. [`connect`] opens the queue named by `[queue]`
//! in the configuration, the way Laravel reads `QUEUE_CONNECTION`.

use rustgeek_config::Config;
use serde::Deserialize;

pub use rustgeek_jobs::*;

/// The `[queue]` configuration section.
///
/// ```toml
/// [queue]
/// connection = "sync"   # sync, memory, database, redis or sqs
/// name = "default"
/// ```
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct QueueSettings {
    /// `sync`, `memory`, `database`, `redis` or `sqs`. Defaults to `sync`.
    pub connection: String,
    /// Queue name. Defaults to `default`.
    pub name: String,
    /// Redis URL, used when `connection` is `redis`.
    pub url: String,
    /// AWS region, used when `connection` is `sqs`.
    pub region: String,
    /// SQS queue URL.
    pub queue_url: String,
    /// AWS access key.
    pub access_key: String,
    /// AWS secret key.
    pub secret_key: String,
}

impl Default for QueueSettings {
    fn default() -> Self {
        Self {
            connection: "sync".to_owned(),
            name: "default".to_owned(),
            url: String::new(),
            region: String::new(),
            queue_url: String::new(),
            access_key: String::new(),
            secret_key: String::new(),
        }
    }
}

fn store(error: impl std::fmt::Display) -> QueueError {
    QueueError::store(error.to_string())
}

/// Opens the queue described by `[queue]`.
///
/// `sync` runs a job in the process that dispatches it. `database` needs the
/// `database` feature and a PostgreSQL or MySQL URL. `redis` needs the `redis`
/// feature. `sqs` needs the `sqs` feature.
pub async fn connect(config: &Config) -> Result<Queue, QueueError> {
    let settings: QueueSettings = config.get_or_default("queue").map_err(store)?;
    let connection = if settings.connection.is_empty() {
        "sync"
    } else {
        settings.connection.as_str()
    };
    let queue = match connection {
        "sync" => Queue::sync(),
        "memory" => Queue::memory(),
        "database" => database_queue(config).await?,
        "redis" => redis_queue(&settings).await?,
        "sqs" => sqs_queue(config, &settings).await?,
        other => {
            return Err(QueueError::store(format!(
                "unknown queue connection `{other}`; use sync, memory, database, redis or sqs"
            )));
        }
    };
    if settings.name.is_empty() || settings.name == "default" {
        Ok(queue)
    } else {
        Ok(queue.named(&settings.name))
    }
}

async fn database_queue(config: &Config) -> Result<Queue, QueueError> {
    #[cfg(all(feature = "database", feature = "jobs"))]
    {
        let mut settings: crate::database::DatabaseSettings =
            config.get_or_default("database").map_err(store)?;
        if settings.url.expose().is_empty() {
            let url = std::env::var("DATABASE_URL").unwrap_or_default();
            if url.is_empty() {
                return Err(QueueError::store(
                    "set DATABASE_URL, or `database.url`, for the database queue",
                ));
            }
            settings.url = crate::database::DatabaseSettings::new(url).url;
        }
        let db = crate::database::connect(&settings).await.map_err(store)?;
        match db.dialect() {
            crate::database::Dialect::Postgres | crate::database::Dialect::MySql => {}
            _ => {
                return Err(QueueError::store(
                    "the database queue needs PostgreSQL or MySQL; use redis or sync",
                ));
            }
        }
        let store = DatabaseQueue::new(db);
        store.install().await?;
        Ok(Queue::new(store))
    }
    #[cfg(not(all(feature = "database", feature = "jobs")))]
    {
        let _ = config;
        Err(QueueError::store(
            "the database queue needs the `database` feature",
        ))
    }
}

async fn redis_queue(settings: &QueueSettings) -> Result<Queue, QueueError> {
    #[cfg(feature = "redis")]
    {
        let url = if settings.url.is_empty() {
            std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned())
        } else {
            settings.url.clone()
        };
        let redis = crate::redis::Redis::connect(&url).await.map_err(store)?;
        Ok(redis.queue())
    }
    #[cfg(not(feature = "redis"))]
    {
        let _ = settings;
        Err(QueueError::store(
            "the redis queue needs the `redis` feature",
        ))
    }
}

async fn sqs_queue(config: &Config, settings: &QueueSettings) -> Result<Queue, QueueError> {
    #[cfg(feature = "sqs")]
    {
        let sqs = crate::cloud::Sqs::new(
            settings.region.clone(),
            settings.queue_url.clone(),
            settings.access_key.clone(),
            settings.secret_key.clone(),
        )
        .map_err(store)?;
        #[cfg(feature = "database")]
        {
            if let Some(failed) = failed_jobs(config).await? {
                return Ok(Queue::new(DurableSqs {
                    inner: crate::cloud::SqsQueue::new(sqs),
                    failed,
                }));
            }
        }
        #[cfg(not(feature = "database"))]
        let _ = config;
        Ok(Queue::new(crate::cloud::SqsQueue::new(sqs)))
    }
    #[cfg(not(feature = "sqs"))]
    {
        let _ = (config, settings);
        Err(QueueError::store("the sqs queue needs the `sqs` feature"))
    }
}

#[cfg(all(feature = "sqs", feature = "database"))]
async fn failed_jobs(config: &Config) -> Result<Option<FailedJobs>, QueueError> {
    let mut settings: crate::database::DatabaseSettings =
        config.get_or_default("database").map_err(store)?;
    if settings.url.expose().is_empty() {
        let url = std::env::var("DATABASE_URL").unwrap_or_default();
        if url.is_empty() {
            return Ok(None);
        }
        settings.url = crate::database::DatabaseSettings::new(url).url;
    }
    let db = crate::database::connect(&settings).await.map_err(store)?;
    if !matches!(
        db.dialect(),
        crate::database::Dialect::Postgres | crate::database::Dialect::MySql
    ) {
        return Ok(None);
    }
    let failed = FailedJobs::new(db);
    failed.install().await?;
    Ok(Some(failed))
}

/// SQS jobs whose failures are kept in the database.
#[cfg(all(feature = "sqs", feature = "database"))]
struct DurableSqs {
    inner: crate::cloud::SqsQueue,
    failed: FailedJobs,
}

#[cfg(all(feature = "sqs", feature = "database"))]
impl QueueStore for DurableSqs {
    fn push<'a>(&'a self, queue: &'a str, job: NewJob) -> BoxFuture<'a, Result<(), QueueError>> {
        self.inner.push(queue, job)
    }

    fn reserve<'a>(
        &'a self,
        queue: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<Option<ReservedJob>, QueueError>> {
        self.inner.reserve(queue, now)
    }

    fn complete<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        self.inner.complete(queue, id, token)
    }

    fn release<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
        available_at: u64,
        error: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        self.inner.release(queue, id, token, available_at, error)
    }

    fn postpone<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
        available_at: u64,
        error: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        self.inner.postpone(queue, id, token, available_at, error)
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
            if !self.inner.fail(queue, id, token, error, now).await? {
                return Ok(false);
            }
            let Some(job) = self
                .inner
                .failed(queue, 50)
                .await?
                .into_iter()
                .find(|job| job.id == id)
            else {
                return Ok(true);
            };
            self.failed.keep(queue, &job).await?;
            self.inner.forget(queue, id).await?;
            Ok(true)
        })
    }

    fn failed<'a>(
        &'a self,
        queue: &'a str,
        limit: usize,
    ) -> BoxFuture<'a, Result<Vec<FailedJob>, QueueError>> {
        Box::pin(async move { self.failed.list(queue, limit).await })
    }

    fn retry<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let Some(job) = self.failed.take(queue, id).await? else {
                return Ok(false);
            };
            self.inner
                .push(
                    queue,
                    NewJob::new(
                        job.id,
                        job.name,
                        job.payload,
                        job.attempts.max(1),
                        std::time::Duration::from_secs(60),
                        now,
                    ),
                )
                .await?;
            Ok(true)
        })
    }

    fn forget<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move { self.failed.forget(queue, id).await })
    }

    fn size<'a>(
        &'a self,
        queue: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<QueueSize, QueueError>> {
        Box::pin(async move {
            let mut size = self.inner.size(queue, now).await?;
            size.failed = self.failed.count(queue).await?;
            Ok(size)
        })
    }
}
