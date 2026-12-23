//! Caching for ForgeApi.
//!
//! - [`CacheStore`]: the contract of a cache backend.
//! - [`MemoryCache`]: a bounded store inside the process.
//! - [`Cache`]: a typed handle with namespaces and expiry.
//! - [`CacheResponses`]: middleware caching anonymous `GET` responses.
//!
//! ```
//! use std::time::Duration;
//! use rustgeek_cache::Cache;
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
//! let users = Cache::memory().namespaced("users");
//! users.set_for("42", &"Ana", Duration::from_secs(60)).await?;
//! assert_eq!(users.get::<String>("42").await?, Some("Ana".to_owned()));
//!
//! let total: u64 = users
//!     .remember("total", Duration::from_secs(60), || async { count_users().await })
//!     .await?;
//! # assert_eq!(total, 1);
//! # Ok(())
//! # }
//! # async fn count_users() -> Result<u64, Box<dyn std::error::Error + Send + Sync>> { Ok(1) }
//! ```

mod cache;
mod memory;
mod response;
mod store;

pub use cache::Cache;
pub use memory::MemoryCache;
pub use response::CacheResponses;
pub use store::{CacheError, CacheStore};
