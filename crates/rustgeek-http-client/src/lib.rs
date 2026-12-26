//! Outbound HTTP client for RustGeek.
//!
//! [`HttpClient`] sends requests to another server. It is separate from
//! `rustgeek-http`, which accepts incoming connections.
//!
//! ```no_run
//! use rustgeek_http_client::HttpClient;
//!
//! # async fn charge() -> Result<(), rustgeek_http_client::HttpClientError> {
//! let http = HttpClient::new()?;
//! let response = http
//!     .post("https://api.example.com/v1/charges")
//!     .bearer_auth("secret")
//!     .json(&serde_json::json!({ "amount": 15000 }))?
//!     .send()
//!     .await?;
//! let body: serde_json::Value = response.json()?;
//! # let _ = body;
//! # Ok(())
//! # }
//! ```

use std::fmt;
use std::time::Duration;

use rustgeek_core::{BoxError, Bytes, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use rustgeek_error::GeekError;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Default time allowed for one request, including the response body.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
/// Default time allowed to establish the connection.
const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Why an outbound request failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum HttpClientError {
    /// The URL, header or body is not usable.
    Invalid(String),
    /// The server could not be reached, or the response could not be read.
    Transport(BoxError),
    /// The server returned a status outside `2xx`.
    Status {
        /// Response status.
        status: StatusCode,
        /// Response body, truncated for logging.
        body: String,
    },
    /// The response body is not the JSON value the caller asked for.
    Decode(BoxError),
}

impl HttpClientError {
    fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }

    fn transport(error: impl Into<BoxError>) -> Self {
        Self::Transport(error.into())
    }

    fn decode(error: impl Into<BoxError>) -> Self {
        Self::Decode(error.into())
    }
}

impl fmt::Display for HttpClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) => write!(f, "invalid HTTP request: {message}"),
            Self::Transport(error) => write!(f, "HTTP request failed: {error}"),
            Self::Status { status, .. } => write!(f, "HTTP request returned {status}"),
            Self::Decode(error) => write!(f, "cannot decode HTTP response: {error}"),
        }
    }
}

impl std::error::Error for HttpClientError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Transport(error) | Self::Decode(error) => Some(&**error),
            Self::Invalid(_) | Self::Status { .. } => None,
        }
    }
}

impl From<HttpClientError> for GeekError {
    fn from(error: HttpClientError) -> Self {
        match error {
            HttpClientError::Invalid(_) => GeekError::bad_request("Invalid HTTP request"),
            HttpClientError::Transport(_)
            | HttpClientError::Decode(_)
            | HttpClientError::Status { .. } => {
                GeekError::internal("HTTP request failed").with_source(error)
            }
        }
    }
}

/// Builds an [`HttpClient`].
#[derive(Debug, Clone)]
pub struct HttpClientBuilder {
    timeout: Duration,
    connect_timeout: Duration,
    user_agent: String,
}

impl Default for HttpClientBuilder {
    fn default() -> Self {
        Self {
            timeout: DEFAULT_TIMEOUT,
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            user_agent: format!("rustgeek-http-client/{}", env!("CARGO_PKG_VERSION")),
        }
    }
}

impl HttpClientBuilder {
    /// Sets the timeout for one request, including reading the body.
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Sets the timeout for establishing the connection.
    #[must_use]
    pub fn connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout;
        self
    }

    /// Sets the `User-Agent` header.
    #[must_use]
    pub fn user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = user_agent.into();
        self
    }

    /// Builds the client.
    ///
    /// # Errors
    ///
    /// Returns [`HttpClientError::Invalid`] when the user agent is empty or the
    /// client cannot be built.
    pub fn build(self) -> Result<HttpClient, HttpClientError> {
        if self.user_agent.trim().is_empty() {
            return Err(HttpClientError::invalid("user agent must not be empty"));
        }
        let inner = reqwest::Client::builder()
            .timeout(self.timeout)
            .connect_timeout(self.connect_timeout)
            .user_agent(self.user_agent)
            .build()
            .map_err(HttpClientError::transport)?;
        Ok(HttpClient { inner })
    }
}

/// A reusable outbound HTTP client.
///
/// Cloning the client shares the connection pool.
#[derive(Clone)]
pub struct HttpClient {
    inner: reqwest::Client,
}

impl fmt::Debug for HttpClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpClient").finish_non_exhaustive()
    }
}

impl HttpClient {
    /// A client with a 30 second request timeout.
    ///
    /// # Errors
    ///
    /// Returns [`HttpClientError::Transport`] when the client cannot be built.
    pub fn new() -> Result<Self, HttpClientError> {
        Self::builder().build()
    }

