//! Redis for ForgeApi: a cache store and a job queue.
//!
//! ```no_run
//! use rustgeek_redis::Redis;
//!
//! # async fn example() -> Result<(), rustgeek_redis::CacheError> {
//! let redis = Redis::connect("redis://127.0.0.1:6379").await?;
//! let cache = redis.cache();
//! let queue = redis.queue();
//! # Ok(())
//! # }
//! ```
//!
//! # TLS
//!
//! Use a `rediss://` URL to connect over TLS, checking the server's certificate
//! and host name against the public root authorities. For a private authority,
//! use [`Redis::connect_with_root_cert`]. `redis://` URLs are not encrypted.

mod cache;
mod queue;

use std::fmt;
use std::path::Path;
use std::time::Duration;

use redis::aio::{ConnectionManager, ConnectionManagerConfig};
use redis::{Client, TlsCertificates};
use rustgeek_cache::Cache;
use rustgeek_jobs::Queue;
use rustls::crypto::{CryptoProvider, aws_lc_rs};

pub use cache::RedisCache;
pub use queue::RedisQueue;
pub use rustgeek_cache::CacheError;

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
    /// Connects to a `redis://[user:password@]host:port[/database]` URL, or
    /// `rediss://` for TLS.
    pub async fn connect(url: &str) -> Result<Self, CacheError> {
        ensure_crypto_provider();
        Self::open(Client::open(url).map_err(CacheError::store)?).await
    }

    /// Connects to a `rediss://` URL whose certificate is signed by the
    /// authority in the PEM file `root_cert`.
    pub async fn connect_with_root_cert(
        url: &str,
        root_cert: impl AsRef<Path>,
    ) -> Result<Self, CacheError> {
        let path = root_cert.as_ref();
        let certificate = std::fs::read(path).map_err(|error| {
            CacheError::store(format!("root certificate {}: {error}", path.display()))
        })?;
        ensure_crypto_provider();
        let certificates = TlsCertificates {
            client_tls: None,
            root_cert: Some(certificate),
        };
        Self::open(Client::build_with_tls(url, certificates).map_err(CacheError::store)?).await
    }

    async fn open(client: Client) -> Result<Self, CacheError> {
        let connection = client
            .get_connection_manager()
            .await
            .map_err(CacheError::store)?;
        let patient =
            ConnectionManagerConfig::new().set_response_timeout(Some(QUEUE_RESPONSE_TIMEOUT));
        let queue_connection = client
            .get_connection_manager_with_config(patient)
            .await
            .map_err(CacheError::store)?;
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
    pub async fn ping(&self) -> Result<(), CacheError> {
        redis::cmd("PING")
            .query_async(&mut self.connection.clone())
            .await
            .map_err(CacheError::store)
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

/// The Redis client takes rustls' process-wide provider, which rustls cannot
/// choose by itself when the application's dependencies enable several.
fn ensure_crypto_provider() {
    if CryptoProvider::get_default().is_none() {
        // Losing a race to install one is fine.
        let _ = aws_lc_rs::default_provider().install_default();
    }
}

impl fmt::Debug for Redis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Redis")
            .field("prefix", &self.prefix)
            .finish_non_exhaustive()
    }
}
