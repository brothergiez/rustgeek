//! Request-scoped context for RustGeek.
//!
//! [`RequestContext`] is created by the application kernel for every request and is
//! handed, by value, to the handler pipeline. It exposes the request metadata, the
//! captured path parameters, the body, request-scoped extensions and the shared
//! [`AppState`].
//!
//! Ownership rules:
//!
//! - A context belongs to exactly one request and is never shared globally.
//! - The application state is shared through an `Arc` and is read-only.
//! - Request-scoped data (authenticated identity, request id, per-request services)
//!   lives in [`RequestContext::extensions_mut`].
//! - The body can be consumed only once.

use std::any::type_name;
use std::net::SocketAddr;
use std::sync::Arc;

use rustgeek_core::{
    AppState, Body, Bytes, Extensions, GeekError, GeekResult, HeaderMap, Method, PathParams,
    RemoteAddr, Request, Uri, Version,
};
use serde::de::DeserializeOwned;

/// Default maximum size of a buffered request body: 2 MiB.
pub const DEFAULT_BODY_LIMIT: usize = 2 * 1024 * 1024;

/// Identifier assigned to a request, stored in the request extensions.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RequestId(Arc<str>);

impl RequestId {
    /// Creates a request id.
    pub fn new(id: impl Into<Arc<str>>) -> Self {
        Self(id.into())
    }

    /// The id as a string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for RequestId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Everything known about a single in-flight request.
#[derive(Debug)]
pub struct RequestContext {
    method: Method,
    uri: Uri,
    version: Version,
    headers: HeaderMap,
    extensions: Extensions,
    params: PathParams,
    route: Option<Arc<str>>,
    body: Option<Body>,
    body_limit: usize,
    state: Arc<AppState>,
}

impl RequestContext {
    /// Creates a context from a request and the shared application state.
    pub fn new(request: Request, state: Arc<AppState>) -> Self {
        let (parts, body) = request.into_parts();
        Self {
            method: parts.method,
            uri: parts.uri,
            version: parts.version,
            headers: parts.headers,
            extensions: parts.extensions,
            params: PathParams::new(),
            route: None,
            body: Some(body),
            body_limit: DEFAULT_BODY_LIMIT,
            state,
        }
    }

    /// Creates a context with empty application state. Useful in tests.
    pub fn from_request(request: Request) -> Self {
        Self::new(request, Arc::new(AppState::new()))
    }

    /// Sets the captured path parameters.
    #[doc(hidden)]
    pub fn set_params(&mut self, params: PathParams) {
        self.params = params;
    }

    /// Records the pattern of the route that matched this request.
    #[doc(hidden)]
    pub fn set_route(&mut self, pattern: Arc<str>) {
        self.route = Some(pattern);
    }

    /// Sets the maximum number of bytes that may be buffered from the body.
    pub fn set_body_limit(&mut self, limit: usize) {
        self.body_limit = limit;
    }

    /// The request method.
    pub fn method(&self) -> &Method {
        &self.method
    }

    /// The full request URI.
    pub fn uri(&self) -> &Uri {
        &self.uri
    }

    /// The request path, without the query string.
    pub fn path(&self) -> &str {
        self.uri.path()
    }

    /// The raw query string, if any.
    pub fn query_string(&self) -> Option<&str> {
        self.uri.query()
    }

    /// Deserializes the query string into `T`.
    ///
    /// A missing query string is treated as empty, so structs whose fields are all
    /// optional deserialize successfully. Returns `400 Bad Request` on failure.
    pub fn query<T: DeserializeOwned>(&self) -> GeekResult<T> {
        serde_urlencoded::from_str(self.query_string().unwrap_or_default()).map_err(|err| {
            GeekError::bad_request(format!("Invalid query string: {err}"))
                .with_code("INVALID_QUERY")
        })
    }

    /// The HTTP version.
    pub fn version(&self) -> Version {
        self.version
    }

    /// The request headers.
    pub fn headers(&self) -> &HeaderMap {
        &self.headers
    }

    /// Mutable access to the request headers.
    pub fn headers_mut(&mut self) -> &mut HeaderMap {
        &mut self.headers
    }

    /// Returns a header value as a string, if present and valid UTF-8.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|value| value.to_str().ok())
    }

    /// The captured path parameters.
    pub fn params(&self) -> &PathParams {
        &self.params
    }

