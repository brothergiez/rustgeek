use std::borrow::Cow;
use std::convert::Infallible;

use bytes::Bytes;
use http::{HeaderMap, HeaderValue, StatusCode, header};
use rustgeek_error::ForgeError;

use crate::{Body, ErrorInfo};

/// An HTTP response with a ForgeApi [`Body`].
pub type Response<B = Body> = http::Response<B>;

/// Conversion of a value into an HTTP [`Response`].
///
/// Every handler return type must implement `IntoResponse`. ForgeApi provides
/// implementations for strings (`text/plain`), byte buffers
/// (`application/octet-stream`), [`Html`], [`StatusCode`], tuples that override the
/// status or add headers, `Result` and [`ForgeError`].
///
/// ```
/// use rustgeek_core::{IntoResponse, StatusCode};
///
/// let response = (StatusCode::CREATED, "created").into_response();
/// assert_eq!(response.status(), StatusCode::CREATED);
/// ```
pub trait IntoResponse {
    /// Converts `self` into a response.
    fn into_response(self) -> Response;
}

fn with_content_type(body: impl Into<Body>, content_type: &'static str) -> Response {
    let mut response = Response::new(body.into());
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    response
}

const TEXT_PLAIN: &str = "text/plain; charset=utf-8";
const TEXT_HTML: &str = "text/html; charset=utf-8";
const OCTET_STREAM: &str = "application/octet-stream";
const APPLICATION_JSON: &str = "application/json";

impl IntoResponse for Response {
    fn into_response(self) -> Response {
        self
    }
}

impl IntoResponse for Body {
    fn into_response(self) -> Response {
        Response::new(self)
    }
}

impl IntoResponse for () {
    fn into_response(self) -> Response {
        Response::new(Body::empty())
    }
}

impl IntoResponse for Infallible {
    fn into_response(self) -> Response {
        match self {}
    }
}

impl IntoResponse for StatusCode {
    fn into_response(self) -> Response {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = self;
        response
    }
}

impl IntoResponse for &'static str {
    fn into_response(self) -> Response {
        with_content_type(self, TEXT_PLAIN)
    }
}

impl IntoResponse for String {
    fn into_response(self) -> Response {
        with_content_type(self, TEXT_PLAIN)
    }
}

impl IntoResponse for Cow<'static, str> {
    fn into_response(self) -> Response {
        with_content_type(self, TEXT_PLAIN)
    }
}

impl IntoResponse for Bytes {
    fn into_response(self) -> Response {
        with_content_type(self, OCTET_STREAM)
    }
}

impl IntoResponse for Vec<u8> {
    fn into_response(self) -> Response {
        with_content_type(self, OCTET_STREAM)
    }
}

impl IntoResponse for &'static [u8] {
    fn into_response(self) -> Response {
        with_content_type(self, OCTET_STREAM)
    }
}

impl<T: IntoResponse, E: IntoResponse> IntoResponse for Result<T, E> {
    fn into_response(self) -> Response {
        match self {
            Ok(value) => value.into_response(),
            Err(err) => err.into_response(),
        }
    }
}

impl<R: IntoResponse> IntoResponse for (StatusCode, R) {
    fn into_response(self) -> Response {
        let mut response = self.1.into_response();
        *response.status_mut() = self.0;
        response
    }
}

impl<R: IntoResponse> IntoResponse for (HeaderMap, R) {
    fn into_response(self) -> Response {
        let mut response = self.1.into_response();
        response.headers_mut().extend(self.0);
        response
    }
}

impl<R: IntoResponse> IntoResponse for (StatusCode, HeaderMap, R) {
    fn into_response(self) -> Response {
        let mut response = (self.1, self.2).into_response();
        *response.status_mut() = self.0;
        response
    }
}

impl IntoResponse for ForgeError {
    fn into_response(self) -> Response {
        // Messages may quote the request, so they are logged escaped.
        if self.is_server_error() {
            tracing::error!(error = ?self.to_string(), "request failed with a server error");
        } else {
            tracing::debug!(error = ?self.to_string(), "request failed with a client error");
        }

        let mut response = with_content_type(self.to_json(), APPLICATION_JSON);
        *response.status_mut() = self.status();
        response.extensions_mut().insert(ErrorInfo {
            status: self.status(),
            code: self.code().to_owned(),
            message: self.message().to_owned(),
            details: self.details().cloned(),
        });
        response
    }
}

/// An HTML response with `Content-Type: text/html; charset=utf-8`.
///
/// ```
/// use rustgeek_core::{Html, IntoResponse};
///
/// let response = Html("<h1>Hello</h1>").into_response();
/// assert_eq!(response.headers()["content-type"], "text/html; charset=utf-8");
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct Html<T>(pub T);

impl<T: Into<Body>> IntoResponse for Html<T> {
    fn into_response(self) -> Response {
        with_content_type(self.0, TEXT_HTML)
    }
}

impl<T> From<T> for Html<T> {
    fn from(value: T) -> Self {
        Self(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_are_plain_text() {
        let response = "hi".into_response();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], TEXT_PLAIN);
    }

    #[test]
    fn tuples_override_status_and_headers() {
        let mut headers = HeaderMap::new();
        headers.insert("x-custom", HeaderValue::from_static("1"));
        let response = (StatusCode::ACCEPTED, headers, "ok").into_response();
        assert_eq!(response.status(), StatusCode::ACCEPTED);
        assert_eq!(response.headers()["x-custom"], "1");
    }

    #[test]
    fn errors_render_as_json() {
        let response = ForgeError::not_found("missing").into_response();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(response.headers()[header::CONTENT_TYPE], APPLICATION_JSON);

        let info = response.extensions().get::<ErrorInfo>().unwrap();
        assert_eq!(info.code, "NOT_FOUND");
        assert_eq!(info.message, "missing");
        assert_eq!(info.public_message(), "missing");
        assert_eq!(info.details, None);
    }

    #[test]
    fn error_info_keeps_details_and_hides_server_messages() {
        let details = serde_json::json!({ "name": ["Required"] });
        let response = ForgeError::new(StatusCode::UNPROCESSABLE_ENTITY, "INVALID", "bad")
            .with_details(details.clone())
            .into_response();
        let info = response.extensions().get::<ErrorInfo>().unwrap();
        assert_eq!(info.details, Some(details));

        let response = ForgeError::internal("database password leaked").into_response();
        let info = response.extensions().get::<ErrorInfo>().unwrap();
        assert_eq!(info.message, "database password leaked");
        assert_eq!(info.public_message(), "Internal Server Error");
    }

    #[test]
    fn results_use_either_branch() {
        let ok: Result<&'static str, ForgeError> = Ok("ok");
        assert_eq!(ok.into_response().status(), StatusCode::OK);

        let err: Result<&'static str, ForgeError> = Err(ForgeError::forbidden("no"));
        assert_eq!(err.into_response().status(), StatusCode::FORBIDDEN);
    }
}
