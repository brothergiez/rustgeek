use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use forgeapi_core::{BoxFuture, Bytes};
use tokio::time::Instant;

use crate::store::{CacheError, CacheStore};

/// The default number of entries a [`MemoryCache`] holds.
const DEFAULT_CAPACITY: usize = 10_000;

/// The default size of the keys and values a [`MemoryCache`] holds: 64 MiB.
const DEFAULT_MAX_BYTES: usize = 64 * 1024 * 1024;

/// A cache inside the process, evicting the least recently used entries when it
/// holds too many or too much.
///
/// Each instance of an application has its own contents; use a shared store such
/// as Redis when they must agree.
#[derive(Debug)]
pub struct MemoryCache {
    entries: Mutex<Entries>,
    capacity: usize,
    max_bytes: usize,
}

#[derive(Debug, Default)]
struct Entries {
    values: HashMap<String, Entry>,
    /// Keys by the time of their last use, oldest first.
    recency: BTreeMap<u64, String>,
    clock: u64,
    /// Total length of the keys and values.
    bytes: usize,
}

#[derive(Debug)]
struct Entry {
    value: Bytes,
    expires: Option<Instant>,
    used: u64,
}

impl Entry {
    fn is_expired(&self) -> bool {
        self.expires
            .is_some_and(|expires| expires <= Instant::now())
    }
}

impl Entries {
    fn remove(&mut self, key: &str) -> Option<Entry> {
        let entry = self.values.remove(key)?;
        self.recency.remove(&entry.used);
        self.bytes -= key.len() + entry.value.len();
        Some(entry)
    }

    /// The live entry of `key`, marked as just used.
    fn touch(&mut self, key: &str) -> Option<&Entry> {
        if self.values.get(key)?.is_expired() {
            self.remove(key);
            return None;
        }
        self.clock += 1;
        let entry = self.values.get_mut(key)?;
        self.recency.remove(&entry.used);
        entry.used = self.clock;
        self.recency.insert(self.clock, key.to_owned());
        Some(entry)
    }

    fn insert(
        &mut self,
        key: &str,
        value: Bytes,
        ttl: Option<Duration>,
        capacity: usize,
        max_bytes: usize,
    ) {
        self.remove(key);
        let size = key.len() + value.len();
        // Too large to ever fit, so not worth emptying the cache for.
        if size > max_bytes {
            return;
        }
        while self.values.len() >= capacity || self.bytes + size > max_bytes {
            let Some((_, oldest)) = self.recency.pop_first() else {
                break;
            };
            self.remove(&oldest);
        }
        self.bytes += size;
        self.clock += 1;
        self.recency.insert(self.clock, key.to_owned());
        // A time too far to represent means no expiry.
        let expires = ttl.and_then(|ttl| Instant::now().checked_add(ttl));
        let used = self.clock;
        self.values.insert(
            key.to_owned(),
            Entry {
                value,
                expires,
                used,
            },
        );
    }
}

impl Default for MemoryCache {
    fn default() -> Self {
        Self::with_capacity(DEFAULT_CAPACITY)
    }
}

impl MemoryCache {
    /// A cache of up to 10,000 entries and 64 MiB.
    pub fn new() -> Self {
        Self::default()
    }

    /// A cache of up to `capacity` entries, at least one, and 64 MiB.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: Mutex::default(),
            capacity: capacity.max(1),
            max_bytes: DEFAULT_MAX_BYTES,
        }
    }

    /// Limits the total length of the keys and values. A value that does not
    /// fit by itself is not stored.
    #[must_use]
    pub fn max_bytes(mut self, bytes: usize) -> Self {
        self.max_bytes = bytes;
        self
    }

    fn lock(&self) -> MutexGuard<'_, Entries> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Number of stored entries, including expired ones not yet removed.
    pub fn len(&self) -> usize {
        self.lock().values.len()
    }

    /// Whether nothing is stored.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn ready<'a, T: Send + 'a>(value: T) -> BoxFuture<'a, T> {
    Box::pin(std::future::ready(value))
}

impl CacheStore for MemoryCache {
    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<Option<Bytes>, CacheError>> {
        ready(Ok(self.lock().touch(key).map(|entry| entry.value.clone())))
    }

