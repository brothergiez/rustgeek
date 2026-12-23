//! Unified error handling for ForgeApi.
//!
//! Every failure that can reach a client is represented by [`ForgeError`]. An error
//! carries:
//!
//! - an HTTP [`StatusCode`],
//! - a stable, machine-readable `code` such as `NOT_FOUND` or `VALIDATION_ERROR`,
//! - a human-readable `message`,
//! - optional structured `details` (for example per-field validation messages),
//! - an optional internal `source` that is **never** serialized.
//!
//! Errors are rendered through [`ForgeError::to_body`] as:
//!
//! ```json
//! {
//!   "status": 422,
//!   "code": "VALIDATION_ERROR",
//!   "message": "Request validation failed",
//!   "errors": { "email": ["Invalid email format"] }
//! }
//! ```
//!
//! Server errors (`5xx`) always expose a generic message so that internal details,
//! stack traces and secrets cannot leak into responses.

use std::borrow::Cow;
use std::error::Error as StdError;
use std::fmt;

pub use http::StatusCode;
use serde::Serialize;

/// Convenient result alias used throughout ForgeApi.
pub type ForgeResult<T, E = ForgeError> = Result<T, E>;

/// Boxed, thread-safe error used as the internal cause of a [`ForgeError`].
pub type BoxError = Box<dyn StdError + Send + Sync + 'static>;

/// The unified ForgeApi error.
///
/// Construct errors with the status-specific helpers such as [`ForgeError::not_found`]
/// or with [`ForgeError::new`] for custom statuses and codes.
///
/// ```
/// use rustgeek_error::{ForgeError, StatusCode};
///
/// let err = ForgeError::not_found("User 42 does not exist");
/// assert_eq!(err.status(), StatusCode::NOT_FOUND);
/// assert_eq!(err.code(), "NOT_FOUND");
/// ```
pub struct ForgeError {
    status: StatusCode,
    code: Cow<'static, str>,
    message: Cow<'static, str>,
    // Boxed so the size of `ForgeError` does not depend on serde_json features.
    details: Option<Box<serde_json::Value>>,
    source: Option<BoxError>,
}

impl ForgeError {
    /// Creates an error with an explicit status, code and message.
    pub fn new(
        status: StatusCode,
        code: impl Into<Cow<'static, str>>,
        message: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self {
            status,
            code: code.into(),
            message: message.into(),
            details: None,
            source: None,
        }
    }

    /// Creates an error for `status` using its default code and reason phrase.
    pub fn from_status(status: StatusCode) -> Self {
        Self::new(
            status,
            default_code(status),
            status.canonical_reason().unwrap_or("Unknown error"),
        )
    }

    /// `400 Bad Request`.
    pub fn bad_request(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "BAD_REQUEST", message)
    }

    /// `401 Unauthorized`.
    pub fn unauthorized(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "UNAUTHORIZED", message)
    }

    /// `403 Forbidden`.
    pub fn forbidden(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(StatusCode::FORBIDDEN, "FORBIDDEN", message)
    }

    /// `404 Not Found`.
    pub fn not_found(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "NOT_FOUND", message)
    }

    /// `405 Method Not Allowed`.
    pub fn method_not_allowed(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "METHOD_NOT_ALLOWED",
            message,
        )
    }

    /// `409 Conflict`.
    pub fn conflict(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(StatusCode::CONFLICT, "CONFLICT", message)
    }

    /// `413 Payload Too Large`.
    pub fn payload_too_large(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(StatusCode::PAYLOAD_TOO_LARGE, "PAYLOAD_TOO_LARGE", message)
    }

    /// `415 Unsupported Media Type`.
    pub fn unsupported_media_type(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "UNSUPPORTED_MEDIA_TYPE",
            message,
        )
    }

    /// `422 Unprocessable Entity` with the standard `VALIDATION_ERROR` code.
    pub fn validation(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "VALIDATION_ERROR",
            message,
        )
    }

    /// `429 Too Many Requests`.
    pub fn too_many_requests(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, "TOO_MANY_REQUESTS", message)
    }

    /// `500 Internal Server Error`.
    ///
    /// The message is recorded for logging but clients only ever see a generic
    /// message.
    pub fn internal(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "INTERNAL_SERVER_ERROR",
            message,
        )
    }

    /// `503 Service Unavailable`.
    pub fn service_unavailable(message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "SERVICE_UNAVAILABLE",
            message,
        )
    }

    /// Wraps any error as a `500 Internal Server Error`, keeping it as the source.
    pub fn from_error(error: impl Into<BoxError>) -> Self {
        Self::internal("Internal server error").with_source(error)
    }

    /// Attaches structured details, rendered under the `errors` key.
    #[must_use]
    pub fn with_details(mut self, details: impl Serialize) -> Self {
        self.details = serde_json::to_value(details).ok().map(Box::new);
        self
    }

    /// Attaches the internal cause of this error. The source is never serialized.
    #[must_use]
    pub fn with_source(mut self, source: impl Into<BoxError>) -> Self {
        self.source = Some(source.into());
        self
    }

    /// Replaces the machine-readable code.
    #[must_use]
    pub fn with_code(mut self, code: impl Into<Cow<'static, str>>) -> Self {
        self.code = code.into();
        self
    }

    /// The HTTP status of this error.
    pub fn status(&self) -> StatusCode {
        self.status
    }

    /// The machine-readable error code.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The message as provided by the application. This may contain internal
    /// information for server errors; use [`ForgeError::public_message`] for
    /// client-facing output.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// The message that is safe to expose to clients.
    pub fn public_message(&self) -> &str {
        if self.is_server_error() {
            self.status
                .canonical_reason()
                .unwrap_or("Internal Server Error")
        } else {
            &self.message
        }
    }

    /// Structured details attached to this error.
    pub fn details(&self) -> Option<&serde_json::Value> {
        self.details.as_deref()
    }

    /// Returns `true` for `5xx` errors.
    pub fn is_server_error(&self) -> bool {
        self.status.is_server_error()
    }

    /// Returns `true` for `4xx` errors.
    pub fn is_client_error(&self) -> bool {
        self.status.is_client_error()
    }

    /// Builds the client-facing error document.
    pub fn to_body(&self) -> ErrorBody<'_> {
        ErrorBody {
            status: self.status.as_u16(),
            code: &self.code,
            message: self.public_message(),
            errors: if self.is_server_error() {
                None
            } else {
                self.details.as_deref()
            },
        }
    }

    /// Serializes the client-facing error document to JSON bytes.
    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(&self.to_body()).unwrap_or_else(|_| {
            br#"{"status":500,"code":"INTERNAL_SERVER_ERROR","message":"Internal Server Error"}"#
                .to_vec()
        })
    }
}

