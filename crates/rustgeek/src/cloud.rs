//! Cloud queues.
//!
//! Enable `sqs`, `pubsub` or `servicebus`. `Sqs` sends and receives one message.
//! With the `jobs` feature, `SqsQueue` is the SQS driver of the background queue.

#[cfg(feature = "pubsub")]
pub use rustgeek_cloud::PubSub;
#[cfg(feature = "servicebus")]
pub use rustgeek_cloud::ServiceBus;
#[cfg(feature = "sqs")]
pub use rustgeek_cloud::Sqs;
#[cfg(all(feature = "sqs", feature = "jobs"))]
pub use rustgeek_cloud::SqsQueue;
pub use rustgeek_cloud::{CloudError, CloudMessage};
