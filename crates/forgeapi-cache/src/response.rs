use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use forgeapi_context::RequestContext;
use forgeapi_core::{
    Body, BoxFuture, Bytes, Credentialed, HeaderMap, HeaderName, HeaderValue, Method, Response,
    StatusCode, header,
};
use forgeapi_middleware::{Middleware, Next};

use crate::cache::Cache;
use crate::store::CacheError;

/// The default largest response body that is cached: 1 MiB.
const DEFAULT_MAX_BODY: usize = 1024 * 1024;

/// Request headers that identify a caller.
const CREDENTIALS: [&str; 4] = [
    "authorization",
    "cookie",
    "proxy-authorization",
    "x-api-key",
];

/// The key holding a value that changes with every invalidation. Paths start
/// with `/`, so no response shares it.
const EPOCH: &str = "\0epoch";

/// Response headers that belong to one request.
const PER_REQUEST: [&str; 5] = [
    "connection",
    "date",
    "transfer-encoding",
    "x-cache",
    "x-request-id",
];

/// Middleware that answers repeated `GET` requests from a [`Cache`].
///
/// Only responses that are safe to share are stored and served:
///
/// - Requests carrying `Authorization`, `Cookie`, `Proxy-Authorization` or
///   `x-api-key` bypass the cache entirely, as does every caller identified by
///   authentication middleware (see [`Credentialed`]), whichever header they
///   use. Name other headers that identify a caller with
///   [`skip_header`](Self::skip_header).
/// - Only `200` responses with a buffered body are stored, never ones setting
///   cookies or marked `Cache-Control: private`, `no-store` or `no-cache`.
/// - The key holds the path, query, host, `Origin` and the headers given to
///   [`vary_by`](Self::vary_by). A response with a `Vary` on any other header is
///   not stored.
///
/// Register it after middleware that rejects requests for other reasons, such as
/// an IP allow list, because a cached response skips everything behind it.
///
/// Responses carry `x-cache: HIT` or `x-cache: MISS`.
///
/// ```
/// use std::time::Duration;
/// use forgeapi_cache::{Cache, CacheResponses};
///
/// let pages = CacheResponses::new(Cache::memory(), Duration::from_secs(30))
///     .vary_by("accept-language");
/// ```
#[derive(Debug, Clone)]
pub struct CacheResponses {
    cache: Cache,
    ttl: Duration,
    max_body: usize,
    vary: Vec<HeaderName>,
    skip: Vec<HeaderName>,
}

impl CacheResponses {
    /// Caches responses in `cache` for `ttl`.
    pub fn new(cache: Cache, ttl: Duration) -> Self {
        Self {
            cache: cache.namespaced("http"),
            ttl,
            max_body: DEFAULT_MAX_BODY,
            vary: vec![header::HOST, header::ORIGIN],
            skip: CREDENTIALS
                .iter()
                .map(|name| HeaderName::from_static(name))
                .collect(),
        }
    }

    /// Keeps a separate response for each value of a request header.
    ///
    /// # Panics
    ///
    /// Panics when `name` is not a valid header name.
    #[must_use]
    pub fn vary_by(mut self, name: &str) -> Self {
        self.vary.push(header_name(name));
        self
    }

    /// Bypasses the cache for requests with this header.
    ///
    /// # Panics
    ///
    /// Panics when `name` is not a valid header name.
    #[must_use]
    pub fn skip_header(mut self, name: &str) -> Self {
        self.skip.push(header_name(name));
        self
    }

    /// The largest response body to store. Defaults to 1 MiB.
    #[must_use]
    pub fn max_body_size(mut self, bytes: usize) -> Self {
        self.max_body = bytes;
        self
    }

