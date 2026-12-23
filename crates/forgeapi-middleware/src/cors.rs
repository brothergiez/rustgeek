use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use forgeapi_context::RequestContext;
use forgeapi_core::{
    BoxFuture, HeaderMap, HeaderName, HeaderValue, IntoResponse, Method, Response, StatusCode,
    header,
};

use crate::{Middleware, Next};

type OriginPredicate = Arc<dyn Fn(&str) -> bool + Send + Sync>;

#[derive(Clone)]
enum Origins {
    Any,
    List(Vec<String>),
    Predicate(OriginPredicate),
}

#[derive(Clone)]
enum AllowedHeaders {
    Reflect,
    List(Vec<HeaderName>),
}

/// Cross-Origin Resource Sharing (CORS).
///
/// No origin is allowed until one is configured. Register `Cors` as **global**
/// middleware: browsers send preflight `OPTIONS` requests that match no route, so
/// route and group middleware never see them.
///
/// | Setting | Default |
/// |---|---|
/// | Origins | none |
/// | Methods | `GET`, `HEAD`, `POST`, `PUT`, `PATCH`, `DELETE` |
/// | Request headers | `content-type`, `authorization` |
/// | Credentials | not allowed |
/// | Preflight cache | 1 hour |
///
/// ```
/// use forgeapi_middleware::Cors;
///
/// let cors = Cors::new()
///     .allow_origin("https://app.example.com")
///     .allow_credentials(true);
/// ```
///
/// CORS tells browsers which web pages may read responses. It is not access
/// control: other clients ignore it, so protected routes still need
/// authentication.
#[derive(Clone)]
pub struct Cors {
    origins: Origins,
    methods: Vec<Method>,
    headers: AllowedHeaders,
    exposed: Vec<HeaderName>,
    credentials: bool,
    max_age: Option<Duration>,
}

impl Default for Cors {
    fn default() -> Self {
        Self {
            origins: Origins::List(Vec::new()),
            methods: vec![
                Method::GET,
                Method::HEAD,
                Method::POST,
                Method::PUT,
                Method::PATCH,
                Method::DELETE,
            ],
            headers: AllowedHeaders::List(vec![header::CONTENT_TYPE, header::AUTHORIZATION]),
            exposed: Vec::new(),
            credentials: false,
            max_age: Some(Duration::from_secs(3600)),
        }
    }
}

impl Cors {
    /// Creates a policy that allows no origin yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Allows an origin such as `https://app.example.com`. Passing `*` is the same
    /// as [`Cors::allow_any_origin`].
    ///
    /// # Panics
    ///
    /// Panics when `*` is combined with credentials.
    #[must_use]
    pub fn allow_origin(mut self, origin: impl AsRef<str>) -> Self {
        let origin = origin.as_ref().trim().trim_end_matches('/');
        if origin == "*" {
            return self.allow_any_origin();
        }
        let origin = origin.to_ascii_lowercase();
        match &mut self.origins {
            Origins::List(list) => list.push(origin),
            _ => self.origins = Origins::List(vec![origin]),
        }
        self
    }

    /// Allows every origin.
    ///
    /// # Panics
    ///
    /// Panics when credentials are allowed: any website could then act on behalf
    /// of a signed-in user.
    #[must_use]
    pub fn allow_any_origin(mut self) -> Self {
        self.origins = Origins::Any;
        self.check_credentials();
        self
    }

    /// Allows the origins accepted by `predicate`, for example every subdomain of
    /// your own domain. Match the whole host: `ends_with("example.com")` would also
    /// accept `evil-example.com`.
    #[must_use]
    pub fn allow_origin_if(
        mut self,
        predicate: impl Fn(&str) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.origins = Origins::Predicate(Arc::new(predicate));
        self
    }

    /// Replaces the allowed request methods.
    #[must_use]
    pub fn allow_methods(mut self, methods: impl IntoIterator<Item = Method>) -> Self {
        self.methods = methods.into_iter().collect();
        self
    }

    /// Replaces the allowed request headers.
    #[must_use]
    pub fn allow_headers(mut self, headers: impl IntoIterator<Item = HeaderName>) -> Self {
        self.headers = AllowedHeaders::List(headers.into_iter().collect());
        self
    }

    /// Allows whatever headers a preflight request asks for.
    #[must_use]
    pub fn allow_any_header(mut self) -> Self {
        self.headers = AllowedHeaders::Reflect;
        self
    }