    /// Starts a client builder.
    #[must_use]
    pub fn builder() -> HttpClientBuilder {
        HttpClientBuilder::default()
    }

    /// Starts a `GET` request.
    #[must_use]
    pub fn get(&self, url: impl AsRef<str>) -> RequestBuilder {
        self.request(Method::GET, url)
    }

    /// Starts a `POST` request.
    #[must_use]
    pub fn post(&self, url: impl AsRef<str>) -> RequestBuilder {
        self.request(Method::POST, url)
    }

    /// Starts a `PUT` request.
    #[must_use]
    pub fn put(&self, url: impl AsRef<str>) -> RequestBuilder {
        self.request(Method::PUT, url)
    }

    /// Starts a `PATCH` request.
    #[must_use]
    pub fn patch(&self, url: impl AsRef<str>) -> RequestBuilder {
        self.request(Method::PATCH, url)
    }

    /// Starts a `DELETE` request.
    #[must_use]
    pub fn delete(&self, url: impl AsRef<str>) -> RequestBuilder {
        self.request(Method::DELETE, url)
    }

    /// Starts a request with `method`.
    #[must_use]
    pub fn request(&self, method: Method, url: impl AsRef<str>) -> RequestBuilder {
        RequestBuilder {
            client: self.inner.clone(),
            method,
            url: url.as_ref().to_owned(),
            headers: HeaderMap::new(),
            body: None,
            timeout: None,
            allow_error_status: false,
            error: None,
        }
    }
}

/// A request that has not been sent yet.
pub struct RequestBuilder {
    client: reqwest::Client,
    method: Method,
    url: String,
    headers: HeaderMap,
    body: Option<Bytes>,
    timeout: Option<Duration>,
    allow_error_status: bool,
    error: Option<HttpClientError>,
}

impl fmt::Debug for RequestBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RequestBuilder")
            .field("method", &self.method)
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

impl RequestBuilder {
    /// Adds a header. A later call with the same name replaces the value.
    #[must_use]
    pub fn header(mut self, name: impl AsRef<str>, value: impl AsRef<str>) -> Self {
        if self.error.is_some() {
            return self;
        }
        match (
            HeaderName::try_from(name.as_ref()),
            HeaderValue::try_from(value.as_ref()),
        ) {
            (Ok(name), Ok(value)) => {
                self.headers.insert(name, value);
            }
            _ => self.error = Some(HttpClientError::invalid("header is not usable")),
        }
        self
    }

    /// Sets `Authorization: Bearer <token>`.
    #[must_use]
    pub fn bearer_auth(self, token: impl AsRef<str>) -> Self {
        let token = token.as_ref();
        if token.trim().is_empty() {
            let mut builder = self;
            builder.error = Some(HttpClientError::invalid("bearer token must not be empty"));
            return builder;
        }
        self.header("authorization", format!("Bearer {token}"))
    }

    /// Sends `value` as JSON.
    ///
    /// # Errors
    ///
    /// Returns [`HttpClientError::Invalid`] when `value` cannot be serialized.
    pub fn json<T: Serialize + ?Sized>(mut self, value: &T) -> Result<Self, HttpClientError> {
        let body = serde_json::to_vec(value).map_err(|error| {
            HttpClientError::invalid(format!("cannot encode JSON body: {error}"))
        })?;
        self.headers.insert(
            HeaderName::from_static("content-type"),
            HeaderValue::from_static("application/json"),
        );
        self.body = Some(Bytes::from(body));
        Ok(self)
    }

    /// Sends `value` as `application/x-www-form-urlencoded`.
    ///
    /// # Errors
    ///
    /// Returns [`HttpClientError::Invalid`] when `value` cannot be serialized.
    pub fn form<T: Serialize + ?Sized>(mut self, value: &T) -> Result<Self, HttpClientError> {
        let body = serde_urlencoded_body(value)?;
        self.headers.insert(
            HeaderName::from_static("content-type"),
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        );
        self.body = Some(Bytes::from(body));
        Ok(self)
    }

    /// Sends `body` as the raw request body.
    #[must_use]
    pub fn body(mut self, body: impl Into<Bytes>) -> Self {
        self.body = Some(body.into());
        self
    }

    /// Overrides the client timeout for this request.
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Returns the response even when the status is outside `2xx`.
    #[must_use]
    pub fn allow_error_status(mut self) -> Self {
        self.allow_error_status = true;
        self
    }

