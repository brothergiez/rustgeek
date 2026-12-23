//! Redis for ForgeApi: a cache store and a job queue.
//!
//! ```no_run
//! use forgeapi_redis::Redis;
//!
//! # async fn example() -> Result<(), forgeapi_redis::RedisError> {
//! let redis = Redis::connect("redis://127.0.0.1:6379").await?;
//! let cache = redis.cache();
//! let queue = redis.queue();
//! # Ok(())
//! # }
//! ```
//!
//! Connections are not encrypted: `rediss://` URLs are not supported yet.

mod cache;
mod queue;

use std::fmt;
use std::time::Duration;

use forgeapi_cache::Cache;
use forgeapi_jobs::Queue;
use redis::aio::{ConnectionManager, ConnectionManagerConfig};

pub use cache::RedisCache;
pub use queue::RedisQueue;
pub use redis::RedisError;

/// The prefix of every key unless another one is chosen.
const DEFAULT_PREFIX: &str = "forge";

/// How long the queue waits for an answer. Giving up sooner could lose a
/// reservation the server went on to make, delaying the job until its lease ends.
const QUEUE_RESPONSE_TIMEOUT: Duration = Duration::from_secs(10);

/// A connection to Redis that reconnects when it is lost.
///
/// Cloning is cheap and shares the connection.
#[derive(Clone)]
pub struct Redis {
    connection: ConnectionManager,
    /// Apart from the cache, which must not hold up requests for long.
    queue_connection: ConnectionManager,
    prefix: String,
}

impl Redis {
    /// Connects to a `redis://[user:password@]host:port[/database]` URL.
    pub async fn connect(url: &str) -> Result<Self, RedisError> {
        let client = redis::Client::open(url)?;
        let connection = client.get_connection_manager().await?;
        let patient =
            ConnectionManagerConfig::new().set_response_timeout(Some(QUEUE_RESPONSE_TIMEOUT));
        let queue_connection = client.get_connection_manager_with_config(patient).await?;
        Ok(Self {
            connection,
            queue_connection,
            prefix: DEFAULT_PREFIX.to_owned(),
        })
    }

    /// Starts every key with `prefix` instead of `forge`, to share a database
    /// between applications.
    #[must_use]
    pub fn prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = prefix.into();
        self
    }

    /// Checks that the server answers.
    pub async fn ping(&self) -> Result<(), RedisError> {
        redis::cmd("PING")
            .query_async(&mut self.connection.clone())
            .await
    }

    /// The store behind [`cache`](Self::cache).
    pub fn cache_store(&self) -> RedisCache {
        RedisCache::new(self.connection.clone(), &self.prefix)
    }

    /// The store behind [`queue`](Self::queue).
    pub fn queue_store(&self) -> RedisQueue {
        RedisQueue::new(self.queue_connection.clone(), &self.prefix)
    }

    /// A typed cache.
    pub fn cache(&self) -> Cache {
        Cache::new(self.cache_store())
    }

    /// The default job queue.
    pub fn queue(&self) -> Queue {
        Queue::new(self.queue_store())
    }
}

impl fmt::Debug for Redis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Redis")
            .field("prefix", &self.prefix)
            .finish_non_exhaustive()
    }
}
