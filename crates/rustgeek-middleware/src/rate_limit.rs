use std::collections::HashMap;
use std::fmt;
use std::hash::{BuildHasher, RandomState};
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rustgeek_context::RequestContext;
use rustgeek_core::{
    BoxFuture, ForgeError, HeaderName, HeaderValue, IntoResponse, Response, header,
};

use crate::{Middleware, Next};

/// Default number of clients tracked at once.
const DEFAULT_MAX_KEYS: usize = 100_000;

/// Longer keys are stored as their hash.
const MAX_KEY_BYTES: usize = 64;

type KeyFn = Arc<dyn Fn(&RequestContext) -> Option<String> + Send + Sync>;

/// Limits how often each client may call the application.
///
/// A client may burst up to `limit` requests, after which capacity returns
/// steadily at `limit` per `window`. Requests over the limit receive
/// `429 Too Many Requests` with a `retry-after` header; every limited response
/// carries `ratelimit-limit`, `ratelimit-remaining` and `ratelimit-reset`.
///
/// ```
/// use std::time::Duration;
/// use rustgeek_middleware::RateLimit;
///
/// let api = RateLimit::per_minute(600);
/// let login = RateLimit::new(5, Duration::from_secs(15 * 60));
/// ```
///
/// Clients are identified by their IP address (IPv6 addresses by their `/64`
/// network). Behind a reverse proxy every request comes from the proxy, so use
/// [`RateLimit::key_by`] with a header your proxy sets and clients cannot forge.
///
/// Clones share their counters. Counters live in process memory: each instance of
/// a horizontally scaled service enforces its own limit.
#[derive(Clone)]
pub struct RateLimit {
    limit: u32,
    window: Duration,
    key: KeyFn,
    state: Arc<Mutex<State>>,
}

struct State {
    /// The time at which each client's allowance is fully restored.
    clients: HashMap<String, Instant>,
    max_keys: usize,
    /// Randomly seeded, so that clients cannot make their keys collide.
    hashers: [RandomState; 2],
}

struct Decision {
    allowed: bool,
    remaining: u32,
    reset: Duration,
    retry_after: Duration,
}

impl RateLimit {
    /// Allows `limit` requests per `window` for each client.
    ///
    /// # Panics
    ///
    /// Panics when `limit` or `window` is zero.
    pub fn new(limit: u32, window: Duration) -> Self {
        assert!(limit > 0, "rate limit must allow at least one request");
        assert!(
            window >= Duration::from_nanos(u64::from(limit)),
            "rate limit window is too short"
        );
        Self {
            limit,
            window,
            key: Arc::new(client_ip),
            state: Arc::new(Mutex::new(State {
                clients: HashMap::new(),
                max_keys: DEFAULT_MAX_KEYS,
                hashers: Default::default(),
            })),
        }
    }

    /// Allows `limit` requests per second for each client.
    pub fn per_second(limit: u32) -> Self {
        Self::new(limit, Duration::from_secs(1))
    }

    /// Allows `limit` requests per minute for each client.
    pub fn per_minute(limit: u32) -> Self {
        Self::new(limit, Duration::from_secs(60))
    }

    /// Identifies clients with `key` instead of their IP address. Requests for
    /// which it returns `None` are not limited.
    #[must_use]
    pub fn key_by(
        mut self,
        key: impl Fn(&RequestContext) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.key = Arc::new(key);
        self
    }

    /// Bounds the number of clients tracked at once. Defaults to 100 000. When it
    /// is reached, the clients closest to a full allowance are forgotten.
    #[must_use]
    pub fn max_keys(self, max_keys: usize) -> Self {
        self.lock().max_keys = max_keys.max(1);
        self
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The generic cell rate algorithm: one timestamp per client.
    fn check(&self, key: String, now: Instant) -> Decision {
        let interval = self.window / self.limit;
        // The exact multiple avoids rounding errors from the division.
        let window = interval * self.limit;
        let mut state = self.lock();
        // Keys may come from headers, so their length is up to the client.
        let key = if key.len() > MAX_KEY_BYTES {
            let [first, second] = &state.hashers;
            format!(
                "#{:016x}{:016x}",
                first.hash_one(&key),
                second.hash_one(&key)
            )
        } else {
            key
        };

        let restored_at = state.clients.get(&key).copied().unwrap_or(now).max(now);
        let next = restored_at + interval;
        let used = next - now;
        if used > window {
            return Decision {
                allowed: false,
                remaining: 0,
                reset: restored_at - now,
                retry_after: used - window,
            };
        }

        if state.clients.len() >= state.max_keys && !state.clients.contains_key(&key) {
            state.evict(now);
        }
        state.clients.insert(key, next);
        let remaining = (window - used).as_nanos() / interval.as_nanos();
        Decision {
            allowed: true,
            remaining: u32::try_from(remaining).unwrap_or(u32::MAX),
            reset: used,
            retry_after: Duration::ZERO,
        }
    }
}

impl State {
    /// Frees room by dropping idle clients, and if that is not enough, the half
    /// with the most allowance left. Evicting in bulk keeps the cost amortized.
    fn evict(&mut self, now: Instant) {
        self.clients.retain(|_, restored_at| *restored_at > now);
        if self.clients.len() < self.max_keys {
            return;
        }
        let mut times: Vec<Instant> = self.clients.values().copied().collect();
        let middle = times.len() / 2;
        let (_, median, _) = times.select_nth_unstable(middle);
        let median = *median;
        let mut to_remove = times.len() - self.max_keys / 2;
        self.clients.retain(|_, restored_at| {
            let remove = to_remove > 0 && *restored_at <= median;
            if remove {
                to_remove -= 1;
            }
            !remove
        });
    }
}

fn client_ip(ctx: &RequestContext) -> Option<String> {
    Some(match ctx.remote_addr().map(|addr| addr.ip()) {
        Some(IpAddr::V4(ip)) => ip.to_string(),
        Some(IpAddr::V6(ip)) => match ip.to_ipv4_mapped() {
            Some(ip) => ip.to_string(),
            None => {
                let [a, b, c, d, ..] = ip.segments();
                format!("{}/64", Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0))
            }
        },
        // In-process requests have no peer; they share one allowance.
        None => "unknown".to_owned(),
    })
}

