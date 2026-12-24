use std::fmt;

use rustgeek_core::BoxError;
use rustgeek_error::GeekError;

/// A RabbitMQ operation failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum RabbitError {
    /// The broker could not be reached, or rejected the request.
    Broker(BoxError),
    /// A value could not be converted to or from JSON.
    Serialization(serde_json::Error),
    /// The URL or queue name is not usable.
    Invalid(String),
}

impl RabbitError {
    /// A broker failure.
    pub fn broker(error: impl Into<BoxError>) -> Self {
        RabbitError::Broker(error.into())
    }

    /// A request that cannot be sent as written.
    pub fn invalid(message: impl Into<String>) -> Self {
        RabbitError::Invalid(message.into())
    }
}

impl fmt::Display for RabbitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RabbitError::Broker(error) => write!(f, "rabbitmq request failed: {error}"),
            RabbitError::Serialization(error) => write!(f, "rabbitmq value is invalid: {error}"),
            RabbitError::Invalid(message) => write!(f, "invalid rabbitmq request: {message}"),
        }
    }
}

impl std::error::Error for RabbitError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            RabbitError::Broker(error) => Some(&**error),
            RabbitError::Serialization(error) => Some(error),
            RabbitError::Invalid(_) => None,
        }
    }
}

impl From<serde_json::Error> for RabbitError {
    fn from(error: serde_json::Error) -> Self {
        RabbitError::Serialization(error)
    }
}

/// RabbitMQ failures are server errors; their details are not sent to clients.
impl From<RabbitError> for GeekError {
    fn from(error: RabbitError) -> Self {
        GeekError::internal("rabbitmq operation failed").with_source(error)
    }
}
