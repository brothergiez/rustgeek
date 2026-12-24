//! Logging setup built on `tracing-subscriber`.
//!
//! ```no_run
//! use rustgeek::prelude::*;
//!
//! # fn main() -> GeekResult<()> {
//! let config = Config::load()?;
//! rustgeek::logging::init_from_config(&config)?;
//! # Ok(())
//! # }
//! ```

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use rustgeek_config::Config;
use rustgeek_core::{GeekError, GeekResult};
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields, FormattedFields};
use tracing_subscriber::registry::LookupSpan;

use crate::settings::{LogFormat, LoggingSettings};

/// Installs the global `tracing` subscriber described by `settings`.
///
/// The `RUST_LOG` environment variable takes precedence over
/// [`LoggingSettings::level`]. Fails when the filter is invalid or a global
/// subscriber is already installed.
pub fn init(settings: &LoggingSettings) -> GeekResult<()> {
    let filter = match std::env::var("RUST_LOG") {
        Ok(directives) if !directives.trim().is_empty() => filter(&directives)?,
        _ => filter(&settings.level)?,
    };
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    let result = match settings.format {
        LogFormat::Pretty => builder.event_format(Readable).try_init(),
        LogFormat::Compact => builder.compact().try_init(),
        LogFormat::Json => builder
            .json()
            .flatten_event(true)
            .with_current_span(true)
            .with_span_list(false)
            .try_init(),
    };
    result.map_err(|error| {
        GeekError::internal("failed to initialize logging")
            .with_code("LOGGING_ERROR")
            .with_source(error)
    })
}

/// Installs the global `tracing` subscriber described by the `[logging]` section
/// of `config`, using [`LoggingSettings`] defaults for missing values.
pub fn init_from_config(config: &Config) -> GeekResult<()> {
    let settings: LoggingSettings = config.get_or_default("logging")?;
    init(&settings)
}

fn filter(directives: &str) -> GeekResult<EnvFilter> {
    EnvFilter::try_new(directives).map_err(|error| {
        GeekError::internal("invalid log filter")
            .with_code("LOGGING_ERROR")
            .with_source(error)
    })
}

/// One line per event, without source paths or span dumps.
struct Readable;

impl<S, N> FormatEvent<S, N> for Readable
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let span = request_fields(ctx, event);

        write!(writer, "{} ", clock())?;
        write_level(&mut writer, event.metadata().level())?;

        if fields.message == "request completed" {
            write_request(&mut writer, &span, &fields)?;
        } else {
            write!(writer, "{}", fields.message)?;
            for (name, value) in &fields.rest {
                write!(writer, "  {name}={value}")?;
            }
            if let Some(method) = span.get("method") {
                write!(writer, "  {method}")?;
                if let Some(path) = span.get("path") {
                    write!(writer, " {path}")?;
                }
            }
        }
        if let Some(request_id) = span.get("request_id").filter(|id| *id != "-") {
            write!(writer, "  {request_id}")?;
        }
        writeln!(writer)
    }
}

fn write_request(writer: &mut Writer<'_>, span: &Fields, fields: &Fields) -> fmt::Result {
    let method = span.get("method").unwrap_or("-");
    let path = span.get("path").unwrap_or("-");
    write!(writer, "{method} {path}")?;
    if let Some(status) = fields.get("status") {
        write!(writer, "  {status}")?;
    }
    if let Some(error) = fields.get("error_code").filter(|code| *code != "-") {
        write!(writer, "  {error}")?;
    }
    if let Some(latency) = fields.get("latency_ms") {
        write!(writer, "  {latency}ms")?;
    }
    Ok(())
}

