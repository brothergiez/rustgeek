use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;

use forgeapi_core::{
    Body, Bytes, HeaderMap, HeaderName, HeaderValue, Method, RemoteAddr, Request, Service, header,
};
use serde::Serialize;

use crate::{TestResponse, insert_header};

/// A request being built by a [`TestClient`](crate::TestClient).
///
/// Nothing is sent until [`send`](TestRequest::send) is awaited.
#[must_use = "call `send` to perform the request"]
pub struct TestRequest {
    service: Arc<dyn Service>,
    method: Method,
    uri: String,
    headers: HeaderMap,
    body: Bytes,
    remote_addr: Option<SocketAddr>,
}

impl TestRequest {
    pub(crate) fn new(
        service: Arc<dyn Service>,
        method: Method,
        path: &str,
        headers: HeaderMap,
    ) -> Self {
        Self {
            service,
            method,
            uri: path.to_owned(),
            headers,
            body: Bytes::new(),
            remote_addr: None,
        }
    }

    /// Sets a header.
    ///
    /// # Panics
    ///
    /// Panics when the name or value is not a valid header.
    pub fn header<K, V>(mut self, name: K, value: V) -> Self
    where
        K: TryInto<HeaderName>,
        K::Error: fmt::Debug,
        V: TryInto<HeaderValue>,
        V::Error: fmt::Debug,
    {
        insert_header(&mut self.headers, name, value);
        self
    }

    /// Sends `authorization: Bearer <token>`.
    ///
    /// # Panics
    ///
    /// Panics when the token is not a valid header value.
    pub fn bearer(self, token: &str) -> Self {
        self.header("authorization", format!("Bearer {token}"))
    }

    /// Appends query parameters to the path.
    ///
    /// ```
    /// # use forgeapi_core::{IntoResponse, Request, service_fn};
    /// # use forgeapi_testing::TestClient;
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() {
    /// # let app = TestClient::new(service_fn(|request: Request| async move {
    /// #     request.uri().to_string().into_response()
    /// # }));
    /// let response = app.get("/search").query(&[("q", "a b"), ("page", "2")]).send().await;
    /// assert_eq!(response.text(), "/search?q=a+b&page=2");
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Panics when `query` cannot be URL encoded.
    pub fn query<T: Serialize + ?Sized>(mut self, query: &T) -> Self {
        let encoded = serde_urlencoded::to_string(query).expect("failed to encode the query");
        if !encoded.is_empty() {
            self.uri
                .push(if self.uri.contains('?') { '&' } else { '?' });
            self.uri.push_str(&encoded);
        }
        self
    }

    /// Sends `value` as a JSON body with `content-type: application/json`.
    ///
    /// # Panics
    ///
    /// Panics when `value` cannot be serialized.
    pub fn json<T: Serialize + ?Sized>(self, value: &T) -> Self {
        let body = serde_json::to_vec(value).expect("failed to serialize the JSON body");
        self.content(body, "application/json")
    }

    /// Sends `value` as a URL encoded form.
    ///
    /// # Panics
    ///
    /// Panics when `value` cannot be URL encoded.
    pub fn form<T: Serialize + ?Sized>(self, value: &T) -> Self {
        let body = serde_urlencoded::to_string(value).expect("failed to encode the form");
        self.content(body, "application/x-www-form-urlencoded")
    }

    /// Sends a raw body, without setting a content type.
    pub fn body(mut self, body: impl Into<Bytes>) -> Self {
        self.body = body.into();
        self
    }

    /// Sets the address the request appears to come from, as used by rate
    /// limiting. Requests have no peer address by default.
    pub fn remote_addr(mut self, address: SocketAddr) -> Self {
        self.remote_addr = Some(address);
        self
    }

    /// Sends the request and reads the whole response.
    ///
    /// # Panics
    ///
    /// Panics when the URI is invalid or the response body fails.
    pub async fn send(self) -> TestResponse {
        let mut request = Request::new(Body::from(self.body));
        *request.method_mut() = self.method;
        *request.uri_mut() = self
            .uri
            .parse()
            .unwrap_or_else(|error| panic!("invalid request URI `{}`: {error}", self.uri));
        *request.headers_mut() = self.headers;
        if let Some(address) = self.remote_addr {
            request.extensions_mut().insert(RemoteAddr(address));
        }

        let (parts, body) = self.service.call(request).await.into_parts();
        let body = body
            .collect()
            .await
            .expect("failed to read the response body");
        TestResponse::new(parts.status, parts.headers, body)
    }

    fn content(mut self, body: impl Into<Bytes>, content_type: &'static str) -> Self {
        self.headers
            .entry(header::CONTENT_TYPE)
            .or_insert(HeaderValue::from_static(content_type));
        self.body(body)
    }
}

impl fmt::Debug for TestRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestRequest")
            .field("method", &self.method)
            .field("uri", &self.uri)
            .finish_non_exhaustive()
    }
}
