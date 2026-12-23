use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use forgeapi_context::RequestContext;
use forgeapi_core::{BoxFuture, ErrorInfo, MatchedRoute, Method, Response};

use crate::{Middleware, Next};

/// Upper bounds of the duration histogram, in seconds.
const BUCKETS: [f64; 12] = [
    0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
];

/// Distinct error codes counted separately; later ones are counted as `OTHER`.
const MAX_ERROR_CODES: usize = 100;

/// Request metrics, exported in the Prometheus text format.
///
/// Register it as the first middleware so that it measures every request, and
/// serve [`Metrics::render`] to Prometheus. Clones share the same numbers.
///
/// | Metric | Labels | Type |
/// |---|---|---|
/// | `http_requests_total` | `method`, `route`, `status` | counter |
/// | `http_request_duration_seconds` | `method`, `route` | histogram |
/// | `http_errors_total` | `code` | counter |
/// | `http_requests_in_flight` | | gauge |
/// | `http_requests_aborted_total` | | counter |
///
/// `route` is the matched route pattern, such as `/users/{id}`, or `unmatched`,
/// so clients cannot create new series by requesting new paths. Durations end
/// when the response headers are ready, so they exclude streamed bodies.
/// Aborted requests are those dropped before a response, for example because
/// the client disconnected.
///
/// ```
/// use forgeapi_middleware::Metrics;
///
/// let metrics = Metrics::new().gauge("jobs_queued", "Jobs waiting to run.", || 0.0);
/// assert!(metrics.render().contains("jobs_queued 0"));
/// ```
#[derive(Clone, Default)]
pub struct Metrics {
    state: Arc<Mutex<State>>,
    custom: Vec<Custom>,
}

#[derive(Default)]
struct State {
    requests: BTreeMap<(&'static str, Arc<str>), Series>,
    errors: BTreeMap<String, u64>,
    in_flight: u64,
    aborted: u64,
}

#[derive(Default)]
struct Series {
    statuses: BTreeMap<u16, u64>,
    buckets: [u64; BUCKETS.len()],
    count: u64,
    seconds: f64,
}

#[derive(Clone)]
struct Custom {
    name: String,
    help: String,
    kind: &'static str,
    value: Arc<dyn Fn() -> f64 + Send + Sync>,
}

impl Metrics {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Exports a value that can go up and down, read on every render.
    ///
    /// # Panics
    ///
    /// Panics when `name` is not a valid metric name or is already in use.
    #[must_use]
    pub fn gauge(
        self,
        name: impl Into<String>,
        help: impl Into<String>,
        value: impl Fn() -> f64 + Send + Sync + 'static,
    ) -> Self {
        self.custom(name.into(), help.into(), "gauge", Arc::new(value))
    }

    /// Exports a value that only increases, read on every render.
    ///
    /// # Panics
    ///
    /// Panics when `name` is not a valid metric name or is already in use.
    #[must_use]
    pub fn counter(
        self,
        name: impl Into<String>,
        help: impl Into<String>,
        value: impl Fn() -> f64 + Send + Sync + 'static,
    ) -> Self {
        self.custom(name.into(), help.into(), "counter", Arc::new(value))
    }

    fn custom(
        mut self,
        name: String,
        help: String,
        kind: &'static str,
        value: Arc<dyn Fn() -> f64 + Send + Sync>,
    ) -> Self {
        let valid = name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
            && name.starts_with(|c: char| !c.is_ascii_digit());
        assert!(valid, "invalid metric name `{name}`");
        assert!(
            !name.starts_with("http_") && self.custom.iter().all(|metric| metric.name != name),
            "metric `{name}` is already in use"
        );
        self.custom.push(Custom {
            name,
            help,
            kind,
            value,
        });
        self
    }

