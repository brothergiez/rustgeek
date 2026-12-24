//! Cloud queues.
//!
//! Enable `sqs`, `pubsub` or `servicebus`. These are message queues, not the
//! background job queue.

#[cfg(feature = "pubsub")]
pub use rustgeek_cloud::PubSub;
#[cfg(feature = "servicebus")]
pub use rustgeek_cloud::ServiceBus;
#[cfg(feature = "sqs")]
pub use rustgeek_cloud::Sqs;
pub use rustgeek_cloud::{CloudError, CloudMessage};
