//! Cookie sessions for RustGeek.
//!
//! [`Sessions`] middleware loads a session before the handler and saves it
//! afterwards. Handlers receive [`Session`].
//!
//! Server-side stores keep the payload off the client: [`FileSessions`], and
//! with the matching feature [`DatabaseSessions`], Redis, Memcached and
//! DynamoDB. [`Sessions::cookie`] keeps the payload in the signed cookie.

mod cookie;
mod error;
mod middleware;
mod session;
mod store;

#[cfg(feature = "database")]
mod database;
#[cfg(feature = "dynamodb")]
mod dynamodb;
#[cfg(feature = "memcached")]
mod memcached;
#[cfg(feature = "redis")]
mod redis;

pub use cookie::CookieSessions;
#[cfg(feature = "database")]
pub use database::DatabaseSessions;
#[cfg(feature = "dynamodb")]
pub use dynamodb::DynamoSessions;
pub use error::SessionError;
#[cfg(feature = "memcached")]
pub use memcached::MemcachedSessions;
pub use middleware::Sessions;
#[cfg(feature = "redis")]
pub use redis::RedisSessions;
pub use session::Session;
pub use store::{FileSessions, MemorySessions, SessionRecord, SessionStore};

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn file_store_round_trips_a_session() {
        let dir = std::env::temp_dir().join(format!("geek-session-{}", std::process::id()));
        let store = FileSessions::new(&dir).unwrap();
        let mut record = SessionRecord::fresh(Duration::from_secs(60));
        record.data.insert("n".into(), serde_json::json!(1));
        store.save("abc123", &record).await.unwrap();
        assert_eq!(store.load("abc123").await.unwrap(), Some(record));
        store.destroy("abc123").await.unwrap();
        assert!(store.load("abc123").await.unwrap().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn file_store_rejects_a_path_id() {
        let dir = std::env::temp_dir().join(format!("geek-session-bad-{}", std::process::id()));
        let store = FileSessions::new(&dir).unwrap();
        assert!(store.load("../etc").await.is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