    /// The current values in the Prometheus text exposition format, version 0.0.4.
    pub fn render(&self) -> String {
        let mut out = String::new();
        // Writing to a `String` cannot fail.
        let _ = self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) -> fmt::Result {
        {
            let state = self.lock();

            header(out, "http_requests_total", "Completed requests.", "counter")?;
            for ((method, route), series) in &state.requests {
                let route = escape(route);
                for (status, count) in &series.statuses {
                    writeln!(
                        out,
                        "http_requests_total{{method=\"{method}\",route=\"{route}\",status=\"{status}\"}} {count}"
                    )?;
                }
            }

            let name = "http_request_duration_seconds";
            header(out, name, "Time to produce a response.", "histogram")?;
            for ((method, route), series) in &state.requests {
                let labels = format!("method=\"{method}\",route=\"{}\"", escape(route));
                for (bound, count) in BUCKETS.iter().zip(series.buckets) {
                    writeln!(out, "{name}_bucket{{{labels},le=\"{bound}\"}} {count}")?;
                }
                writeln!(
                    out,
                    "{name}_bucket{{{labels},le=\"+Inf\"}} {}",
                    series.count
                )?;
                writeln!(out, "{name}_sum{{{labels}}} {}", series.seconds)?;
                writeln!(out, "{name}_count{{{labels}}} {}", series.count)?;
            }

            header(
                out,
                "http_errors_total",
                "Error responses by code.",
                "counter",
            )?;
            for (code, count) in &state.errors {
                writeln!(
                    out,
                    "http_errors_total{{code=\"{}\"}} {count}",
                    escape(code)
                )?;
            }

            let name = "http_requests_in_flight";
            header(out, name, "Requests being processed.", "gauge")?;
            writeln!(out, "{name} {}", state.in_flight)?;

            let name = "http_requests_aborted_total";
            header(out, name, "Requests dropped before a response.", "counter")?;
            writeln!(out, "{name} {}", state.aborted)?;
        }

        // Outside the lock: a collector may be slow.
        for metric in &self.custom {
            header(out, &metric.name, &metric.help, metric.kind)?;
            writeln!(out, "{} {}", metric.name, (metric.value)())?;
        }
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn record(&self, method: &'static str, response: &Response, elapsed: Duration) {
        let route = response
            .extensions()
            .get::<MatchedRoute>()
            .map_or_else(|| Arc::from("unmatched"), |route| Arc::clone(&route.0));
        let seconds = elapsed.as_secs_f64();

        let mut state = self.lock();
        let series = state.requests.entry((method, route)).or_default();
        *series
            .statuses
            .entry(response.status().as_u16())
            .or_default() += 1;
        series.count += 1;
        series.seconds += seconds;
        for (bound, count) in BUCKETS.iter().zip(&mut series.buckets) {
            *count += u64::from(seconds <= *bound);
        }

        if let Some(error) = response.extensions().get::<ErrorInfo>() {
            let known = state.errors.contains_key(&error.code);
            let code = if known || state.errors.len() < MAX_ERROR_CODES {
                error.code.as_str()
            } else {
                "OTHER"
            };
            *state.errors.entry(code.to_owned()).or_default() += 1;
        }
    }
}

impl fmt::Debug for Metrics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Metrics").finish_non_exhaustive()
    }
}

fn header(out: &mut String, name: &str, help: &str, kind: &str) -> fmt::Result {
    let help = help.replace('\\', "\\\\").replace('\n', "\\n");
    writeln!(out, "# HELP {name} {help}\n# TYPE {name} {kind}")
}

fn escape(label: &str) -> String {
    label
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

/// Clients choose the method, so unknown ones share a label.
fn method_label(method: &Method) -> &'static str {
    match method.as_str() {
        "GET" => "GET",
        "HEAD" => "HEAD",
        "POST" => "POST",
        "PUT" => "PUT",
        "PATCH" => "PATCH",
        "DELETE" => "DELETE",
        "OPTIONS" => "OPTIONS",
        "CONNECT" => "CONNECT",
        "TRACE" => "TRACE",
        _ => "OTHER",
    }
}

/// Keeps the in-flight gauge right even when the request future is dropped.
struct InFlight {
    metrics: Metrics,
    completed: bool,
}

impl InFlight {
    fn start(metrics: &Metrics) -> Self {
        metrics.lock().in_flight += 1;
        Self {
            metrics: metrics.clone(),
            completed: false,
        }
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        let mut state = self.metrics.lock();
        state.in_flight -= 1;
        state.aborted += u64::from(!self.completed);
    }
}