/// The serialized, client-facing representation of a [`ForgeError`].
#[derive(Debug, Serialize)]
#[non_exhaustive]
pub struct ErrorBody<'a> {
    /// Numeric HTTP status.
    pub status: u16,
    /// Machine-readable error code.
    pub code: &'a str,
    /// Human-readable message, sanitized for server errors.
    pub message: &'a str,
    /// Optional structured details.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors: Option<&'a serde_json::Value>,
}

fn default_code(status: StatusCode) -> Cow<'static, str> {
    let code = match status {
        StatusCode::BAD_REQUEST => "BAD_REQUEST",
        StatusCode::UNAUTHORIZED => "UNAUTHORIZED",
        StatusCode::FORBIDDEN => "FORBIDDEN",
        StatusCode::NOT_FOUND => "NOT_FOUND",
        StatusCode::METHOD_NOT_ALLOWED => "METHOD_NOT_ALLOWED",
        StatusCode::CONFLICT => "CONFLICT",
        StatusCode::PAYLOAD_TOO_LARGE => "PAYLOAD_TOO_LARGE",
        StatusCode::UNSUPPORTED_MEDIA_TYPE => "UNSUPPORTED_MEDIA_TYPE",
        StatusCode::UNPROCESSABLE_ENTITY => "VALIDATION_ERROR",
        StatusCode::TOO_MANY_REQUESTS => "TOO_MANY_REQUESTS",
        StatusCode::INTERNAL_SERVER_ERROR => "INTERNAL_SERVER_ERROR",
        StatusCode::SERVICE_UNAVAILABLE => "SERVICE_UNAVAILABLE",
        other => {
            let reason = other.canonical_reason().unwrap_or("HTTP_ERROR");
            let code = reason
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() {
                        c.to_ascii_uppercase()
                    } else {
                        '_'
                    }
                })
                .collect();
            return Cow::Owned(code);
        }
    };
    Cow::Borrowed(code)
}

impl fmt::Debug for ForgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ForgeError")
            .field("status", &self.status)
            .field("code", &self.code)
            .field("message", &self.message)
            .field("details", &self.details)
            .field("source", &self.source)
            .finish()
    }
}

impl fmt::Display for ForgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {}: {}",
            self.status.as_u16(),
            self.code,
            self.message
        )?;
        if let Some(source) = &self.source {
            write!(f, " (caused by: {source})")?;
        }
        Ok(())
    }
}

impl StdError for ForgeError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.source
            .as_deref()
            .map(|e| e as &(dyn StdError + 'static))
    }
}

impl From<StatusCode> for ForgeError {
    fn from(status: StatusCode) -> Self {
        Self::from_status(status)
    }
}

impl From<std::io::Error> for ForgeError {
    fn from(error: std::io::Error) -> Self {
        Self::internal("I/O error").with_source(error)
    }
}

impl From<serde_json::Error> for ForgeError {
    fn from(error: serde_json::Error) -> Self {
        Self::internal("JSON serialization error").with_source(error)
    }
}

impl From<http::Error> for ForgeError {
    fn from(error: http::Error) -> Self {
        Self::internal("HTTP protocol error").with_source(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn body_json(err: &ForgeError) -> serde_json::Value {
        serde_json::from_slice(&err.to_json()).unwrap()
    }

    #[test]
    fn client_errors_expose_message_and_details() {
        let err = ForgeError::validation("Request validation failed")
            .with_details(json!({ "email": ["Invalid email format"] }));

        assert_eq!(err.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            body_json(&err),
            json!({
                "status": 422,
                "code": "VALIDATION_ERROR",
                "message": "Request validation failed",
                "errors": { "email": ["Invalid email format"] }
            })
        );
    }

    #[test]
    fn server_errors_are_sanitized() {
        let err = ForgeError::internal("db password=hunter2 rejected")
            .with_details(json!({ "query": "SELECT secret" }))
            .with_source(std::io::Error::other("socket closed"));

        let body = body_json(&err);
        assert_eq!(body["message"], "Internal Server Error");
        assert!(body.get("errors").is_none());
        assert!(
            !String::from_utf8(err.to_json())
                .unwrap()
                .contains("hunter2")
        );
        assert!(
            err.to_string().contains("hunter2"),
            "Display keeps detail for logs"
        );
    }

    #[test]
    fn from_status_uses_default_code() {
        let err = ForgeError::from(StatusCode::IM_A_TEAPOT);
        assert_eq!(err.code(), "I_M_A_TEAPOT");
        assert_eq!(ForgeError::from(StatusCode::NOT_FOUND).code(), "NOT_FOUND");
    }

    #[test]
    fn io_errors_become_internal_errors_with_source() {
        let err: ForgeError = std::io::Error::other("boom").into();
        assert_eq!(err.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(StdError::source(&err).is_some());
    }
}
