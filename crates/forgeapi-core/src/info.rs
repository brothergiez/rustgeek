use std::sync::Arc;

use http::StatusCode;

/// Describes the [`ForgeError`](forgeapi_error::ForgeError) a response was rendered
/// from.
///
/// Every error response carries this value in its extensions, so middleware can
/// intercept and inspect errors after the handler ran. The message is the
/// application message, which may contain internal details for server errors; it
/// is meant for logs, never for clients. Use [`ErrorInfo::public_message`] for the
/// client-facing message.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ErrorInfo {
    /// HTTP status of the error.
    pub status: StatusCode,
    /// Machine-readable error code.
    pub code: String,
    /// Application message, not sanitized.
    pub message: String,
    /// Structured details, such as per-field validation messages.
    pub details: Option<serde_json::Value>,
}

impl ErrorInfo {
    /// The message exposed to clients: the canonical reason phrase for server
    /// errors, the application message otherwise.
    pub fn public_message(&self) -> &str {
        if self.status.is_server_error() {
            self.status
                .canonical_reason()
                .unwrap_or("Internal Server Error")
        } else {
            &self.message
        }
    }
}

/// The pattern of the route that handled a request, for example `/users/:id`.
///
/// The kernel stores this value in the extensions of every routed response, which
/// lets middleware report low-cardinality route labels instead of raw paths.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MatchedRoute(pub Arc<str>);

impl MatchedRoute {
    /// The route pattern.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