    /// Returns the path parameter called `name`.
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params.get(name)
    }

    /// The pattern of the matched route, for example `/users/:id`.
    pub fn route(&self) -> Option<&str> {
        self.route.as_deref()
    }

    /// The address of the peer, when the request came through the HTTP transport.
    pub fn remote_addr(&self) -> Option<SocketAddr> {
        self.extensions.get::<RemoteAddr>().map(|addr| addr.0)
    }

    /// The request id, when one has been assigned.
    pub fn request_id(&self) -> Option<&RequestId> {
        self.extensions.get::<RequestId>()
    }

    /// Request-scoped extensions.
    pub fn extensions(&self) -> &Extensions {
        &self.extensions
    }

    /// Mutable request-scoped extensions.
    pub fn extensions_mut(&mut self) -> &mut Extensions {
        &mut self.extensions
    }

    /// The shared application state.
    pub fn app_state(&self) -> &Arc<AppState> {
        &self.state
    }

    /// Returns the application state value of type `T`.
    pub fn state<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.state.get::<T>()
    }

    /// Returns the application state value of type `T`, or a `500` error naming the
    /// missing type.
    pub fn require_state<T: Send + Sync + 'static>(&self) -> GeekResult<Arc<T>> {
        self.state::<T>().ok_or_else(|| {
            GeekError::internal(format!(
                "application state `{}` is not registered; register it with `GeekApp::state`",
                type_name::<T>()
            ))
        })
    }

    /// The configured body limit in bytes.
    pub fn body_limit(&self) -> usize {
        self.body_limit
    }

    /// Takes ownership of the raw body. Returns `None` if it was already taken.
    pub fn take_body(&mut self) -> Option<Body> {
        self.body.take()
    }

    /// Returns `true` once the body has been consumed.
    pub fn is_body_consumed(&self) -> bool {
        self.body.is_none()
    }

    /// Buffers the body, enforcing the configured body limit.
    ///
    /// The body can only be read once; a second call returns a `500` error because
    /// it indicates a programming error (two body extractors on one handler).
    pub async fn body_bytes(&mut self) -> GeekResult<Bytes> {
        let body = self.take_body().ok_or_else(|| {
            GeekError::internal("request body was already consumed by another extractor")
        })?;
        body.collect_limited(self.body_limit).await
    }

    /// Buffers the body as UTF-8 text. Returns `400 Bad Request` for invalid UTF-8.
    pub async fn body_text(&mut self) -> GeekResult<String> {
        let bytes = self.body_bytes().await?;
        String::from_utf8(bytes.into())
            .map_err(|_| GeekError::bad_request("Request body is not valid UTF-8"))
    }

    /// Takes this context and leaves an empty one that shares the same state.
    ///
    /// Use this when a handler extracts [`RequestContext`] itself. The body,
    /// headers and extensions move with the returned value.
    pub fn take(&mut self) -> Self {
        let empty = Self {
            method: Method::GET,
            uri: Uri::from_static("/"),
            version: self.version,
            headers: HeaderMap::new(),
            extensions: Extensions::new(),
            params: PathParams::new(),
            route: None,
            body: None,
            body_limit: self.body_limit,
            state: Arc::clone(&self.state),
        };
        std::mem::replace(self, empty)
    }

    /// Reconstructs an HTTP request from the context, including any unconsumed body.
    pub fn into_request(self) -> Request {
        let mut request = Request::new(self.body.unwrap_or_default());
        *request.method_mut() = self.method;
        *request.uri_mut() = self.uri;
        *request.version_mut() = self.version;
        *request.headers_mut() = self.headers;
        *request.extensions_mut() = self.extensions;
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    fn context(uri: &str, body: &'static str) -> RequestContext {
        let request = Request::builder()
            .uri(uri)
            .header("x-trace", "abc")
            .body(Body::from(body))
            .unwrap();
        RequestContext::from_request(request)
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct Paging {
        page: u32,
        per_page: Option<u32>,
    }

    #[test]
    fn exposes_request_metadata() {
        let ctx = context("/users?page=2", "");
        assert_eq!(ctx.method(), Method::GET);
        assert_eq!(ctx.path(), "/users");
        assert_eq!(ctx.query_string(), Some("page=2"));
        assert_eq!(ctx.header("x-trace"), Some("abc"));
    }

    #[test]
    fn parses_query_strings() {
        let ctx = context("/users?page=2", "");
        assert_eq!(
            ctx.query::<Paging>().unwrap(),
            Paging {
                page: 2,
                per_page: None
            }
        );

        let err = context("/users?page=x", "").query::<Paging>().unwrap_err();
        assert_eq!(err.status(), rustgeek_core::StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn body_can_only_be_consumed_once() {
        let mut ctx = context("/", "payload");
        assert_eq!(ctx.body_text().await.unwrap(), "payload");
        assert!(ctx.is_body_consumed());
        assert!(ctx.body_bytes().await.is_err());
    }

    #[tokio::test]
    async fn enforces_body_limit() {
        let mut ctx = context("/", "0123456789");
        ctx.set_body_limit(5);
        let err = ctx.body_bytes().await.unwrap_err();
        assert_eq!(err.status(), rustgeek_core::StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[test]
    fn take_moves_the_request_and_keeps_state() {
        let mut state = AppState::new();
        state.insert(7_u8);
        let request = Request::builder()
            .uri("/graphql")
            .header("x-trace", "abc")
            .body(Body::from("payload"))
            .unwrap();
        let mut ctx = RequestContext::new(request, Arc::new(state));
        let taken = ctx.take();
        assert_eq!(taken.path(), "/graphql");
        assert_eq!(taken.header("x-trace"), Some("abc"));
        assert!(!taken.is_body_consumed());
        assert_eq!(ctx.path(), "/");
        assert!(ctx.header("x-trace").is_none());
        assert!(ctx.is_body_consumed());
        assert_eq!(*ctx.require_state::<u8>().unwrap(), 7);
    }

    #[test]
    fn reads_application_state() {
        let mut state = AppState::new();
        state.insert(42_u32);
        let ctx = RequestContext::new(Request::new(Body::empty()), Arc::new(state));
        assert_eq!(*ctx.require_state::<u32>().unwrap(), 42);
        assert!(ctx.require_state::<String>().is_err());
    }
}