fn write_level(writer: &mut Writer<'_>, level: &tracing::Level) -> fmt::Result {
    let label = match *level {
        tracing::Level::ERROR => "ERROR",
        tracing::Level::WARN => "WARN ",
        tracing::Level::INFO => "INFO ",
        tracing::Level::DEBUG => "DEBUG",
        tracing::Level::TRACE => "TRACE",
    };
    if !writer.has_ansi_escapes() {
        return write!(writer, "{label}  ");
    }
    let color = match *level {
        tracing::Level::ERROR => "31",
        tracing::Level::WARN => "33",
        tracing::Level::INFO => "32",
        tracing::Level::DEBUG => "34",
        tracing::Level::TRACE => "35",
    };
    write!(writer, "\x1b[{color}m{label}\x1b[0m  ")
}

fn clock() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() % 86_400)
        .unwrap_or(0);
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3_600,
        (seconds % 3_600) / 60,
        seconds % 60
    )
}

fn request_fields<S, N>(ctx: &FmtContext<'_, S, N>, event: &Event<'_>) -> Fields
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    let mut fields = Fields::default();
    let Some(span) = event
        .parent()
        .and_then(|id| ctx.span(id))
        .or_else(|| ctx.lookup_current())
    else {
        return fields;
    };
    for span in span.scope() {
        if span.metadata().name() != "request" {
            continue;
        }
        let extensions = span.extensions();
        if let Some(formatted) = extensions.get::<FormattedFields<N>>() {
            // Span fields are stored with the subscriber's ANSI styling.
            // The parser reads plain `name=value` pairs.
            fields.absorb(&strip_ansi(&formatted.fields));
        }
    }
    fields
}

#[derive(Default)]
struct Fields {
    message: String,
    rest: Vec<(String, String)>,
}

impl Fields {
    fn get(&self, name: &str) -> Option<&str> {
        self.rest
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.as_str())
    }

    fn insert(&mut self, name: &str, value: String) {
        let value = unquote(&value);
        if name == "message" {
            self.message = value;
        } else if let Some((_, current)) = self.rest.iter_mut().find(|(field, _)| field == name) {
            *current = value;
        } else {
            self.rest.push((name.to_owned(), value));
        }
    }

    /// Reads `name=value` pairs from a formatted span.
    fn absorb(&mut self, formatted: &str) {
        let mut rest = formatted.trim();
        while !rest.is_empty() {
            let Some((name, after_name)) = rest.split_once('=') else {
                break;
            };
            let name = name.trim();
            let (value, next) = take_value(after_name.trim_start());
            self.insert(name, value.to_owned());
            rest = next.trim_start();
        }
    }
}

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.insert(field.name(), format!("{value:?}"));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.insert(field.name(), value.to_owned());
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.insert(field.name(), value.to_string());
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.insert(field.name(), value.to_string());
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.insert(field.name(), format_latency(value));
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.insert(field.name(), value.to_string());
    }
}

fn format_latency(value: f64) -> String {
    let mut text = format!("{value:.2}");
    while text.contains('.') && text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    text
}

fn strip_ansi(input: &str) -> String {
    let mut plain = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        plain.push(ch);
    }
    plain
}

fn unquote(value: &str) -> String {
    value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(value)
        .to_owned()
}