impl Middleware for Metrics {
    fn handle<'a>(&'a self, ctx: RequestContext, next: Next) -> BoxFuture<'a, Response> {
        let method = method_label(ctx.method());
        Box::pin(async move {
            let mut in_flight = InFlight::start(self);
            let started = Instant::now();
            let response = next.run(ctx).await;
            self.record(method, &response, started.elapsed());
            in_flight.completed = true;
            response
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Endpoint, Pipeline};
    use forgeapi_core::{Body, ForgeError, IntoResponse, Request};

    fn pipeline(metrics: &Metrics) -> Pipeline {
        let endpoint: Arc<dyn Endpoint> = Arc::new(|ctx: RequestContext| {
            Box::pin(async move {
                match ctx.path() {
                    "/hang" => std::future::pending().await,
                    "/missing" => ForgeError::not_found("nothing here").into_response(),
                    path => {
                        let route = MatchedRoute(Arc::from("/users/{id}"));
                        let mut response = path.to_owned().into_response();
                        response.extensions_mut().insert(route);
                        response
                    }
                }
            }) as BoxFuture<'static, Response>
        });
        Pipeline::new(vec![Arc::new(metrics.clone()) as _], endpoint)
    }

    fn context(method: &str, path: &str) -> RequestContext {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .body(Body::empty())
            .unwrap();
        RequestContext::from_request(request)
    }

    #[tokio::test]
    async fn counts_requests_by_route_and_status() {
        let metrics = Metrics::new();
        let pipeline = pipeline(&metrics);
        pipeline.call(context("GET", "/users/1")).await;
        pipeline.call(context("GET", "/users/2")).await;
        pipeline.call(context("BREW", "/missing")).await;

        let output = metrics.render();
        for line in [
            r#"http_requests_total{method="GET",route="/users/{id}",status="200"} 2"#,
            r#"http_requests_total{method="OTHER",route="unmatched",status="404"} 1"#,
            r#"http_request_duration_seconds_bucket{method="GET",route="/users/{id}",le="+Inf"} 2"#,
            r#"http_request_duration_seconds_bucket{method="GET",route="/users/{id}",le="10"} 2"#,
            r#"http_request_duration_seconds_count{method="GET",route="/users/{id}"} 2"#,
            r#"http_errors_total{code="NOT_FOUND"} 1"#,
            "http_requests_in_flight 0",
            "http_requests_aborted_total 0",
        ] {
            assert!(output.contains(line), "missing {line}\n{output}");
        }
    }

    #[tokio::test]
    async fn counts_dropped_requests() {
        let metrics = Metrics::new();
        let pipeline = pipeline(&metrics);
        let call = pipeline.call(context("GET", "/hang"));
        let result = tokio::time::timeout(Duration::from_millis(20), call).await;
        assert!(result.is_err());

        let output = metrics.render();
        assert!(output.contains("http_requests_in_flight 0"), "{output}");
        assert!(output.contains("http_requests_aborted_total 1"), "{output}");
    }

    #[test]
    fn renders_custom_metrics() {
        let metrics = Metrics::new()
            .gauge("queue_size", "Jobs\nwaiting.", || 3.0)
            .counter("jobs_total", "Jobs run.", || 7.0);
        let output = metrics.render();
        assert!(output.contains("# HELP queue_size Jobs\\nwaiting.\n# TYPE queue_size gauge"));
        assert!(output.contains("queue_size 3\n"));
        assert!(output.contains("# TYPE jobs_total counter\njobs_total 7\n"));
    }

    #[test]
    #[should_panic(expected = "invalid metric name")]
    fn rejects_invalid_names() {
        let _ = Metrics::new().gauge("queue size", "", || 0.0);
    }

    #[test]
    #[should_panic(expected = "already in use")]
    fn rejects_duplicate_names() {
        let _ = Metrics::new()
            .gauge("a", "", || 0.0)
            .counter("a", "", || 0.0);
    }
}