    fn set<'a>(
        &'a self,
        key: &'a str,
        value: Bytes,
        ttl: Option<Duration>,
    ) -> BoxFuture<'a, Result<(), CacheError>> {
        self.lock()
            .insert(key, value, ttl, self.capacity, self.max_bytes);
        ready(Ok(()))
    }

    fn add<'a>(
        &'a self,
        key: &'a str,
        value: Bytes,
        ttl: Option<Duration>,
    ) -> BoxFuture<'a, Result<bool, CacheError>> {
        let mut entries = self.lock();
        let absent = entries.touch(key).is_none();
        if absent {
            entries.insert(key, value, ttl, self.capacity, self.max_bytes);
        }
        ready(Ok(absent))
    }

    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<bool, CacheError>> {
        let removed = self.lock().remove(key);
        ready(Ok(removed.is_some_and(|entry| !entry.is_expired())))
    }

    fn delete_prefix<'a>(&'a self, prefix: &'a str) -> BoxFuture<'a, Result<u64, CacheError>> {
        let mut entries = self.lock();
        let keys: Vec<String> = entries
            .values
            .keys()
            .filter(|key| key.starts_with(prefix))
            .cloned()
            .collect();
        for key in &keys {
            entries.remove(key);
        }
        ready(Ok(keys.len() as u64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn get(cache: &MemoryCache, key: &str) -> Option<Bytes> {
        cache.get(key).await.unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn expires_values() {
        let cache = MemoryCache::new();
        let ttl = Some(Duration::from_secs(10));
        cache.set("a", Bytes::from("1"), ttl).await.unwrap();

        tokio::time::advance(Duration::from_secs(9)).await;
        assert_eq!(get(&cache, "a").await, Some(Bytes::from("1")));
        assert!(!cache.add("a", Bytes::from("2"), ttl).await.unwrap());

        tokio::time::advance(Duration::from_secs(1)).await;
        assert_eq!(get(&cache, "a").await, None);
        assert!(cache.add("a", Bytes::from("2"), None).await.unwrap());
        assert_eq!(get(&cache, "a").await, Some(Bytes::from("2")));
    }

    #[tokio::test]
    async fn evicts_the_least_recently_used() {
        let cache = MemoryCache::with_capacity(2);
        cache.set("a", Bytes::from("1"), None).await.unwrap();
        cache.set("b", Bytes::from("2"), None).await.unwrap();
        get(&cache, "a").await;
        cache.set("c", Bytes::from("3"), None).await.unwrap();

        assert_eq!(cache.len(), 2);
        assert_eq!(get(&cache, "b").await, None);
        assert!(get(&cache, "a").await.is_some());
        assert!(get(&cache, "c").await.is_some());
    }

    #[tokio::test]
    async fn stays_within_its_size() {
        let cache = MemoryCache::new().max_bytes(10);
        cache.set("a", Bytes::from("1234"), None).await.unwrap();
        cache.set("b", Bytes::from("1234"), None).await.unwrap();
        cache.set("c", Bytes::from("1234"), None).await.unwrap();
        assert_eq!(cache.len(), 2);
        assert_eq!(get(&cache, "a").await, None);

        // Replacing and deleting give the space back.
        cache.set("b", Bytes::from("1"), None).await.unwrap();
        cache.delete("c").await.unwrap();
        cache.set("d", Bytes::from("123456"), None).await.unwrap();
        assert_eq!(cache.len(), 2);

        // Too large for the whole cache.
        cache
            .set("e", Bytes::from("1234567890"), None)
            .await
            .unwrap();
        assert_eq!(get(&cache, "e").await, None);
        assert_eq!(cache.len(), 2);
    }

    #[tokio::test]
    async fn deletes_by_prefix() {
        let cache = MemoryCache::new();
        for key in ["users:1", "users:2", "posts:1"] {
            cache.set(key, Bytes::from("x"), None).await.unwrap();
        }

        assert_eq!(cache.delete_prefix("users:").await.unwrap(), 2);
        assert!(!cache.delete("users:1").await.unwrap());
        assert!(cache.delete("posts:1").await.unwrap());
        assert!(cache.is_empty());
    }
}