/// Whole seconds, rounded up.
fn seconds(duration: Duration) -> u64 {
    duration.as_secs() + u64::from(duration.subsec_nanos() > 0)
}

impl Middleware for RateLimit {
    fn handle<'a>(&'a self, ctx: RequestContext, next: Next) -> BoxFuture<'a, Response> {
        Box::pin(async move {
            let Some(key) = (self.key)(&ctx) else {
                return next.run(ctx).await;
            };
            let decision = self.check(key, Instant::now());

            let mut response = if decision.allowed {
                next.run(ctx).await
            } else {
                let mut response =
                    ForgeError::too_many_requests("Too many requests, try again later")
                        .into_response();
                response.headers_mut().insert(
                    header::RETRY_AFTER,
                    HeaderValue::from(seconds(decision.retry_after).max(1)),
                );
                response
            };

            let headers = response.headers_mut();
            // An inner, stricter limiter has already described itself.
            if !headers.contains_key("ratelimit-limit") {
                for (name, value) in [
                    ("ratelimit-limit", u64::from(self.limit)),
                    ("ratelimit-remaining", u64::from(decision.remaining)),
                    ("ratelimit-reset", seconds(decision.reset)),
                ] {
                    headers.insert(HeaderName::from_static(name), HeaderValue::from(value));
                }
            }
            response
        })
    }
}

impl fmt::Debug for RateLimit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RateLimit")
            .field("limit", &self.limit)
            .field("window", &self.window)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Endpoint, Pipeline};
    use rustgeek_core::{Body, RemoteAddr, Request, StatusCode};

    async fn send(limit: &RateLimit, address: &str) -> Response {
        let endpoint: Arc<dyn Endpoint> = Arc::new(|_ctx: RequestContext| {
            Box::pin(async { "ok".into_response() }) as BoxFuture<'static, Response>
        });
        let mut request = Request::new(Body::empty());
        request
            .extensions_mut()
            .insert(RemoteAddr(address.parse().unwrap()));
        Pipeline::new(vec![Arc::new(limit.clone()) as _], endpoint)
            .call(RequestContext::from_request(request))
            .await
    }

    #[tokio::test]
    async fn rejects_requests_over_the_limit_per_client() {
        let limit = RateLimit::per_minute(2);

        let first = send(&limit, "10.0.0.1:1000").await;
        assert_eq!(first.status(), StatusCode::OK);
        assert_eq!(first.headers()["ratelimit-limit"], "2");
        assert_eq!(first.headers()["ratelimit-remaining"], "1");
        assert_eq!(first.headers()["ratelimit-reset"], "30");

        // The port is not part of the client identity.
        assert_eq!(send(&limit, "10.0.0.1:2000").await.status(), StatusCode::OK);
        let rejected = send(&limit, "10.0.0.1:1000").await;
        assert_eq!(rejected.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(rejected.headers()["ratelimit-remaining"], "0");
        assert_eq!(rejected.headers()[header::RETRY_AFTER], "30");

        assert_eq!(send(&limit, "10.0.0.2:1000").await.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn groups_ipv6_clients_by_network() {
        let limit = RateLimit::per_minute(1);
        assert_eq!(
            send(&limit, "[2001:db8:1:2::1]:1").await.status(),
            StatusCode::OK
        );
        assert_eq!(
            send(&limit, "[2001:db8:1:2:ffff::9]:1").await.status(),
            StatusCode::TOO_MANY_REQUESTS
        );
        assert_eq!(
            send(&limit, "[2001:db8:1:3::1]:1").await.status(),
            StatusCode::OK
        );
    }

    #[test]
    fn restores_capacity_over_time() {
        let limit = RateLimit::new(3, Duration::from_secs(3));
        let start = Instant::now();
        for remaining in [2, 1, 0] {
            let decision = limit.check("a".into(), start);
            assert!(decision.allowed);
            assert_eq!(decision.remaining, remaining);
        }
        assert!(!limit.check("a".into(), start).allowed);

        let later = start + Duration::from_secs(1);
        assert!(limit.check("a".into(), later).allowed);
        assert!(!limit.check("a".into(), later).allowed);
    }

    #[test]
    fn bounds_the_number_of_tracked_clients() {
        let limit = RateLimit::per_minute(10).max_keys(4);
        let start = Instant::now();
        for client in 0..100 {
            limit.check(client.to_string(), start + Duration::from_millis(client));
            assert!(limit.lock().clients.len() <= 4);
        }
        // Identical timestamps must not defeat eviction.
        for client in 100..200 {
            limit.check(client.to_string(), start + Duration::from_secs(1));
            assert!(limit.lock().clients.len() <= 4);
        }
    }

    #[tokio::test]
    async fn supports_custom_keys() {
        let limit = RateLimit::per_minute(1).key_by(|ctx| ctx.header("x-user").map(str::to_owned));
        for _ in 0..3 {
            assert_eq!(send(&limit, "10.0.0.1:1").await.status(), StatusCode::OK);
        }
    }
}
