use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use rustgeek_core::Bytes;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::memory::MemoryCache;
use crate::store::{CacheError, CacheStore};

/// The namespace of keys unless another one is chosen.
const DEFAULT_NAMESPACE: &str = "cache";

/// A typed handle on a [`CacheStore`], storing values as JSON.
///
/// Cloning is cheap and shares the store. Register one in the container to
/// inject it into services.
#[derive(Clone)]
pub struct Cache {
    store: Arc<dyn CacheStore>,
    namespace: String,
}

impl Cache {
    /// A cache backed by `store`.
    pub fn new(store: impl CacheStore) -> Self {
        Self {
            store: Arc::new(store),
            namespace: DEFAULT_NAMESPACE.to_owned(),
        }
    }

    /// A cache inside the process.
    pub fn memory() -> Self {
        Self::new(MemoryCache::new())
    }

    /// A handle whose keys are kept apart under `name`, inside this namespace.
    #[must_use]
    pub fn namespaced(&self, name: &str) -> Self {
        Self {
            store: self.store.clone(),
            namespace: self.key(name),
        }
    }

    /// The full key that `key` is stored under.
    pub fn key(&self, key: &str) -> String {
        format!("{}:{key}", self.namespace)
    }

    /// The store behind the handle.
    pub fn store(&self) -> &Arc<dyn CacheStore> {
        &self.store
    }

    /// The value of `key`, if present.
    pub async fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, CacheError> {
        let value = self.store.get(&self.key(key)).await?;
        value
            .map(|bytes| serde_json::from_slice(&bytes))
            .transpose()
            .map_err(CacheError::from)
    }

    /// Stores `value` until it is deleted or evicted.
    pub async fn set<T: Serialize + ?Sized>(&self, key: &str, value: &T) -> Result<(), CacheError> {
        let value = encode(value)?;
        self.store.set(&self.key(key), value, None).await
    }

    /// Stores `value` for `ttl`.
    pub async fn set_for<T: Serialize + ?Sized>(
        &self,
        key: &str,
        value: &T,
        ttl: Duration,
    ) -> Result<(), CacheError> {
        let value = encode(value)?;
        self.store.set(&self.key(key), value, Some(ttl)).await
    }

    /// Stores `value` for `ttl` only when `key` is absent. Returns whether it was
    /// stored, so it also works as a lock that expires.
    pub async fn add<T: Serialize + ?Sized>(
        &self,
        key: &str,
        value: &T,
        ttl: Duration,
    ) -> Result<bool, CacheError> {
        let value = encode(value)?;
        self.store.add(&self.key(key), value, Some(ttl)).await
    }

    /// Removes `key`. Returns whether it existed.
    pub async fn delete(&self, key: &str) -> Result<bool, CacheError> {
        self.store.delete(&self.key(key)).await
    }

    /// Removes everything in this namespace and returns how many values.
    pub async fn clear(&self) -> Result<u64, CacheError> {
        self.store.delete_prefix(&self.key("")).await
    }

    /// The cached value of `key`, or the result of `compute`, cached for `ttl`.
    ///
    /// A cache that fails is logged and bypassed, so an outage of the store does
    /// not fail requests. Errors from `compute` are returned and not cached.
    pub async fn remember<T, E, F, Fut>(&self, key: &str, ttl: Duration, compute: F) -> Result<T, E>
    where
        T: Serialize + DeserializeOwned,
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, E>>,
    {
        match self.get(key).await {
            Ok(Some(value)) => return Ok(value),
            Ok(None) => {}
            Err(error) => tracing::warn!(key, %error, "cache read failed"),
        }
        let value = compute().await?;
        match encode(&value) {
            Ok(bytes) => {
                if let Err(error) = self.store.set(&self.key(key), bytes, Some(ttl)).await {
                    tracing::warn!(key, %error, "cache write failed");
                }
            }
            Err(error) => tracing::warn!(key, %error, "value cannot be cached"),
        }
        Ok(value)
    }
}

fn encode<T: Serialize + ?Sized>(value: &T) -> Result<Bytes, CacheError> {
    Ok(Bytes::from(serde_json::to_vec(value)?))
}

impl fmt::Debug for Cache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cache")
            .field("namespace", &self.namespace)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TTL: Duration = Duration::from_secs(60);

    #[tokio::test]
    async fn keeps_namespaces_apart() {
        let cache = Cache::memory();
        let users = cache.namespaced("users");
        let posts = cache.namespaced("posts");
        users.set("1", "Ana").await.unwrap();
        posts.set("1", "Hello").await.unwrap();

        assert_eq!(users.get::<String>("1").await.unwrap().unwrap(), "Ana");
        assert_eq!(users.clear().await.unwrap(), 1);
        assert_eq!(users.get::<String>("1").await.unwrap(), None);
        assert!(posts.get::<String>("1").await.unwrap().is_some());
    }

    #[tokio::test]
    async fn computes_once() {
        let cache = Cache::memory();
        let remember = |value: u32| cache.remember("n", TTL, move || async move { Ok(value) });

        assert_eq!(remember(1).await, Ok::<_, String>(1));
        assert_eq!(remember(2).await, Ok(1));
    }

    #[tokio::test]
    async fn does_not_cache_errors_or_fail_on_bad_values() {
        let cache = Cache::memory();
        let failed: Result<u32, &str> = cache.remember("n", TTL, || async { Err("no") }).await;
        assert_eq!(failed, Err("no"));
        assert_eq!(cache.get::<u32>("n").await.unwrap(), None);

        // A value written by an older version of the program.
        cache.set("n", "text").await.unwrap();
        assert!(cache.get::<u32>("n").await.is_err());
        let value: Result<u32, &str> = cache.remember("n", TTL, || async { Ok(5) }).await;
        assert_eq!(value, Ok(5));
        assert_eq!(cache.get::<u32>("n").await.unwrap(), Some(5));
    }
}
