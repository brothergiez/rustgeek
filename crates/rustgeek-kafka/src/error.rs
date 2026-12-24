use std::fmt;

use rustgeek_core::BoxError;
use rustgeek_error::GeekError;

/// A Kafka operation failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum KafkaError {
    /// The brokers could not be reached, or rejected the request.
    Broker(BoxError),
    /// A value could not be converted to or from JSON.
    Serialization(serde_json::Error),
    /// The topic, partition or broker list is not usable.
    Invalid(String),
}

impl KafkaError {
    /// A broker failure.
    pub fn broker(error: impl Into<BoxError>) -> Self {
        KafkaError::Broker(error.into())
    }

    /// A request that cannot be sent as written.
    pub fn invalid(message: impl Into<String>) -> Self {
        KafkaError::Invalid(message.into())
    }
}

impl fmt::Display for KafkaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KafkaError::Broker(error) => write!(f, "kafka request failed: {error}"),
            KafkaError::Serialization(error) => write!(f, "kafka value is invalid: {error}"),
            KafkaError::Invalid(message) => write!(f, "invalid kafka request: {message}"),
        }
    }
}

impl std::error::Error for KafkaError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            KafkaError::Broker(error) => Some(&**error),
            KafkaError::Serialization(error) => Some(error),
            KafkaError::Invalid(_) => None,
        }
    }
}

impl From<serde_json::Error> for KafkaError {
    fn from(error: serde_json::Error) -> Self {
        KafkaError::Serialization(error)
    }
}

/// Kafka failures are server errors; their details are not sent to clients.
impl From<KafkaError> for GeekError {
    fn from(error: KafkaError) -> Self {
        GeekError::internal("kafka operation failed").with_source(error)
    }
}
