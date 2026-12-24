//! Background jobs for RustGeek.
//!
//! - [`Job`]: a unit of work with its own retry and timeout rules.
//! - [`Queue`]: dispatches jobs, now or later, and manages failed ones.
//! - [`Worker`]: runs them with bounded concurrency.
//! - [`Scheduler`]: runs tasks at intervals or by [`Cron`] expression.
//! - [`QueueStore`]: where jobs wait. [`MemoryQueue`] is built in; a database
//!   store is behind the `database` feature and Redis is in `rustgeek-redis`.
//!
//! Delivery is **at least once**: a job runs again when a worker stops before
//! reporting the result, so make jobs safe to repeat.
//!
//! ```
//! use rustgeek_jobs::{BoxError, Job, JobContext, Queue, Worker};
//! use serde::{Deserialize, Serialize};
//!
//! #[derive(Serialize, Deserialize)]
//! struct SendWelcome {
//!     email: String,
//! }
//!
//! impl Job for SendWelcome {
//!     const NAME: &'static str = "send_welcome";
//!
//!     async fn handle(self, _ctx: JobContext) -> Result<(), BoxError> {
//!         println!("welcome, {}", self.email);
//!         Ok(())
//!     }
//! }
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> Result<(), BoxError> {
//! let queue = Queue::memory();
//! queue.dispatch(&SendWelcome { email: "ana@example.com".into() }).await?;
//!
//! let worker = Worker::new(queue.clone()).register::<SendWelcome>();
//! assert_eq!(worker.run_until_empty().await?, 1);
//! # Ok(())
//! # }
//! ```

mod cron;
#[cfg(feature = "database")]
mod database;
mod job;
mod memory;
mod queue;
mod schedule;
mod store;
mod worker;

#[cfg(feature = "conformance")]
#[doc(hidden)]
pub mod conformance;

pub use rustgeek_core::{BoxError, BoxFuture};

pub use cron::{Cron, CronError};
#[cfg(feature = "database")]
pub use database::{DatabaseQueue, FailedJobs};
pub use job::{Job, JobContext, Permanent};
pub use memory::MemoryQueue;
pub use queue::{Queue, QueueError};
pub use schedule::Scheduler;
pub use store::{FailedJob, NewJob, QueueSize, QueueStore, ReservedJob, lease_deadline};
pub use worker::Worker;