fn take_value(input: &str) -> (&str, &str) {
    if let Some(quoted) = input.strip_prefix('"')
        && let Some(end) = quoted.find('"')
    {
        return (&input[..=end + 1], &quoted[end + 1..]);
    }
    match input.find(' ') {
        Some(end) => (&input[..end], &input[end..]),
        None => (input, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Capture(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Capture {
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

    #[test]
    fn parses_filters() {
        assert!(filter("info,rustgeek=debug").is_ok());
        assert!(filter("info,[unterminated").is_err());
    }

    #[test]
    fn pretty_request_logs_fit_on_one_line() {
        let capture = Capture::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(capture.clone())
            .with_ansi(false)
            .event_format(Readable)
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);

        let span = tracing::info_span!(
            "request",
            method = "GET",
            path = "/docs",
            request_id = "req-1"
        );
        span.in_scope(|| {
            tracing::info!(
                status = 200,
                route = "/docs",
                latency_ms = 0.167127,
                remote_addr = "127.0.0.1:52364",
                error_code = "-",
                "request completed"
            );
        });

        let output = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
        assert_eq!(output.lines().count(), 1, "{output}");
        assert!(output.contains("INFO"), "{output}");
        assert!(output.contains("GET /docs"), "{output}");
        assert!(output.contains("200"), "{output}");
        assert!(output.contains("0.17ms"), "{output}");
        assert!(output.contains("req-1"), "{output}");
        assert!(!output.contains("latency_ms"), "{output}");
        assert!(!output.contains(" at "), "{output}");
    }

    #[test]
    fn pretty_request_logs_read_display_span_fields() {
        let capture = Capture::default();
        let subscriber = tracing_subscriber::fmt()
            .with_env_filter(filter("info").unwrap())
            .with_writer(capture.clone())
            .with_ansi(false)
            .event_format(Readable)
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);

        let span = tracing::info_span!(
            "request",
            method = %"GET",
            path = %"/health",
            request_id = %"req-1",
            trace_id = tracing::field::Empty,
        );
        span.in_scope(|| {
            tracing::info!(
                status = 200,
                route = "/health",
                latency_ms = 0.17,
                remote_addr = %"127.0.0.1:52364",
                error_code = "-",
                "request completed"
            );
        });

        let output = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
        assert!(output.contains("GET /health"), "{output}");
        assert!(output.contains("req-1"), "{output}");
        assert!(!output.contains("- -"), "{output}");
    }

    #[tokio::test]
    async fn pretty_logger_middleware_prints_method_and_path() {
        use std::sync::Arc;

        use rustgeek_core::{Body, IntoResponse, Request};
        use rustgeek_middleware::{Endpoint, Logger, Pipeline, RequestIdMiddleware};

        let capture = Capture::default();
        let subscriber = tracing_subscriber::fmt()
            .with_env_filter(filter("info").unwrap())
            .with_writer(capture.clone())
            .with_ansi(true)
            .event_format(Readable)
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);

        let endpoint: Arc<dyn rustgeek_middleware::Endpoint> =
            Arc::new(|_ctx: rustgeek_context::RequestContext| {
                Box::pin(async { "ok".into_response() })
                    as rustgeek_core::BoxFuture<'static, rustgeek_core::Response>
            });
        let pipeline = Pipeline::new(
            vec![
                Arc::new(RequestIdMiddleware::new()) as _,
                Arc::new(Logger::new()) as _,
            ],
            endpoint,
        );
        let request = Request::builder()
            .uri("/health")
            .body(Body::empty())
            .unwrap();
        pipeline
            .call(rustgeek_context::RequestContext::from_request(request))
            .await;

        let output = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
        assert!(output.contains("GET /health"), "{output}");
        assert!(output.contains("200"), "{output}");
        assert!(!output.contains("- -"), "{output}");
    }

    #[test]
    fn reads_span_fields_written_with_ansi_colors() {
        let mut fields = Fields::default();
        fields.absorb(&strip_ansi(
            "\u{1b}[3mmethod\u{1b}[0m\u{1b}[2m=\u{1b}[0mGET \u{1b}[3mpath\u{1b}[0m\u{1b}[2m=\u{1b}[0m/health \u{1b}[3mrequest_id\u{1b}[0m\u{1b}[2m=\u{1b}[0mreq-1",
        ));
        assert_eq!(fields.get("method"), Some("GET"));
        assert_eq!(fields.get("path"), Some("/health"));
        assert_eq!(fields.get("request_id"), Some("req-1"));
    }

    #[test]
    fn installs_a_single_global_subscriber() {
        let settings = LoggingSettings::default();
        let first = init(&settings);
        assert!(first.is_ok() || std::env::var("RUST_LOG").is_ok());
        assert!(init(&settings).is_err());
    }
}