    /// Lets scripts read these response headers.
    #[must_use]
    pub fn expose_headers(mut self, headers: impl IntoIterator<Item = HeaderName>) -> Self {
        self.exposed = headers.into_iter().collect();
        self
    }

    /// Allows cookies and other credentials on cross-origin requests.
    ///
    /// # Panics
    ///
    /// Panics when every origin is allowed.
    #[must_use]
    pub fn allow_credentials(mut self, allow: bool) -> Self {
        self.credentials = allow;
        self.check_credentials();
        self
    }

    /// How long browsers may cache a preflight response, or `None` to omit it.
    #[must_use]
    pub fn max_age(mut self, max_age: Option<Duration>) -> Self {
        self.max_age = max_age;
        self
    }

    fn check_credentials(&self) {
        assert!(
            !(self.credentials && matches!(self.origins, Origins::Any)),
            "CORS: credentials cannot be allowed for every origin; list the origins instead"
        );
    }

    /// The `access-control-allow-origin` value for `origin`, if it is allowed.
    fn allow_value(&self, origin: &HeaderValue) -> Option<HeaderValue> {
        let allowed = match &self.origins {
            Origins::Any => return Some(HeaderValue::from_static("*")),
            Origins::List(list) => {
                let origin = origin.to_str().ok()?;
                list.iter().any(|item| item.eq_ignore_ascii_case(origin))
            }
            Origins::Predicate(predicate) => predicate(origin.to_str().ok()?),
        };
        allowed.then(|| origin.clone())
    }

    /// Whether the response differs between origins, which caches must know.
    fn varies_by_origin(&self) -> bool {
        !matches!(self.origins, Origins::Any)
    }

    fn preflight(&self, origin: &HeaderValue, requested: &HeaderMap) -> Response {
        let mut response = StatusCode::NO_CONTENT.into_response();
        let headers = response.headers_mut();
        headers.append(
            header::VARY,
            HeaderValue::from_static(
                "origin, access-control-request-method, access-control-request-headers",
            ),
        );

        let method_allowed = requested
            .get(header::ACCESS_CONTROL_REQUEST_METHOD)
            .and_then(|value| Method::from_bytes(value.as_bytes()).ok())
            .is_some_and(|method| self.methods.contains(&method));
        let Some(allow_origin) = self.allow_value(origin).filter(|_| method_allowed) else {
            // Without CORS headers the browser blocks the actual request.
            return response;
        };

        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, allow_origin);
        if let Some(value) = join(self.methods.iter().map(Method::as_str)) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_METHODS, value);
        }
        let allow_headers = match &self.headers {
            AllowedHeaders::Reflect => requested
                .get(header::ACCESS_CONTROL_REQUEST_HEADERS)
                .cloned(),
            AllowedHeaders::List(list) => join(list.iter().map(HeaderName::as_str)),
        };
        if let Some(value) = allow_headers {
            headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, value);
        }
        if self.credentials {
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
                HeaderValue::from_static("true"),
            );
        }
        if let Some(max_age) = self.max_age {
            headers.insert(
                header::ACCESS_CONTROL_MAX_AGE,
                HeaderValue::from(max_age.as_secs()),
            );
        }
        response
    }

    fn apply(&self, origin: Option<&HeaderValue>, response: &mut Response) {
        let headers = response.headers_mut();
        if self.varies_by_origin() {
            headers.append(header::VARY, HeaderValue::from_static("origin"));
        }
        let Some(allow_origin) = origin.and_then(|origin| self.allow_value(origin)) else {
            return;
        };
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, allow_origin);
        if self.credentials {
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
                HeaderValue::from_static("true"),
            );
        }
        if let Some(value) = join(self.exposed.iter().map(HeaderName::as_str)) {
            headers.insert(header::ACCESS_CONTROL_EXPOSE_HEADERS, value);
        }
    }
}

fn join<'a>(items: impl Iterator<Item = &'a str>) -> Option<HeaderValue> {
    let list = items.collect::<Vec<_>>().join(", ");
    if list.is_empty() {
        None
    } else {
        HeaderValue::from_str(&list).ok()
    }
}

impl Middleware for Cors {
    fn handle<'a>(&'a self, ctx: RequestContext, next: Next) -> BoxFuture<'a, Response> {
        Box::pin(async move {
            let origin = ctx.headers().get(header::ORIGIN).cloned();

            if let Some(origin) = &origin {
                let is_preflight = ctx.method() == Method::OPTIONS
                    && ctx
                        .headers()
                        .contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);
                if is_preflight {
                    return self.preflight(origin, ctx.headers());
                }
            }

            let mut response = next.run(ctx).await;
            self.apply(origin.as_ref(), &mut response);
            response
        })
    }
}

