use std::time::Instant;

use forgeapi_context::RequestContext;
use forgeapi_core::{BoxFuture, ErrorInfo, MatchedRoute, Response};
use tracing::{Instrument, Level};

use crate::{Middleware, Next};

/// Structured request logging with [`tracing`].
///
/// Every request runs inside a `request` span carrying `method`, `path` and
/// `request_id`, so log events emitted by handlers inherit those fields. When the
/// response is ready, a `request completed` event is emitted with:
///
/// | Field | Description |
/// |---|---|
/// | `status` | HTTP status code |
/// | `route` | matched route pattern, or `-` |
/// | `latency_ms` | time spent in the inner layers, in milliseconds |
/// | `remote_addr` | peer address, or `-` |
/// | `error_code` | the `ForgeError` code for error responses, or `-` |
///
/// The event level follows the status: `ERROR` for `5xx`, `WARN` for `4xx` and
/// `INFO` otherwise. Register [`RequestIdMiddleware`](crate::RequestIdMiddleware)
/// before the logger to include request ids.
#[derive(Debug, Clone, Default)]
pub struct Logger {
    skip_paths: Vec<String>,
}

impl Logger {
    /// Creates a logger that logs every request.
    pub fn new() -> Self {
        Self::default()
    }

    /// Does not log requests whose path is exactly `path`, such as health checks.
    #[must_use]
    pub fn skip_path(mut self, path: impl Into<String>) -> Self {
        self.skip_paths.push(path.into());
        self
    }
}

macro_rules! completed {
    ($level:expr, $status:expr, $route:expr, $latency:expr, $remote:expr, $error:expr) => {
        tracing::event!(
            $level,
            status = $status,
            route = $route,
            latency_ms = $latency,
            remote_addr = %$remote,
            error_code = $error,
            "request completed"
        )
    };
}

impl Middleware for Logger {
    fn handle<'a>(&'a self, ctx: RequestContext, next: Next) -> BoxFuture<'a, Response> {
        if self.skip_paths.iter().any(|path| path == ctx.path()) {
            return Box::pin(next.run(ctx));
        }

        let started = Instant::now();
        let request_id = ctx
            .request_id()
            .map_or_else(|| "-".to_owned(), ToString::to_string);
        let remote = ctx
            .remote_addr()
            .map_or_else(|| "-".to_owned(), |addr| addr.to_string());
        let span = tracing::info_span!(
            "request",
            method = %ctx.method(),
            path = %ctx.path(),
            request_id = %request_id,
        );

        Box::pin(async move {
            let response = next.run(ctx).instrument(span.clone()).await;

            let latency_ms = started.elapsed().as_secs_f64() * 1000.0;
            let status = response.status().as_u16();
            let route = response
                .extensions()
                .get::<MatchedRoute>()
                .map_or("-", MatchedRoute::as_str);
            let error = response
                .extensions()
                .get::<ErrorInfo>()
                .map_or("-", |info| info.code.as_str());

            span.in_scope(|| match status {
                500.. => completed!(Level::ERROR, status, route, latency_ms, remote, error),
                400..=499 => completed!(Level::WARN, status, route, latency_ms, remote, error),
                _ => completed!(Level::INFO, status, route, latency_ms, remote, error),
            });

            response
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Endpoint, Pipeline, RequestIdMiddleware};
    use forgeapi_core::{Body, ForgeError, IntoResponse, Request};
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Capture(Arc<Mutex<Vec<u8>>>);

    impl Write for Capture {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Capture {
        type Writer = Capture;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    async fn run(logger: Logger, path: &str) -> String {
        let capture = Capture::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(capture.clone())
            .with_ansi(false)
            .with_max_level(Level::TRACE)
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);

        let endpoint: Arc<dyn Endpoint> = Arc::new(|ctx: RequestContext| {
            let response = if ctx.path() == "/missing" {
                ForgeError::not_found("nothing here").into_response()
            } else {
                tracing::info!("inside handler");
                "ok".into_response()
            };
            Box::pin(async move { response }) as BoxFuture<'static, Response>
        });
        let pipeline = Pipeline::new(
            vec![
                Arc::new(RequestIdMiddleware::new()) as _,
                Arc::new(logger) as _,
            ],
            endpoint,
        );
        let request = Request::builder()
            .uri(path)
            .header("x-request-id", "req-1")
            .body(Body::empty())
            .unwrap();
        pipeline.call(RequestContext::from_request(request)).await;

        String::from_utf8(capture.0.lock().unwrap().clone()).unwrap()
    }

    #[tokio::test]
    async fn logs_successful_requests_with_context() {
        let output = run(Logger::new(), "/users").await;
        assert!(output.contains("INFO"), "{output}");
        assert!(output.contains("request completed"), "{output}");
        assert!(output.contains("status=200"), "{output}");
        assert!(output.contains("request_id=req-1"), "{output}");
        assert!(output.contains("path=/users"), "{output}");
        assert!(output.contains("inside handler"), "{output}");
    }

    #[tokio::test]
    async fn logs_client_errors_as_warnings_with_error_codes() {
        let output = run(Logger::new(), "/missing").await;
        assert!(output.contains("WARN"), "{output}");
        assert!(output.contains("status=404"), "{output}");
        assert!(output.contains("error_code=\"NOT_FOUND\""), "{output}");
    }

    #[tokio::test]
    async fn skips_configured_paths() {
        let output = run(Logger::new().skip_path("/health"), "/health").await;
        assert!(!output.contains("request completed"), "{output}");
    }
}
