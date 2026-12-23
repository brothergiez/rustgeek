use forgeapi_context::RequestContext;
use forgeapi_core::{BoxFuture, ForgeError, IntoResponse, Method, Response, StatusCode, header};

use crate::{Middleware, Next};

/// Protects against cross-site request forgery by rejecting requests that a
/// browser sends on behalf of another site.
///
/// Requests that change nothing (`GET`, `HEAD`, `OPTIONS`, `TRACE`) pass, except
/// WebSocket handshakes. Others pass when:
///
/// - `Sec-Fetch-Site` says they come from the same origin, or from the user
///   directly, such as a bookmark;
/// - a browser without that header sends an `Origin` naming this host;
/// - they carry neither header, as with clients that are not browsers; or
/// - their `Origin` is [trusted](Self::trust_origin).
///
/// Anything else gets `403 Forbidden` with the `CROSS_ORIGIN_REQUEST` code.
///
/// Use it when browsers authenticate with cookies, client certificates or HTTP
/// authentication, which they attach by themselves. APIs that only read tokens
/// from `Authorization` are not exposed to forgery. It does not replace
/// [`Cors`](crate::Cors), which decides what other origins may read.
///
/// Behind a proxy that replaces the `Host` header, trust your public origin.
///
/// ```
/// use forgeapi_middleware::CrossOriginProtection;
///
/// let csrf = CrossOriginProtection::new().trust_origin("https://admin.example.com");
/// ```
#[derive(Debug, Clone, Default)]
pub struct CrossOriginProtection {
    trusted: Vec<String>,
}

impl CrossOriginProtection {
    /// Creates the middleware, trusting only the application's own origin.
    pub fn new() -> Self {
        Self::default()
    }

    /// Also accepts requests from pages of `origin`, such as
    /// `https://admin.example.com`.
    ///
    /// # Panics
    ///
    /// Panics unless `origin` is a scheme and a host, with an optional port.
    #[must_use]
    pub fn trust_origin(mut self, origin: &str) -> Self {
        let trimmed = origin.strip_suffix('/').unwrap_or(origin);
        let valid = trimmed
            .split_once("://")
            .is_some_and(|(scheme, authority)| {
                !scheme.is_empty() && !authority.is_empty() && !authority.contains(['/', '*', '?'])
            });
        assert!(valid, "`{origin}` is not an origin");
        self.trusted.push(trimmed.to_ascii_lowercase());
        self
    }

    fn allows(&self, ctx: &RequestContext) -> bool {
        let safe = matches!(
            *ctx.method(),
            Method::GET | Method::HEAD | Method::OPTIONS | Method::TRACE
        );
        // A handshake is a `GET`, yet opens a channel that acts for the user.
        let handshake =
            ctx.headers().contains_key(header::UPGRADE) || *ctx.method() == Method::CONNECT;
        if safe && !handshake {
            return true;
        }

        let origin = ctx.header("origin");
        let site = ctx.header("sec-fetch-site");
        if matches!(site, Some("same-origin" | "none")) {
            return true;
        }
        let trusted = origin.is_some_and(|origin| {
            self.trusted
                .iter()
                .any(|trusted| trusted.eq_ignore_ascii_case(origin))
        });
        if trusted {
            return true;
        }
        if site.is_some() {
            return false;
        }
        match origin {
            None => !ctx.headers().contains_key(header::ORIGIN),
            Some(origin) => names_host(origin, ctx),
        }
    }
}

/// Whether `origin` is the host the request was sent to.
fn names_host(origin: &str, ctx: &RequestContext) -> bool {
    let Some((scheme, authority)) = origin.split_once("://") else {
        // Including the opaque origin, `null`.
        return false;
    };
    let host = ctx
        .header("host")
        .or_else(|| ctx.uri().authority().map(|authority| authority.as_str()));
    let default_port = match scheme {
        "http" => ":80",
        "https" => ":443",
        _ => return false,
    };
    let without_port = |value: &str| {
        value
            .strip_suffix(default_port)
            .unwrap_or(value)
            .to_ascii_lowercase()
    };
    host.is_some_and(|host| without_port(host) == without_port(authority))
}

impl Middleware for CrossOriginProtection {
    fn handle<'a>(&'a self, ctx: RequestContext, next: Next) -> BoxFuture<'a, Response> {
        if self.allows(&ctx) {
            return Box::pin(next.run(ctx));
        }
        tracing::debug!(origin = ?ctx.header("origin"), "rejected a cross-origin request");
        let response = ForgeError::new(
            StatusCode::FORBIDDEN,
            "CROSS_ORIGIN_REQUEST",
            "Cross-origin requests are not allowed",
        )
        .into_response();
        Box::pin(std::future::ready(response))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forgeapi_core::{Body, Request};

    fn allowed(method: Method, headers: &[(&str, &str)]) -> bool {
        let mut request = Request::builder().method(method).uri("/");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let ctx = RequestContext::from_request(request.body(Body::empty()).unwrap());
        CrossOriginProtection::new()
            .trust_origin("https://admin.example.com/")
            .allows(&ctx)
    }

    const HOST: (&str, &str) = ("host", "api.example.com");

    #[test]
    fn lets_reads_and_non_browsers_through() {
        let cross = ("sec-fetch-site", "cross-site");
        assert!(allowed(Method::GET, &[HOST, cross]));
        assert!(allowed(Method::OPTIONS, &[HOST, cross]));
        assert!(allowed(Method::POST, &[HOST]));
        assert!(allowed(Method::DELETE, &[]));
    }

    #[test]
    fn follows_what_the_browser_says_about_the_site() {
        for site in ["same-origin", "none"] {
            assert!(allowed(Method::POST, &[HOST, ("sec-fetch-site", site)]));
        }
        for site in ["same-site", "cross-site"] {
            let site = ("sec-fetch-site", site);
            assert!(!allowed(Method::POST, &[HOST, site]));
            // Even when the origin looks right, as behind a rewriting proxy.
            let origin = ("origin", "https://api.example.com");
            assert!(!allowed(Method::POST, &[HOST, site, origin]));
            let trusted = ("origin", "https://ADMIN.example.com");
            assert!(allowed(Method::POST, &[HOST, site, trusted]));
        }
    }

    #[test]
    fn compares_the_origin_with_the_host() {
        for (origin, host, expected) in [
            ("https://api.example.com", "api.example.com", true),
            ("https://api.example.com", "API.example.com:443", true),
            ("http://localhost:3000", "localhost:3000", true),
            ("http://localhost:4000", "localhost:3000", false),
            ("https://evil.example", "api.example.com", false),
            (
                "https://api.example.com.evil.example",
                "api.example.com",
                false,
            ),
            ("https://admin.example.com", "api.example.com", true),
            ("null", "api.example.com", false),
        ] {
            let headers = [("origin", origin), ("host", host)];
            assert_eq!(allowed(Method::PUT, &headers), expected, "{origin} {host}");
        }
    }

    #[test]
    fn checks_websocket_handshakes() {
        let headers = [
            HOST,
            ("upgrade", "websocket"),
            ("origin", "https://evil.example"),
        ];
        assert!(!allowed(Method::GET, &headers));
    }
}