    /// Forgets the responses of every path starting with `prefix`, for example
    /// after a write. Returns how many were removed.
    pub async fn invalidate(&self, prefix: &str) -> Result<u64, CacheError> {
        // Before deleting, so that a request still producing the old response
        // notices and does not put it back.
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let epoch = format!(
            "{now}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        self.cache
            .store()
            .set(&self.cache.key(EPOCH), Bytes::from(epoch), None)
            .await?;
        self.cache
            .store()
            .delete_prefix(&self.cache.key(prefix))
            .await
    }

    fn key(&self, ctx: &RequestContext) -> Option<String> {
        if ctx.method() != Method::GET
            || ctx.extensions().get::<Credentialed>().is_some()
            || self.skip.iter().any(|h| ctx.headers().contains_key(h))
        {
            return None;
        }
        // Header values cannot contain newlines, so fields cannot run together.
        // HTTP/2 names the host in the URI rather than in a `Host` header.
        let mut key = format!(
            "{}\n{}\n{}",
            ctx.path(),
            ctx.query_string().unwrap_or_default(),
            ctx.uri().authority().map_or("", |a| a.as_str())
        );
        for name in &self.vary {
            key.push('\n');
            for value in ctx.headers().get_all(name) {
                key.push_str(&String::from_utf8_lossy(value.as_bytes()));
                key.push(',');
            }
        }
        Some(self.cache.key(&key))
    }

    fn is_shareable(&self, response: &Response) -> bool {
        let headers = response.headers();
        let restricted = headers.get_all(header::CACHE_CONTROL).iter().any(|value| {
            value.to_str().map_or(true, |value| {
                let value = value.to_ascii_lowercase();
                ["private", "no-store", "no-cache"]
                    .iter()
                    .any(|directive| value.contains(directive))
            })
        });
        let varies_elsewhere = headers.get_all(header::VARY).iter().any(|value| {
            value.to_str().map_or(true, |value| {
                value.split(',').map(str::trim).any(|name| {
                    !self
                        .vary
                        .iter()
                        .any(|known| known.as_str().eq_ignore_ascii_case(name))
                })
            })
        });
        response.status() == StatusCode::OK
            && response.extensions().get::<Credentialed>().is_none()
            && !headers.contains_key(header::SET_COOKIE)
            && !restricted
            && !varies_elsewhere
            && response
                .body()
                .exact_len()
                .is_some_and(|len| len <= self.max_body as u64)
    }

    /// The current epoch, or `None` when the store cannot tell.
    async fn epoch(&self) -> Option<Option<Bytes>> {
        match self.cache.store().get(&self.cache.key(EPOCH)).await {
            Ok(epoch) => Some(epoch),
            Err(error) => {
                tracing::warn!(%error, "response cache read failed");
                None
            }
        }
    }

    /// Stores a response, unless an invalidation happened while producing it.
    async fn store(&self, key: &str, stored: Bytes, epoch: Option<Bytes>) {
        let store = self.cache.store();
        if let Err(error) = store.set(key, stored, Some(self.ttl)).await {
            tracing::warn!(%error, "response cache write failed");
            return;
        }
        // Checked after writing: a later invalidation deletes the entry itself.
        if self.epoch().await != Some(epoch)
            && let Err(error) = store.delete(key).await
        {
            tracing::warn!(%error, "failed to drop an outdated response");
        }
    }

    async fn serve(&self, ctx: RequestContext, next: Next) -> Response {
        let Some(key) = self.key(&ctx) else {
            return next.run(ctx).await;
        };
        match self.cache.store().get(&key).await {
            Ok(Some(stored)) => {
                if let Some(response) = decode(stored) {
                    return mark(response, "HIT");
                }
            }
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "response cache read failed"),
        }

        let epoch = self.epoch().await;
        let response = next.run(ctx).await;
        if !self.is_shareable(&response) {
            return response;
        }
        let (parts, body) = response.into_parts();
        // The length is known and small, so this cannot fail for a sound body.
        let body = match body.collect().await {
            Ok(body) => body,
            Err(error) => {
                tracing::error!(%error, "failed to buffer a response body");
                let mut response = Response::new(Body::empty());
                *response.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
                return response;
            }
        };
        if let Some(epoch) = epoch
            && let Some(stored) = encode(&parts.headers, &body)
        {
            self.store(&key, stored, epoch).await;
        }
        mark(Response::from_parts(parts, Body::full(body)), "MISS")
    }
}

fn header_name(name: &str) -> HeaderName {
    HeaderName::try_from(name).unwrap_or_else(|_| panic!("invalid header name `{name}`"))
}

