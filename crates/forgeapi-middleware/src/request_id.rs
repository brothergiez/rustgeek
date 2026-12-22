use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use forgeapi_context::{RequestContext, RequestId};
use forgeapi_core::{BoxFuture, HeaderName, HeaderValue, Response};

use crate::{Middleware, Next};

/// The default request id header, `x-request-id`.
pub const REQUEST_ID_HEADER: &str = "x-request-id";

const MAX_INCOMING_LEN: usize = 128;

/// Assigns a [`RequestId`] to every request.
///
/// The id is taken from the incoming `x-request-id` header when it is present and
/// well formed (1 to 128 characters from `[A-Za-z0-9._:-]`), and generated otherwise.
/// It is stored in the request extensions, readable through
/// [`RequestContext::request_id`], and echoed in the response header.
///
/// Register it before the [`Logger`](crate::Logger) so log lines include the id.
#[derive(Debug, Clone)]
pub struct RequestIdMiddleware {
    header: HeaderName,
    trust_incoming: bool,
}

impl Default for RequestIdMiddleware {
    fn default() -> Self {
        Self {
            header: HeaderName::from_static(REQUEST_ID_HEADER),
            trust_incoming: true,
        }
    }
}

impl RequestIdMiddleware {
    /// Creates the middleware with the default settings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Uses a different header name for incoming and outgoing ids.
    #[must_use]
    pub fn header(mut self, header: HeaderName) -> Self {
        self.header = header;
        self
    }

    /// Whether to reuse ids sent by clients or proxies. Defaults to `true`.
    /// Disable it when the service is directly exposed to untrusted clients.
    #[must_use]
    pub fn trust_incoming(mut self, trust: bool) -> Self {
        self.trust_incoming = trust;
        self
    }
}

impl Middleware for RequestIdMiddleware {
    fn handle<'a>(&'a self, mut ctx: RequestContext, next: Next) -> BoxFuture<'a, Response> {
        let incoming = self
            .trust_incoming
            .then(|| ctx.header(self.header.as_str()))
            .flatten()
            .filter(|id| is_valid_id(id))
            .map(str::to_owned);
        let id = incoming.unwrap_or_else(generate_request_id);
        ctx.extensions_mut().insert(RequestId::new(id.as_str()));

        Box::pin(async move {
            let mut response = next.run(ctx).await;
            if let Ok(value) = HeaderValue::from_str(&id) {
                response.headers_mut().insert(self.header.clone(), value);
            }
            response
        })
    }
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_INCOMING_LEN
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

/// Generates a random identifier formatted as a version 4 UUID.
///
/// Ids are unique in practice but are not suitable as secrets: they come from the
/// standard library's randomly keyed hasher, not from a cryptographic generator.
pub fn generate_request_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());

    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(count);
    hasher.write_u128(nanos);
    let high = hasher.finish();

    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(high);
    hasher.write_u64(count);
    let low = hasher.finish();

    let mut value = (u128::from(high) << 64) | u128::from(low);
    value = (value & !(0xF << 76)) | (0x4 << 76);
    value = (value & !(0x3 << 62)) | (0x2 << 62);

    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        value >> 96,
        (value >> 80) & 0xFFFF,
        (value >> 64) & 0xFFFF,
        (value >> 48) & 0xFFFF,
        value & 0xFFFF_FFFF_FFFF
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Endpoint, Pipeline};
    use forgeapi_core::{Body, IntoResponse, Request};
    use std::collections::HashSet;
    use std::sync::{Arc, Mutex};

    #[test]
    fn generates_uuid_v4_shaped_ids() {
        let ids: HashSet<String> = (0..1000).map(|_| generate_request_id()).collect();
        assert_eq!(ids.len(), 1000);
        for id in &ids {
            assert_eq!(id.len(), 36);
            assert_eq!(&id[14..15], "4");
            assert!(matches!(&id[19..20], "8" | "9" | "a" | "b"), "{id}");
        }
    }

    #[test]
    fn validates_incoming_ids() {
        assert!(is_valid_id("abc-123_x.y:z"));
        assert!(!is_valid_id(""));
        assert!(!is_valid_id("has space"));
        assert!(!is_valid_id(&"a".repeat(129)));
    }

    async fn run(middleware: RequestIdMiddleware, incoming: Option<&str>) -> (String, String) {
        let seen = Arc::new(Mutex::new(String::new()));
        let recorded = seen.clone();
        let endpoint: Arc<dyn Endpoint> = Arc::new(move |ctx: RequestContext| {
            *recorded.lock().unwrap() = ctx.request_id().unwrap().to_string();
            Box::pin(async { "ok".into_response() }) as BoxFuture<'static, Response>
        });
        let pipeline = Pipeline::new(vec![Arc::new(middleware) as _], endpoint);

        let mut request = Request::builder();
        if let Some(id) = incoming {
            request = request.header(REQUEST_ID_HEADER, id);
        }
        let ctx = RequestContext::from_request(request.body(Body::empty()).unwrap());
        let response = pipeline.call(ctx).await;
        let header = response.headers()[REQUEST_ID_HEADER]
            .to_str()
            .unwrap()
            .to_owned();
        let seen = seen.lock().unwrap().clone();
        (seen, header)
    }

    #[tokio::test]
    async fn reuses_valid_incoming_ids() {
        let (seen, header) = run(RequestIdMiddleware::new(), Some("trace-42")).await;
        assert_eq!(seen, "trace-42");
        assert_eq!(header, "trace-42");
    }

    #[tokio::test]
    async fn replaces_invalid_or_untrusted_ids() {
        let (seen, header) = run(RequestIdMiddleware::new(), Some("bad id")).await;
        assert_ne!(seen, "bad id");
        assert_eq!(seen, header);

        let untrusted = RequestIdMiddleware::new().trust_incoming(false);
        let (seen, _) = run(untrusted, Some("trace-42")).await;
        assert_ne!(seen, "trace-42");
    }
}
