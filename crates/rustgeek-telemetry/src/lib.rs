//! OTLP metric export for RustGeek.
//!
//! [`OtlpExporter`] sends the Prometheus text from the metrics registry to an
//! OTLP HTTP collector. Datadog and New Relic accept that payload.

use std::collections::BTreeMap;
use std::fmt;

use rustgeek_core::BoxError;
use rustgeek_error::GeekError;

/// One metric sample ready to export.
#[derive(Debug, Clone, PartialEq)]
pub struct MetricPoint {
    /// Metric name.
    pub name: String,
    /// Sample value.
    pub value: f64,
    /// `counter` or `gauge`.
    pub kind: MetricKind,
    /// Label pairs.
    pub labels: Vec<(String, String)>,
}

/// How a sample should be aggregated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricKind {
    /// A value that only increases.
    Counter,
    /// A value that can go up and down.
    Gauge,
}

/// Telemetry export failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum TelemetryError {
    /// The collector could not be reached or rejected the payload.
    Backend(BoxError),
    /// A setting or metric text is not usable.
    Invalid(String),
}

impl TelemetryError {
    fn backend(error: impl Into<BoxError>) -> Self {
        Self::Backend(error.into())
    }

    fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }
}

impl fmt::Display for TelemetryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Backend(error) => write!(f, "telemetry export failed: {error}"),
            Self::Invalid(message) => write!(f, "invalid telemetry request: {message}"),
        }
    }
}

impl std::error::Error for TelemetryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Backend(error) => Some(&**error),
            Self::Invalid(_) => None,
        }
    }
}

impl From<TelemetryError> for GeekError {
    fn from(error: TelemetryError) -> Self {
        match error {
            TelemetryError::Invalid(_) => GeekError::bad_request("Invalid telemetry"),
            TelemetryError::Backend(error) => {
                GeekError::internal("telemetry export failed").with_source(error)
            }
        }
    }
}

/// Posts OTLP metrics to a collector.
#[derive(Clone)]
pub struct OtlpExporter {
    http: reqwest::Client,
    endpoint: String,
    header: Option<(String, String)>,
}

impl fmt::Debug for OtlpExporter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OtlpExporter")
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

impl OtlpExporter {
    /// Sends to `endpoint`, adding `header: value` when both are set.
    ///
    /// `endpoint` may be the collector root or the full `/v1/metrics` URL.
    pub fn new(
        endpoint: impl Into<String>,
        header: impl Into<String>,
        value: impl Into<String>,
    ) -> Result<Self, TelemetryError> {
        let endpoint = metrics_url(&endpoint.into())?;
        let header = header.into();
        let value = value.into();
        let http = reqwest::Client::builder()
            .build()
            .map_err(TelemetryError::backend)?;
        let header = if header.trim().is_empty() {
            None
        } else {
            Some((header, value))
        };
        Ok(Self {
            http,
            endpoint,
            header,
        })
    }

    /// Datadog OTLP intake. Pass a site-specific host when the account is not
    /// on `datadoghq.com`.
    pub fn datadog(api_key: impl Into<String>) -> Result<Self, TelemetryError> {
        let api_key = api_key.into();
        if api_key.trim().is_empty() {
            return Err(TelemetryError::invalid("api key must not be empty"));
        }
        Self::new("https://otlp.datadoghq.com", "DD-API-KEY", api_key)
    }

    /// New Relic OTLP intake for the US endpoint.
    pub fn new_relic(license_key: impl Into<String>) -> Result<Self, TelemetryError> {
        let license_key = license_key.into();
        if license_key.trim().is_empty() {
            return Err(TelemetryError::invalid("license key must not be empty"));
        }
        Self::new("https://otlp.nr-data.net", "api-key", license_key)
    }

    /// Exports Prometheus text for `service`.
    pub async fn export(&self, service: &str, prometheus: &str) -> Result<(), TelemetryError> {
        if service.trim().is_empty() {
            return Err(TelemetryError::invalid("service must not be empty"));
        }
        let points = parse_prometheus(prometheus)?;
        let payload = otlp_payload(service, &points);
        let mut request = self.http.post(&self.endpoint).json(&payload);
        if let Some((name, value)) = &self.header {
            request = request.header(name, value);
        }
        let response = request.send().await.map_err(TelemetryError::backend)?;
        if !response.status().is_success() {
            return Err(TelemetryError::backend(format!(
                "collector returned {}",
                response.status()
            )));
        }
        Ok(())
    }
}

/// Reads Prometheus text exposition into metric points.
pub fn parse_prometheus(text: &str) -> Result<Vec<MetricPoint>, TelemetryError> {
    let mut kinds = BTreeMap::new();
    let mut points = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("# TYPE ") {
            let mut parts = rest.split_whitespace();
            if let (Some(name), Some(kind)) = (parts.next(), parts.next()) {
                kinds.insert(name.to_owned(), kind.to_owned());
            }
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let (series, value) = split_sample(line)?;
        let (name, labels) = split_series(series)?;
        let kind = match kinds.get(&name).map(String::as_str) {
            Some("counter") => MetricKind::Counter,
            _ if name.ends_with("_total") || name.ends_with("_count") || name.ends_with("_sum") => {
                MetricKind::Counter
            }
            _ => MetricKind::Gauge,
        };
        points.push(MetricPoint {
            name,
            value,
            kind,
            labels,
        });
    }
    Ok(points)
}