fn mark(mut response: Response, state: &'static str) -> Response {
    response
        .headers_mut()
        .insert("x-cache", HeaderValue::from_static(state));
    response
}

/// Stored as the length of the header list, the header list, then the body.
fn encode(headers: &HeaderMap, body: &[u8]) -> Option<Bytes> {
    let headers: Vec<(&str, &[u8])> = headers
        .iter()
        .filter(|(name, _)| !PER_REQUEST.contains(&name.as_str()))
        .map(|(name, value)| (name.as_str(), value.as_bytes()))
        .collect();
    let headers = serde_json::to_vec(&headers).ok()?;
    let length = u32::try_from(headers.len()).ok()?.to_be_bytes();
    Some(Bytes::from([&length, headers.as_slice(), body].concat()))
}

fn decode(stored: Bytes) -> Option<Response> {
    let length = u32::from_be_bytes(stored.get(..4)?.try_into().ok()?) as usize;
    let end = length.checked_add(4)?;
    let headers: Vec<(String, Vec<u8>)> = serde_json::from_slice(stored.get(4..end)?).ok()?;
    let mut response = Response::new(Body::full(stored.slice(end..)));
    for (name, value) in headers {
        response.headers_mut().append(
            HeaderName::try_from(name).ok()?,
            HeaderValue::from_bytes(&value).ok()?,
        );
    }
    Some(response)
}

