use std::sync::Arc;

use forgeapi_core::{
    ErrorInfo, HeaderMap, IntoResponse, MatchedRoute, Method, Response, StatusCode, Uri, header,
};
use forgeapi_middleware::REQUEST_ID_HEADER;

pub(crate) type ErrorHandlerFn = Arc<dyn Fn(ErrorResponse) -> Response + Send + Sync>;

/// An error response passing through the application's error handler.
///
/// It describes the error and the request it answered. Return it unchanged to keep
/// the default rendering, call [`ErrorResponse::render`] to replace the body while
/// keeping the status and headers, or build an entirely new response.
///
/// ```
/// use forgeapi::prelude::*;
///
/// let mut app = ForgeApp::new();
/// app.error_handler(|error: ErrorResponse| {
///     let body = json!({
///         "status": error.status().as_u16(),
///         "code": error.code(),
///         "message": error.message(),
///         "errors": error.details(),
///         "path": error.path(),
///         "request_id": error.request_id(),
///     });
///     error.render(Json(body))
/// });
/// ```
pub struct ErrorResponse {
    method: Method,
    uri: Uri,
    info: ErrorInfo,
    response: Response,
}

impl ErrorResponse {
    pub(crate) fn new(method: Method, uri: Uri, info: ErrorInfo, response: Response) -> Self {
        Self {
            method,
            uri,
            info,
            response,
        }
    }

    /// Method of the request.
    pub fn method(&self) -> &Method {
        &self.method
    }

    /// URI of the request.
    pub fn uri(&self) -> &Uri {
        &self.uri
    }

    /// Path of the request.
    pub fn path(&self) -> &str {
        self.uri.path()
    }

    /// Pattern of the route that handled the request, if any route matched.
    pub fn route(&self) -> Option<&str> {
        self.response
            .extensions()
            .get::<MatchedRoute>()
            .map(MatchedRoute::as_str)
    }

    /// The request ID, when [`RequestIdMiddleware`](forgeapi_middleware::RequestIdMiddleware)
    /// is installed.
    pub fn request_id(&self) -> Option<&str> {
        self.response
            .headers()
            .get(REQUEST_ID_HEADER)
            .and_then(|value| value.to_str().ok())
    }

    /// HTTP status of the error.
    pub fn status(&self) -> StatusCode {
        self.info.status
    }

    /// Machine-readable error code.
    pub fn code(&self) -> &str {
        &self.info.code
    }

    /// The client-facing message, sanitized for server errors.
    pub fn message(&self) -> &str {
        self.info.public_message()
    }

    /// Structured details, such as per-field validation messages.
    pub fn details(&self) -> Option<&serde_json::Value> {
        self.info.details.as_ref()
    }

    /// The full error description, including the unsanitized message, for logs.
    pub fn info(&self) -> &ErrorInfo {
        &self.info
    }

    /// Headers of the default response.
    pub fn headers(&self) -> &HeaderMap {
        self.response.headers()
    }

    /// Replaces the response body, keeping the error status, the headers and the
    /// extensions. Headers set by `body`, such as its content type, take precedence.
    pub fn render(self, body: impl IntoResponse) -> Response {
        let (mut parts, _) = self.response.into_parts();
        let (rendered, body) = body.into_response().into_parts();
        parts.headers.remove(header::CONTENT_TYPE);
        parts.headers.remove(header::CONTENT_LENGTH);
        parts.headers.extend(rendered.headers);
        Response::from_parts(parts, body)
    }
}

impl IntoResponse for ErrorResponse {
    fn into_response(self) -> Response {
        self.response
    }
}

impl std::fmt::Debug for ErrorResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ErrorResponse")
            .field("method", &self.method)
            .field("uri", &self.uri)
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}