impl fmt::Debug for Cors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let origins: &dyn fmt::Debug = match &self.origins {
            Origins::Any => &"*",
            Origins::List(list) => list,
            Origins::Predicate(_) => &"<predicate>",
        };
        f.debug_struct("Cors")
            .field("origins", origins)
            .field("methods", &self.methods)
            .field("credentials", &self.credentials)
            .field("max_age", &self.max_age)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Endpoint, Pipeline};
    use forgeapi_core::{Body, Request};

    const APP: &str = "https://app.example.com";

    async fn send(cors: Cors, request: Request) -> Response {
        let endpoint: Arc<dyn Endpoint> = Arc::new(|_ctx: RequestContext| {
            Box::pin(async { "handled".into_response() }) as BoxFuture<'static, Response>
        });
        Pipeline::new(vec![Arc::new(cors) as _], endpoint)
            .call(RequestContext::from_request(request))
            .await
    }

    fn get(origin: &str) -> Request {
        Request::builder()
            .header(header::ORIGIN, origin)
            .body(Body::empty())
            .unwrap()
    }

    fn preflight(origin: &str, method: &str) -> Request {
        Request::builder()
            .method(Method::OPTIONS)
            .header(header::ORIGIN, origin)
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, method)
            .header(header::ACCESS_CONTROL_REQUEST_HEADERS, "x-custom")
            .body(Body::empty())
            .unwrap()
    }

    #[tokio::test]
    async fn answers_preflight_requests_without_calling_the_handler() {
        let cors = Cors::new().allow_origin("https://App.example.com/");
        let response = send(cors, preflight(APP, "DELETE")).await;

        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let headers = response.headers();
        assert_eq!(headers[header::ACCESS_CONTROL_ALLOW_ORIGIN], APP);
        assert_eq!(
            headers[header::ACCESS_CONTROL_ALLOW_METHODS],
            "GET, HEAD, POST, PUT, PATCH, DELETE"
        );
        assert_eq!(
            headers[header::ACCESS_CONTROL_ALLOW_HEADERS],
            "content-type, authorization"
        );
        assert_eq!(headers[header::ACCESS_CONTROL_MAX_AGE], "3600");
    }

    #[tokio::test]
    async fn rejects_unknown_origins_and_methods() {
        let cors = Cors::new().allow_origin(APP).allow_methods([Method::GET]);

        for request in [
            preflight("https://evil.example.com", "GET"),
            preflight(APP, "DELETE"),
        ] {
            let response = send(cors.clone(), request).await;
            assert!(
                !response
                    .headers()
                    .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            );
        }

        let response = send(cors, get("https://evil.example.com")).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            !response
                .headers()
                .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        );
        assert_eq!(response.headers()[header::VARY], "origin");
    }

    #[tokio::test]
    async fn decorates_actual_requests() {
        let cors = Cors::new()
            .allow_origin(APP)
            .allow_credentials(true)
            .expose_headers([HeaderName::from_static("x-request-id")]);
        let response = send(cors, get(APP)).await;

        let headers = response.headers();
        assert_eq!(headers[header::ACCESS_CONTROL_ALLOW_ORIGIN], APP);
        assert_eq!(headers[header::ACCESS_CONTROL_ALLOW_CREDENTIALS], "true");
        assert_eq!(
            headers[header::ACCESS_CONTROL_EXPOSE_HEADERS],
            "x-request-id"
        );
    }

    #[tokio::test]
    async fn supports_wildcards_predicates_and_header_reflection() {
        let response = send(Cors::new().allow_origin("*"), get(APP)).await;
        assert_eq!(response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
        assert!(!response.headers().contains_key(header::VARY));

        let cors = Cors::new()
            .allow_origin_if(|origin| origin.ends_with(".example.com"))
            .allow_any_header();
        let response = send(cors, preflight(APP, "GET")).await;
        assert_eq!(response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], APP);
        assert_eq!(
            response.headers()[header::ACCESS_CONTROL_ALLOW_HEADERS],
            "x-custom"
        );
    }

    #[test]
    #[should_panic(expected = "credentials cannot be allowed")]
    fn refuses_credentials_for_every_origin() {
        let _ = Cors::new().allow_any_origin().allow_credentials(true);
    }
}
