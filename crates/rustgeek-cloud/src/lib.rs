//! Cloud queues for RustGeek.
//!
//! Enable `sqs`, `pubsub` or `servicebus`. Each client can send a message and
//! receive one. With the `jobs` feature, [`SqsQueue`] is the SQS driver of the
//! background job queue.

use std::fmt;

use rustgeek_core::BoxError;
use rustgeek_error::GeekError;

#[cfg(feature = "pubsub")]
mod pubsub;
#[cfg(feature = "servicebus")]
mod servicebus;
#[cfg(feature = "sqs")]
mod sqs;
#[cfg(feature = "jobs")]
mod sqs_queue;

#[cfg(feature = "pubsub")]
pub use pubsub::PubSub;
#[cfg(feature = "servicebus")]
pub use servicebus::ServiceBus;
#[cfg(feature = "sqs")]
pub use sqs::Sqs;
#[cfg(feature = "jobs")]
pub use sqs_queue::SqsQueue;

/// A message received from a cloud queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudMessage {
    /// Message body.
    pub body: String,
    /// Receipt, lock token or ack id used to delete or acknowledge the message.
    pub receipt: String,
}

/// A cloud queue operation failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum CloudError {
    /// The service could not be reached or rejected the request.
    Backend(BoxError),
    /// A setting is missing or not usable.
    Invalid(String),
}

#[cfg(any(feature = "sqs", feature = "pubsub", feature = "servicebus"))]
impl CloudError {
    pub(crate) fn backend(error: impl Into<BoxError>) -> Self {
        Self::Backend(error.into())
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }
}

impl fmt::Display for CloudError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Backend(error) => write!(f, "cloud queue request failed: {error}"),
            Self::Invalid(message) => write!(f, "invalid cloud queue request: {message}"),
        }
    }
}

impl std::error::Error for CloudError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Backend(error) => Some(&**error),
            Self::Invalid(_) => None,
        }
    }
}

impl From<CloudError> for GeekError {
    fn from(error: CloudError) -> Self {
        match error {
            CloudError::Invalid(_) => GeekError::bad_request("Invalid queue request"),
            CloudError::Backend(error) => {
                GeekError::internal("cloud queue request failed").with_source(error)
            }
        }
    }
}

#[cfg(any(feature = "sqs", feature = "pubsub", feature = "servicebus"))]
pub(crate) fn required(name: &str, value: &str) -> Result<(), CloudError> {
    if value.trim().is_empty() {
        Err(CloudError::invalid(format!("{name} must not be empty")))
    } else {
        Ok(())
    }
}

#[cfg(any(feature = "sqs", feature = "pubsub", feature = "servicebus"))]
pub(crate) fn client() -> Result<reqwest::Client, CloudError> {
    reqwest::Client::builder()
        .build()
        .map_err(CloudError::backend)
}