fn metrics_url(endpoint: &str) -> Result<String, TelemetryError> {
    let endpoint = endpoint.trim().trim_end_matches('/');
    if endpoint.is_empty() {
        return Err(TelemetryError::invalid("endpoint must not be empty"));
    }
    if endpoint.ends_with("/v1/metrics") {
        Ok(endpoint.to_owned())
    } else {
        Ok(format!("{endpoint}/v1/metrics"))
    }
}

fn split_sample(line: &str) -> Result<(&str, f64), TelemetryError> {
    let (series, value) = line
        .rsplit_once(' ')
        .ok_or_else(|| TelemetryError::invalid("metric sample is missing a value"))?;
    let value = value
        .parse::<f64>()
        .map_err(|_| TelemetryError::invalid("metric sample value is not a number"))?;
    Ok((series, value))
}

fn split_series(series: &str) -> Result<(String, Vec<(String, String)>), TelemetryError> {
    let Some((name, rest)) = series.split_once('{') else {
        return Ok((series.to_owned(), Vec::new()));
    };
    let labels = rest
        .strip_suffix('}')
        .ok_or_else(|| TelemetryError::invalid("metric labels are not closed"))?;
    let mut pairs = Vec::new();
    if !labels.is_empty() {
        for part in labels.split(',') {
            let Some((key, value)) = part.split_once('=') else {
                return Err(TelemetryError::invalid("metric label is missing a value"));
            };
            let value = value.trim().trim_matches('"').to_owned();
            pairs.push((key.trim().to_owned(), value));
        }
    }
    Ok((name.to_owned(), pairs))
}

fn otlp_payload(service: &str, points: &[MetricPoint]) -> serde_json::Value {
    let now = chrono::Utc::now()
        .timestamp_nanos_opt()
        .unwrap_or(0)
        .to_string();
    let mut grouped: BTreeMap<&str, Vec<&MetricPoint>> = BTreeMap::new();
    for point in points {
        grouped.entry(point.name.as_str()).or_default().push(point);
    }
    let metrics: Vec<serde_json::Value> = grouped
        .into_iter()
        .map(|(name, samples)| {
            let kind = samples[0].kind;
            let data_points: Vec<serde_json::Value> = samples
                .iter()
                .map(|sample| {
                    let attributes: Vec<serde_json::Value> = sample
                        .labels
                        .iter()
                        .map(|(key, value)| {
                            serde_json::json!({
                                "key": key,
                                "value": { "stringValue": value }
                            })
                        })
                        .collect();
                    serde_json::json!({
                        "asDouble": sample.value,
                        "timeUnixNano": now,
                        "attributes": attributes
                    })
                })
                .collect();
            match kind {
                MetricKind::Counter => serde_json::json!({
                    "name": name,
                    "sum": {
                        "dataPoints": data_points,
                        "aggregationTemporality": 2,
                        "isMonotonic": true
                    }
                }),
                MetricKind::Gauge => serde_json::json!({
                    "name": name,
                    "gauge": { "dataPoints": data_points }
                }),
            }
        })
        .collect();
    serde_json::json!({
        "resourceMetrics": [{
            "resource": {
                "attributes": [{
                    "key": "service.name",
                    "value": { "stringValue": service }
                }]
            },
            "scopeMetrics": [{
                "scope": { "name": "rustgeek" },
                "metrics": metrics
            }]
        }]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_prometheus_samples() {
        let text = "\
# TYPE jobs_queued gauge
jobs_queued 2
# TYPE http_requests_total counter
http_requests_total{method=\"GET\",route=\"/\",status=\"200\"} 3
";
        let points = parse_prometheus(text).unwrap();
        assert_eq!(points.len(), 2);
        assert_eq!(points[0].kind, MetricKind::Gauge);
        assert_eq!(points[1].kind, MetricKind::Counter);
        assert_eq!(points[1].labels[0], ("method".into(), "GET".into()));
    }

    #[test]
    fn builds_vendor_endpoints_and_hides_keys() {
        let datadog = OtlpExporter::datadog("dd-secret").unwrap();
        let relic = OtlpExporter::new_relic("nr-secret").unwrap();
        assert_eq!(datadog.endpoint, "https://otlp.datadoghq.com/v1/metrics");
        assert_eq!(relic.endpoint, "https://otlp.nr-data.net/v1/metrics");
        assert!(!format!("{datadog:?}").contains("dd-secret"));
        assert!(OtlpExporter::new("", "h", "v").is_err());
    }
}
