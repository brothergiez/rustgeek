//! In-process testing for ForgeApi applications.
//!
//! A [`TestClient`] sends requests straight into a [`Service`], so tests run the
//! whole pipeline (routing, middleware, extractors and handlers) without opening a
//! TCP socket.
//!
//! ```
//! use rustgeek_core::{IntoResponse, Request, service_fn};
//! use rustgeek_testing::TestClient;
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() {
//! let app = TestClient::new(service_fn(|request: Request| async move {
//!     format!("hello {}", request.uri().path()).into_response()
//! }));
//!
//! let response = app.get("/world").send().await;
//!
//! assert_eq!(response.status(), 200);
//! assert_eq!(response.text(), "hello /world");
//! # }
//! ```

mod request;
mod response;

use std::fmt;
use std::sync::Arc;

use rustgeek_core::{HeaderMap, HeaderName, HeaderValue, Method, Service};

pub use request::TestRequest;
pub use response::TestResponse;

/// Sends requests to a [`Service`] in-process.
///
/// Cloning is cheap: clones share the service, and therefore its state.
#[derive(Clone)]
pub struct TestClient {
    service: Arc<dyn Service>,
    headers: HeaderMap,
}

macro_rules! request_methods {
    ($($name:ident => $method:ident),*) => {$(
        #[doc = concat!("Starts a `", stringify!($method), "` request.")]
        pub fn $name(&self, path: &str) -> TestRequest {
            self.request(Method::$method, path)
        }
    )*};
}

impl TestClient {
    /// Creates a client for `service`.
    pub fn new(service: impl Service) -> Self {
        Self {
            service: Arc::new(service),
            headers: HeaderMap::new(),
        }
    }

    /// Adds a header to every request of this client.
    ///
    /// # Panics
    ///
    /// Panics when the name or value is not a valid header.
    #[must_use]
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

    /// Sends `authorization: Bearer <token>` with every request.
    ///
    /// # Panics
    ///
    /// Panics when the token is not a valid header value.
    #[must_use]
    pub fn bearer(self, token: &str) -> Self {
        self.header("authorization", format!("Bearer {token}"))
    }

    /// Starts a request with any method.
    pub fn request(&self, method: Method, path: &str) -> TestRequest {
        TestRequest::new(
            Arc::clone(&self.service),
            method,
            path,
            self.headers.clone(),
        )
    }

    request_methods!(
        get => GET,
        post => POST,
        put => PUT,
        patch => PATCH,
        delete => DELETE,
        options => OPTIONS,
        head => HEAD
    );
}

impl fmt::Debug for TestClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestClient").finish_non_exhaustive()
    }
}

fn insert_header<K, V>(headers: &mut HeaderMap, name: K, value: V)
where
    K: TryInto<HeaderName>,
    K::Error: fmt::Debug,
    V: TryInto<HeaderValue>,
    V::Error: fmt::Debug,
{
    let name = name.try_into().expect("invalid header name");
    let value = value.try_into().expect("invalid header value");
    headers.insert(name, value);
}
