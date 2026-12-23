use std::fmt;
use std::time::Duration;

use forgeapi_cache::{CacheError, CacheStore};
use forgeapi_core::{BoxFuture, Bytes};
use redis::aio::ConnectionManager;

/// A [`CacheStore`] in Redis, shared by every instance of an application.
#[derive(Clone)]
pub struct RedisCache {
    connection: ConnectionManager,
    prefix: String,
}

impl RedisCache {
    pub(crate) fn new(connection: ConnectionManager, prefix: &str) -> Self {
        Self {
            connection,
            prefix: format!("{prefix}:"),
        }
    }

    fn key(&self, key: &str) -> String {
        format!("{}{key}", self.prefix)
    }

    /// `SET` with the optional expiry and condition. Returns whether it stored.
    async fn put(
        &self,
        key: &str,
        value: Bytes,
        ttl: Option<Duration>,
        only_if_absent: bool,
    ) -> Result<bool, CacheError> {
        let mut command = redis::cmd("SET");
        command.arg(self.key(key)).arg(&value[..]);
        if let Some(ttl) = ttl {
            // Redis rejects an expiry of zero.
            let millis = u64::try_from(ttl.as_millis()).unwrap_or(u64::MAX);
            command.arg("PX").arg(millis.clamp(1, i64::MAX as u64 / 2));
        }
        if only_if_absent {
            command.arg("NX");
        }
        let stored: Option<String> = command
            .query_async(&mut self.connection.clone())
            .await
            .map_err(CacheError::store)?;
        Ok(stored.is_some())
    }

    async fn remove_prefix(&self, prefix: &str) -> Result<u64, CacheError> {
        let mut pattern = String::new();
        for c in self.key(prefix).chars() {
            // The prefix is literal text, not a pattern.
            if matches!(c, '*' | '?' | '[' | ']' | '\\') {
                pattern.push('\\');
            }
            pattern.push(c);
        }
        pattern.push('*');

        let mut connection = self.connection.clone();
        let mut removed = 0;
        let mut cursor = 0_u64;
        loop {
            // `SCAN` does not block the server the way `KEYS` would.
            let (next, keys): (u64, Vec<Vec<u8>>) = redis::cmd("SCAN")
                .arg(cursor)
                .arg("MATCH")
                .arg(&pattern)
                .arg("COUNT")
                .arg(500)
                .query_async(&mut connection)
                .await
                .map_err(CacheError::store)?;
            if !keys.is_empty() {
                let count: u64 = redis::cmd("UNLINK")
                    .arg(keys)
                    .query_async(&mut connection)
                    .await
                    .map_err(CacheError::store)?;
                removed += count;
            }
            if next == 0 {
                return Ok(removed);
            }
            cursor = next;
        }
    }
}

impl CacheStore for RedisCache {
    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<Option<Bytes>, CacheError>> {
        Box::pin(async move {
            let value: Option<Vec<u8>> = redis::cmd("GET")
                .arg(self.key(key))
                .query_async(&mut self.connection.clone())
                .await
                .map_err(CacheError::store)?;
            Ok(value.map(Bytes::from))
        })
    }

    fn set<'a>(
        &'a self,
        key: &'a str,
        value: Bytes,
        ttl: Option<Duration>,
    ) -> BoxFuture<'a, Result<(), CacheError>> {
        Box::pin(async move { self.put(key, value, ttl, false).await.map(drop) })
    }

    fn add<'a>(
        &'a self,
        key: &'a str,
        value: Bytes,
        ttl: Option<Duration>,
    ) -> BoxFuture<'a, Result<bool, CacheError>> {
        Box::pin(self.put(key, value, ttl, true))
    }

    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<bool, CacheError>> {
        Box::pin(async move {
            let removed: u64 = redis::cmd("UNLINK")
                .arg(self.key(key))
                .query_async(&mut self.connection.clone())
                .await
                .map_err(CacheError::store)?;
            Ok(removed > 0)
        })
    }

    fn delete_prefix<'a>(&'a self, prefix: &'a str) -> BoxFuture<'a, Result<u64, CacheError>> {
        Box::pin(self.remove_prefix(prefix))
    }
}

impl fmt::Debug for RedisCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RedisCache")
            .field("prefix", &self.prefix)
            .finish_non_exhaustive()
    }
}