    /// Sends the request.
    ///
    /// # Errors
    ///
    /// Returns [`HttpClientError::Invalid`] for a bad URL or header,
    /// [`HttpClientError::Transport`] when the server cannot be reached, and
    /// [`HttpClientError::Status`] when the status is outside `2xx` and
    /// [`Self::allow_error_status`] was not called.
    pub async fn send(self) -> Result<HttpResponse, HttpClientError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        let url = check_url(&self.url)?;
        let method = reqwest::Method::from_bytes(self.method.as_str().as_bytes())
            .map_err(HttpClientError::transport)?;
        let mut request = self.client.request(method, url);
        for (name, value) in &self.headers {
            request = request.header(name, value);
        }
        if let Some(body) = self.body {
            request = request.body(body);
        }
        if let Some(timeout) = self.timeout {
            request = request.timeout(timeout);
        }
        let response = request.send().await.map_err(HttpClientError::transport)?;
        let status =
            StatusCode::from_u16(response.status().as_u16()).map_err(HttpClientError::transport)?;
        let mut headers = HeaderMap::new();
        for (name, value) in response.headers() {
            headers.insert(name, value.clone());
        }
        let body = response.bytes().await.map_err(HttpClientError::transport)?;
        if !self.allow_error_status && !status.is_success() {
            return Err(HttpClientError::Status {
                status,
                body: truncate(&body),
            });
        }
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

/// A completed HTTP response.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    status: StatusCode,
    headers: HeaderMap,
    body: Bytes,
}

impl HttpResponse {
    /// Response status.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        self.status
    }

    /// Response headers.
    #[must_use]
    pub fn headers(&self) -> &HeaderMap {
        &self.headers
    }

    /// Raw response body.
    #[must_use]
    pub fn bytes(&self) -> &Bytes {
        &self.body
    }

    /// Response body as UTF-8 text.
    ///
    /// # Errors
    ///
    /// Returns [`HttpClientError::Decode`] when the body is not UTF-8.
    pub fn text(&self) -> Result<&str, HttpClientError> {
        std::str::from_utf8(&self.body).map_err(HttpClientError::decode)
    }

    /// Decodes the response body as JSON.
    ///
    /// # Errors
    ///
    /// Returns [`HttpClientError::Decode`] when the body is not the requested
    /// JSON value.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, HttpClientError> {
        serde_json::from_slice(&self.body).map_err(HttpClientError::decode)
    }
}

fn check_url(url: &str) -> Result<&str, HttpClientError> {
    let url = url.trim();
    if url.is_empty() {
        return Err(HttpClientError::invalid("URL must not be empty"));
    }
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(HttpClientError::invalid(
            "URL must start with http:// or https://",
        ));
    }
    Ok(url)
}

fn truncate(body: &Bytes) -> String {
    const LIMIT: usize = 512;
    let text = String::from_utf8_lossy(body);
    if text.len() <= LIMIT {
        text.into_owned()
    } else {
        let end = text
            .char_indices()
            .map(|(index, _)| index)
            .take_while(|index| *index <= LIMIT)
            .last()
            .unwrap_or(0);
        format!("{}…", &text[..end])
    }
}

fn serde_urlencoded_body<T: Serialize + ?Sized>(value: &T) -> Result<String, HttpClientError> {
    let json = serde_json::to_value(value)
        .map_err(|error| HttpClientError::invalid(format!("cannot encode form body: {error}")))?;
    let Some(object) = json.as_object() else {
        return Err(HttpClientError::invalid("form body must be an object"));
    };
    let mut parts = Vec::new();
    for (key, value) in object {
        let text = match value {
            serde_json::Value::String(text) => text.clone(),
            serde_json::Value::Number(number) => number.to_string(),
            serde_json::Value::Bool(flag) => flag.to_string(),
            serde_json::Value::Null => continue,
            _ => {
                return Err(HttpClientError::invalid(
                    "form body values must be strings, numbers or booleans",
                ));
            }
        };
        parts.push(format!("{}={}", encode(key), encode(&text)));
    }
    Ok(parts.join("&"))
}

fn encode(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char);
            }
            b' ' => encoded.push('+'),
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_a_url_without_a_scheme() {
        let error = check_url("example.com/charges").unwrap_err();
        assert!(matches!(error, HttpClientError::Invalid(_)));
    }

    #[test]
    fn hides_transport_details_from_the_public_error() {
        let error = GeekError::from(HttpClientError::transport("secret=hunter2"));
        assert_eq!(error.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(
            !String::from_utf8(error.to_json())
                .unwrap()
                .contains("hunter2")
        );
    }

    #[test]
    fn encodes_form_fields() {
        let body = serde_urlencoded_body(&serde_json::json!({
            "amount": 15000,
            "currency": "idr"
        }))
        .unwrap();
        assert!(body.contains("amount=15000"), "{body}");
        assert!(body.contains("currency=idr"), "{body}");
    }
}