impl Middleware for CacheResponses {
    fn handle<'a>(&'a self, ctx: RequestContext, next: Next) -> BoxFuture<'a, Response> {
        Box::pin(self.serve(ctx, next))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    use forgeapi_core::{IntoResponse, Request};
    use forgeapi_middleware::{BoxMiddleware, Endpoint, Pipeline};

    use super::*;

    /// A pipeline whose response body counts how often it was produced.
    fn pipeline(cache: CacheResponses, extra: Option<(&'static str, &'static str)>) -> Pipeline {
        let calls = Arc::new(AtomicUsize::new(0));
        let endpoint: Arc<dyn Endpoint> = Arc::new(move |_: RequestContext| {
            let call = calls.fetch_add(1, Ordering::SeqCst) + 1;
            Box::pin(async move {
                let mut response = call.to_string().into_response();
                if let Some((name, value)) = extra {
                    response
                        .headers_mut()
                        .insert(name, HeaderValue::from_static(value));
                }
                response
            }) as BoxFuture<'static, Response>
        });
        Pipeline::new(vec![Arc::new(cache) as BoxMiddleware], endpoint)
    }

    async fn get(pipeline: &Pipeline, uri: &str, headers: &[(&str, &str)]) -> (String, String) {
        let mut request = Request::builder().uri(uri);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let ctx = RequestContext::from_request(request.body(Body::empty()).unwrap());
        let response = pipeline.clone().call(ctx).await;
        let state = response
            .headers()
            .get("x-cache")
            .map_or("-", |value| value.to_str().unwrap())
            .to_owned();
        let body = response.into_body().collect().await.unwrap();
        (String::from_utf8(body.to_vec()).unwrap(), state)
    }

    fn expect(body: &str, state: &str) -> (String, String) {
        (body.to_owned(), state.to_owned())
    }

    fn cache() -> CacheResponses {
        CacheResponses::new(Cache::memory(), Duration::from_secs(60))
    }

    #[tokio::test]
    async fn repeats_the_stored_response() {
        let cache = cache();
        let pipeline = pipeline(cache.clone(), None);

        assert_eq!(get(&pipeline, "/a", &[]).await, expect("1", "MISS"));
        assert_eq!(get(&pipeline, "/a", &[]).await, expect("1", "HIT"));
        assert_eq!(get(&pipeline, "/a?page=2", &[]).await, expect("2", "MISS"));
        let origin = [("origin", "https://other.example")];
        assert_eq!(get(&pipeline, "/a", &origin).await, expect("3", "MISS"));

        assert_eq!(cache.invalidate("/a").await.unwrap(), 3);
        assert_eq!(get(&pipeline, "/a", &[]).await, expect("4", "MISS"));
    }

    #[tokio::test]
    async fn never_shares_with_identified_callers() {
        let pipeline = pipeline(cache(), None);
        get(&pipeline, "/a", &[]).await;

        for name in ["authorization", "cookie", "x-api-key"] {
            let (_, state) = get(&pipeline, "/a", &[(name, "secret")]).await;
            assert_eq!(state, "-", "{name}");
        }
        assert_eq!(get(&pipeline, "/a", &[]).await, expect("1", "HIT"));
    }

    #[tokio::test]
    async fn never_shares_with_authenticated_callers() {
        /// Identifies callers by a header the cache does not know.
        struct Tenant;
        impl Middleware for Tenant {
            fn handle<'a>(
                &'a self,
                mut ctx: RequestContext,
                next: Next,
            ) -> BoxFuture<'a, Response> {
                Box::pin(async move {
                    let identified = ctx.headers().contains_key("x-tenant-key");
                    if identified {
                        ctx.extensions_mut().insert(Credentialed);
                    }
                    let mut response = next.run(ctx).await;
                    if identified {
                        response.extensions_mut().insert(Credentialed);
                    }
                    response
                })
            }
        }
        let key = [("x-tenant-key", "secret")];
        let calls = Arc::new(AtomicUsize::new(0));
        let endpoint: Arc<dyn Endpoint> = Arc::new(move |_: RequestContext| {
            let call = calls.fetch_add(1, Ordering::SeqCst) + 1;
            Box::pin(async move { call.to_string().into_response() })
                as BoxFuture<'static, Response>
        });

        // Authentication before the cache: the request is marked.
        let cache_behind = Pipeline::new(
            vec![
                Arc::new(Tenant) as BoxMiddleware,
                Arc::new(cache()) as BoxMiddleware,
            ],
            endpoint.clone(),
        );
        get(&cache_behind, "/a", &[]).await;
        assert_eq!(get(&cache_behind, "/a", &key).await, expect("2", "-"));

        // Authentication after it: the response is marked.
        let cache_in_front = Pipeline::new(
            vec![
                Arc::new(cache()) as BoxMiddleware,
                Arc::new(Tenant) as BoxMiddleware,
            ],
            endpoint,
        );
        assert_eq!(get(&cache_in_front, "/a", &key).await, expect("3", "-"));
        assert_eq!(get(&cache_in_front, "/a", &[]).await, expect("4", "MISS"));
    }

    #[tokio::test]
    async fn keeps_hosts_apart() {
        let pipeline = pipeline(cache(), None);
        assert_eq!(
            get(&pipeline, "http://one.test/a", &[]).await,
            expect("1", "MISS")
        );
        assert_eq!(
            get(&pipeline, "http://two.test/a", &[]).await,
            expect("2", "MISS")
        );
    }

    #[tokio::test]
    async fn drops_responses_produced_during_an_invalidation() {
        let cache = cache();
        let invalidator = cache.clone();
        let calls = Arc::new(AtomicUsize::new(0));
        let endpoint: Arc<dyn Endpoint> = Arc::new(move |_: RequestContext| {
            let call = calls.fetch_add(1, Ordering::SeqCst) + 1;
            let invalidator = invalidator.clone();
            Box::pin(async move {
                // A write lands while the first response is being produced.
                if call == 1 {
                    invalidator.invalidate("/a").await.unwrap();
                }
                call.to_string().into_response()
            }) as BoxFuture<'static, Response>
        });
        let pipeline = Pipeline::new(vec![Arc::new(cache) as BoxMiddleware], endpoint);

        assert_eq!(get(&pipeline, "/a", &[]).await, expect("1", "MISS"));
        assert_eq!(get(&pipeline, "/a", &[]).await, expect("2", "MISS"));
        assert_eq!(get(&pipeline, "/a", &[]).await, expect("2", "HIT"));
    }

    #[tokio::test]
    async fn skips_private_responses() {
        for header in [
            ("set-cookie", "a=b"),
            ("cache-control", "private, max-age=60"),
            ("cache-control", "no-store"),
            ("vary", "x-tenant"),
            ("vary", "*"),
        ] {
            let pipeline = pipeline(cache(), Some(header));
            get(&pipeline, "/a", &[]).await;
            assert_eq!(get(&pipeline, "/a", &[]).await.0, "2", "{header:?}");
        }
    }
}
