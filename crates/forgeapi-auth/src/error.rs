use std::fmt;

use forgeapi_core::{IntoResponse, Response};
use forgeapi_error::{BoxError, ForgeError, StatusCode};

/// An authentication or authorization failure.
///
/// Converting it into [`ForgeError`] gives these responses:
///
/// | Variant | Response |
/// |---|---|
/// | `MissingCredentials` | `401 UNAUTHORIZED` |
/// | `InvalidToken` | `401 INVALID_TOKEN` |
/// | `ExpiredToken` | `401 TOKEN_EXPIRED` |
/// | `RevokedToken` | `401 TOKEN_REVOKED` |
/// | `InvalidApiKey` | `401 INVALID_API_KEY` |
/// | `Forbidden` | `403 FORBIDDEN` |
/// | `PasswordTooLong` | `422 VALIDATION_ERROR` |
/// | `Configuration`, `Internal` | `500`, details hidden |
#[derive(Debug)]
#[non_exhaustive]
pub enum AuthError {
    /// The request carries no credentials.
    MissingCredentials,
    /// The token is malformed, has a bad signature or fails validation.
    InvalidToken,
    /// The token was valid but has expired.
    ExpiredToken,
    /// The token or its session was revoked.
    RevokedToken,
    /// The API key is unknown.
    InvalidApiKey,
    /// The identity is known but may not perform this action.
    Forbidden,
    /// The password exceeds the accepted length.
    PasswordTooLong,
    /// Authentication is set up incorrectly, for example with a short secret.
    Configuration(String),
    /// An unexpected failure, such as a token store being unreachable.
    Internal(BoxError),
}

impl AuthError {
    /// Wraps an unexpected failure.
    pub fn internal(error: impl Into<BoxError>) -> Self {
        Self::Internal(error.into())
    }
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingCredentials => f.write_str("Authentication required"),
            Self::InvalidToken => f.write_str("Invalid token"),
            Self::ExpiredToken => f.write_str("Token has expired"),
            Self::RevokedToken => f.write_str("Token has been revoked"),
            Self::InvalidApiKey => f.write_str("Invalid API key"),
            Self::Forbidden => f.write_str("You do not have permission to perform this action"),
            Self::PasswordTooLong => f.write_str("Password is too long"),
            Self::Configuration(message) => write!(f, "authentication configuration: {message}"),
            Self::Internal(error) => write!(f, "authentication failed: {error}"),
        }
    }
}

impl std::error::Error for AuthError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Internal(error) => Some(&**error),
            _ => None,
        }
    }
}

impl From<AuthError> for ForgeError {
    fn from(error: AuthError) -> Self {
        let (status, code) = match &error {
            AuthError::MissingCredentials => (StatusCode::UNAUTHORIZED, "UNAUTHORIZED"),
            AuthError::InvalidToken => (StatusCode::UNAUTHORIZED, "INVALID_TOKEN"),
            AuthError::ExpiredToken => (StatusCode::UNAUTHORIZED, "TOKEN_EXPIRED"),
            AuthError::RevokedToken => (StatusCode::UNAUTHORIZED, "TOKEN_REVOKED"),
            AuthError::InvalidApiKey => (StatusCode::UNAUTHORIZED, "INVALID_API_KEY"),
            AuthError::Forbidden => (StatusCode::FORBIDDEN, "FORBIDDEN"),
            AuthError::PasswordTooLong => (StatusCode::UNPROCESSABLE_ENTITY, "VALIDATION_ERROR"),
            AuthError::Configuration(_) | AuthError::Internal(_) => {
                return ForgeError::internal("Authentication failed").with_source(error);
            }
        };
        ForgeError::new(status, code, error.to_string())
    }
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        ForgeError::from(self).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_internal_details() {
        let error = ForgeError::from(AuthError::internal("token store password=hunter2"));
        assert_eq!(error.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(
            !String::from_utf8(error.to_json())
                .unwrap()
                .contains("hunter2")
        );

        let error = ForgeError::from(AuthError::ExpiredToken);
        assert_eq!(error.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(error.code(), "TOKEN_EXPIRED");
    }
}
