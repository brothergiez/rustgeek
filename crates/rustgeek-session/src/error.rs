//! Session errors.

use std::fmt;

use rustgeek_core::BoxError;
use rustgeek_error::GeekError;

/// A session operation failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum SessionError {
    /// The store could not be reached or rejected the operation.
    Store(BoxError),
    /// A setting, cookie or session value is not usable.
    Invalid(String),
}

impl SessionError {
    /// A store failure.
    pub fn store(error: impl Into<BoxError>) -> Self {
        Self::Store(error.into())
    }

    /// An invalid session request.
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(error) => write!(f, "session store failed: {error}"),
            Self::Invalid(message) => write!(f, "invalid session: {message}"),
        }
    }
}

impl std::error::Error for SessionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Store(error) => Some(&**error),
            Self::Invalid(_) => None,
        }
    }
}

impl From<SessionError> for GeekError {
    fn from(error: SessionError) -> Self {
        match error {
            SessionError::Invalid(_) => GeekError::bad_request("Invalid session"),
            SessionError::Store(error) => {
                GeekError::internal("session store failed").with_source(error)
            }
        }
    }
}
