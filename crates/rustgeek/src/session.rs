//! Cookie sessions.
//!
//! [`Sessions`] loads the session before the handler and saves it afterwards.
//! Handlers receive [`Session`]. Enable `database` or `redis` together with
//! `session` for those stores. `memcached` and `dynamodb` imply `session`.

pub use rustgeek_session::{
    CookieSessions, FileSessions, MemorySessions, Session, SessionError, SessionRecord,
    SessionStore, Sessions,
};

#[cfg(feature = "database")]
pub use rustgeek_session::DatabaseSessions;
#[cfg(feature = "dynamodb")]
pub use rustgeek_session::DynamoSessions;
#[cfg(feature = "memcached")]
pub use rustgeek_session::MemcachedSessions;
#[cfg(feature = "redis")]
pub use rustgeek_session::RedisSessions;
