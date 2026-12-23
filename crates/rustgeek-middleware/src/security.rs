use std::time::Duration;

use rustgeek_context::RequestContext;
use rustgeek_core::{BoxFuture, HeaderName, HeaderValue, Response, header};

use crate::{Middleware, Next};

/// Adds secure default response headers suited to JSON APIs.
///
/// | Header | Default value |
/// |---|---|
/// | `x-content-type-options` | `nosniff` |
/// | `x-frame-options` | `DENY` |
/// | `referrer-policy` | `no-referrer` |
/// | `content-security-policy` | `default-src 'none'; frame-ancestors 'none'` |
/// | `cross-origin-opener-policy` | `same-origin` |
/// | `cross-origin-resource-policy` | `same-origin` |
///
/// Headers already set by a handler are left untouched. `Strict-Transport-Security`
/// is opt-in through [`SecurityHeaders::hsts`] because it must only be sent over
/// HTTPS.
#[derive(Debug, Clone)]
pub struct SecurityHeaders {
    headers: Vec<(HeaderName, HeaderValue)>,
}

impl Default for SecurityHeaders {
    fn default() -> Self {
        Self {
            headers: vec![
                (
                    header::X_CONTENT_TYPE_OPTIONS,
                    HeaderValue::from_static("nosniff"),
                ),
                (header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY")),
                (
                    header::REFERRER_POLICY,
                    HeaderValue::from_static("no-referrer"),
                ),
                (
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"),
                ),
                (
                    HeaderName::from_static("cross-origin-opener-policy"),
                    HeaderValue::from_static("same-origin"),
                ),
                (
                    HeaderName::from_static("cross-origin-resource-policy"),
                    HeaderValue::from_static("same-origin"),
                ),
            ],
        }
    }
}

impl SecurityHeaders {
    /// Creates the middleware with the default headers.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets or replaces a header.
    #[must_use]
    pub fn header(mut self, name: HeaderName, value: HeaderValue) -> Self {
        self.headers.retain(|(existing, _)| *existing != name);
        self.headers.push((name, value));
        self
    }

    /// Removes a default header.
    #[must_use]
    pub fn without(mut self, name: &HeaderName) -> Self {
        self.headers.retain(|(existing, _)| existing != name);
        self
    }

    /// Enables `Strict-Transport-Security` with the given max age, including
    /// subdomains. Only enable this for services served exclusively over HTTPS.
    #[must_use]
    pub fn hsts(self, max_age: Duration) -> Self {
        let value = format!("max-age={}; includeSubDomains", max_age.as_secs());
        match HeaderValue::from_str(&value) {
            Ok(value) => self.header(header::STRICT_TRANSPORT_SECURITY, value),
            Err(_) => self,
        }
    }
}

impl Middleware for SecurityHeaders {
    fn handle<'a>(&'a self, ctx: RequestContext, next: Next) -> BoxFuture<'a, Response> {
        Box::pin(async move {
            let mut response = next.run(ctx).await;
            let headers = response.headers_mut();
            for (name, value) in &self.headers {
                if !headers.contains_key(name) {
                    headers.insert(name.clone(), value.clone());
                }
            }
            response
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Endpoint, Pipeline};
    use rustgeek_core::{Body, HeaderMap, IntoResponse, Request};
    use std::sync::Arc;

    async fn headers_for(middleware: SecurityHeaders) -> HeaderMap {
        let endpoint: Arc<dyn Endpoint> = Arc::new(|_ctx: RequestContext| {
            let mut headers = HeaderMap::new();
            headers.insert(
                header::X_FRAME_OPTIONS,
                HeaderValue::from_static("SAMEORIGIN"),
            );
            Box::pin(async move { (headers, "ok").into_response() }) as BoxFuture<'static, Response>
        });
        let pipeline = Pipeline::new(vec![Arc::new(middleware) as _], endpoint);
        let ctx = RequestContext::from_request(Request::new(Body::empty()));
        pipeline.call(ctx).await.headers().clone()
    }

    #[tokio::test]
    async fn adds_defaults_without_overriding_handlers() {
        let headers = headers_for(SecurityHeaders::new()).await;
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(headers[header::X_FRAME_OPTIONS], "SAMEORIGIN");
        assert!(!headers.contains_key(header::STRICT_TRANSPORT_SECURITY));
    }

    #[tokio::test]
    async fn supports_customization() {
        let middleware = SecurityHeaders::new()
            .without(&header::CONTENT_SECURITY_POLICY)
            .hsts(Duration::from_secs(31_536_000));
        let headers = headers_for(middleware).await;
        assert!(!headers.contains_key(header::CONTENT_SECURITY_POLICY));
        assert_eq!(
            headers[header::STRICT_TRANSPORT_SECURITY],
            "max-age=31536000; includeSubDomains"
        );
    }
}
