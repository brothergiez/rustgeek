use std::fmt;
use std::time::Duration;

use forgeapi_core::{BoxError, BoxFuture, Bytes};
use forgeapi_error::ForgeError;

/// A cache operation failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum CacheError {
    /// The backend could not be reached or rejected the operation.
    Store(BoxError),
    /// A value could not be converted to or from JSON.
    Serialization(serde_json::Error),
}

impl CacheError {
    /// A backend failure.
    pub fn store(error: impl Into<BoxError>) -> Self {
        CacheError::Store(error.into())
    }
}

impl fmt::Display for CacheError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CacheError::Store(error) => write!(f, "cache store failed: {error}"),
            CacheError::Serialization(error) => write!(f, "cached value is invalid: {error}"),
        }
    }
}

impl std::error::Error for CacheError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            CacheError::Store(error) => Some(&**error),
            CacheError::Serialization(error) => Some(error),
        }
    }
}

impl From<serde_json::Error> for CacheError {
    fn from(error: serde_json::Error) -> Self {
        CacheError::Serialization(error)
    }
}

/// Cache failures are server errors; their details are not sent to clients.
impl From<CacheError> for ForgeError {
    fn from(error: CacheError) -> Self {
        ForgeError::internal("cache operation failed").with_source(error)
    }
}

/// A key-value store with expiry.
///
/// Keys are UTF-8 strings. A `ttl` of `None` keeps the value until it is deleted
/// or evicted; stores are allowed to evict values at any time.
pub trait CacheStore: Send + Sync + 'static {
    /// The value of `key`, unless missing or expired.
    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<Option<Bytes>, CacheError>>;

    /// Stores `value` under `key`, replacing any previous value.
    fn set<'a>(
        &'a self,
        key: &'a str,
        value: Bytes,
        ttl: Option<Duration>,
    ) -> BoxFuture<'a, Result<(), CacheError>>;

    /// Stores `value` only when `key` is absent, atomically. Returns whether it
    /// was stored.
    fn add<'a>(
        &'a self,
        key: &'a str,
        value: Bytes,
        ttl: Option<Duration>,
    ) -> BoxFuture<'a, Result<bool, CacheError>>;

    /// Removes `key`. Returns whether it existed.
    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<bool, CacheError>>;

    /// Removes every key starting with `prefix` and returns how many.
    fn delete_prefix<'a>(&'a self, prefix: &'a str) -> BoxFuture<'a, Result<u64, CacheError>>;
}
