//! Typed settings for the configuration sections ForgeApi reads itself.

use std::path::PathBuf;
use std::time::Duration;

use rustgeek_config::ConfigError;
use rustgeek_context::DEFAULT_BODY_LIMIT;
use rustgeek_core::{HeaderName, Method};
use rustgeek_http::ServerConfig;
use rustgeek_middleware::Cors;
use serde::{Deserialize, Serialize};

/// The `[server]` configuration section.
///
/// ```toml
/// [server]
/// host = "0.0.0.0"
/// port = 3000
/// request_timeout = 30     # seconds, 0 disables the timeout
/// body_limit = 2097152     # bytes
/// shutdown_timeout = 30    # seconds
/// max_connections = 10000  # 0 removes the limit
/// idle_timeout = 60        # seconds, 0 disables the timeout
/// write_timeout = 30       # seconds, 0 disables the timeout
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct ServerSettings {
    /// The interface to bind. Defaults to `127.0.0.1`.
    pub host: String,
    /// The port to bind. Defaults to `3000`.
    pub port: u16,
    /// Maximum seconds a request may take; `0` disables the timeout. Defaults to `30`.
    pub request_timeout: u64,
    /// Maximum size of a buffered request body in bytes. Defaults to 2 MiB.
    pub body_limit: usize,
    /// Seconds to wait for in-flight requests during shutdown. Defaults to `30`.
    pub shutdown_timeout: u64,
    /// Maximum number of concurrent connections; `0` removes the limit.
    /// Defaults to 10,000.
    pub max_connections: Option<usize>,
    /// Seconds a connection may stay without a request in progress; `0`
    /// disables the timeout. Defaults to `60`.
    pub idle_timeout: u64,
    /// Seconds a client may accept no data before it is disconnected; `0`
    /// disables the timeout. Defaults to `30`.
    pub write_timeout: u64,
    /// The certificate to serve HTTPS with, in the `[server.tls]` section.
    /// Requires the `tls` feature.
    pub tls: Option<TlsSettings>,
}

/// The `[server.tls]` configuration section.
///
/// ```toml
/// [server.tls]
/// cert = "certs/fullchain.pem"
/// key = "certs/privkey.pem"
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TlsSettings {
    /// The certificate chain in PEM format, the server's certificate first.
    pub cert: PathBuf,
    /// The private key in PEM format.
    pub key: PathBuf,
}

impl Default for ServerSettings {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_owned(),
            port: 3000,
            request_timeout: 30,
            body_limit: DEFAULT_BODY_LIMIT,
            shutdown_timeout: 30,
            max_connections: Some(10_000),
            idle_timeout: 60,
            write_timeout: 30,
            tls: None,
        }
    }
}

impl ServerSettings {
    /// The `host:port` address to bind.
    pub fn address(&self) -> String {
        if self.host.contains(':') && !self.host.starts_with('[') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// The request timeout, or `None` when disabled.
    pub fn request_timeout(&self) -> Option<Duration> {
        (self.request_timeout > 0).then(|| Duration::from_secs(self.request_timeout))
    }

    /// The transport configuration described by these settings, except for
    /// [`tls`](Self::tls), whose files [`ForgeApp::from_config`] reads.
    ///
    /// [`ForgeApp::from_config`]: crate::ForgeApp::from_config
    pub fn server_config(&self) -> ServerConfig {
        let seconds = |value: u64| (value > 0).then(|| Duration::from_secs(value));
        let mut config = ServerConfig::default()
            .shutdown_timeout(Duration::from_secs(self.shutdown_timeout))
            .idle_timeout(seconds(self.idle_timeout))
            .write_timeout(seconds(self.write_timeout));
        config.max_connections = self.max_connections.filter(|&limit| limit > 0);
        config
    }
}

/// The `[logging]` configuration section.
///
/// ```toml
/// [logging]
/// level = "info"   # or any tracing filter, such as "info,my_app=debug"
/// format = "json"  # pretty, compact or json
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct LoggingSettings {
    /// The log filter. `RUST_LOG` takes precedence when set. Defaults to `info`.
    pub level: String,
    /// The output format. Defaults to [`LogFormat::Pretty`].
    pub format: LogFormat,
}

impl Default for LoggingSettings {
    fn default() -> Self {
        Self {
            level: "info".to_owned(),
            format: LogFormat::default(),
        }
    }
}

/// Log output formats.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum LogFormat {
    /// Multi-line, human-friendly output for development.
    #[default]
    Pretty,
    /// Single-line, human-readable output.
    Compact,
    /// Newline-delimited JSON for log aggregation.
    Json,
}

/// The `[cors]` configuration section.
///
/// ```toml
/// [cors]
/// allowed_origins = ["https://app.example.com"]
/// allow_credentials = false
/// max_age = 3600            # seconds, 0 omits it
/// # allowed_methods = ["GET", "POST"]
/// # allowed_headers = ["content-type", "authorization"]   # or ["*"]
/// # exposed_headers = ["x-request-id"]
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct CorsSettings {
    /// Origins that may read responses, or `["*"]`. None by default.
    pub allowed_origins: Vec<String>,
    /// Replaces the default methods when set.
    pub allowed_methods: Option<Vec<String>>,
    /// Replaces the default request headers when set; `["*"]` allows any.
    pub allowed_headers: Option<Vec<String>>,
    /// Response headers that scripts may read.
    pub exposed_headers: Vec<String>,
    /// Whether cookies and credentials are allowed.
    pub allow_credentials: bool,
    /// Seconds browsers may cache preflight responses. Defaults to `3600`.
    pub max_age: u64,
}

impl Default for CorsSettings {
    fn default() -> Self {
        Self {
            allowed_origins: Vec::new(),
            allowed_methods: None,
            allowed_headers: None,
            exposed_headers: Vec::new(),
            allow_credentials: false,
            max_age: 3600,
        }
    }
}

impl CorsSettings {
    /// The [`Cors`] middleware described by these settings.
    pub fn build(&self) -> Result<Cors, ConfigError> {
        let any_origin = self.allowed_origins.iter().any(|origin| origin == "*");
        if any_origin && self.allow_credentials {
            return Err(ConfigError::validation(
                "cors.allow_credentials cannot be used with the origin \"*\"",
            ));
        }
        let mut cors = self
            .allowed_origins
            .iter()
            .fold(Cors::new(), Cors::allow_origin)
            .allow_credentials(self.allow_credentials)
            .max_age((self.max_age > 0).then(|| Duration::from_secs(self.max_age)));

        if let Some(methods) = &self.allowed_methods {
            let methods = methods
                .iter()
                .map(|method| {
                    Method::from_bytes(method.to_ascii_uppercase().as_bytes()).map_err(|_| {
                        ConfigError::validation(format!(
                            "cors.allowed_methods: invalid method `{method}`"
                        ))
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            cors = cors.allow_methods(methods);
        }
        if let Some(headers) = &self.allowed_headers {
            cors = if headers.iter().any(|header| header == "*") {
                cors.allow_any_header()
            } else {
                cors.allow_headers(header_names("cors.allowed_headers", headers)?)
            };
        }
        Ok(cors.expose_headers(header_names("cors.exposed_headers", &self.exposed_headers)?))
    }
}

fn header_names(key: &str, names: &[String]) -> Result<Vec<HeaderName>, ConfigError> {
    names
        .iter()
        .map(|name| {
            HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| ConfigError::validation(format!("{key}: invalid header `{name}`")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_addresses() {
        let mut settings = ServerSettings::default();
        assert_eq!(settings.address(), "127.0.0.1:3000");
        settings.host = "::1".to_owned();
        assert_eq!(settings.address(), "[::1]:3000");
    }

    #[test]
    fn disables_request_timeout_with_zero() {
        let mut settings = ServerSettings::default();
        assert_eq!(settings.request_timeout(), Some(Duration::from_secs(30)));
        settings.request_timeout = 0;
        assert_eq!(settings.request_timeout(), None);
    }

    #[test]
    fn builds_cors_and_rejects_unsafe_settings() {
        let mut settings = CorsSettings {
            allowed_origins: vec!["https://app.example.com".into()],
            allowed_methods: Some(vec!["get".into()]),
            allowed_headers: Some(vec!["*".into()]),
            allow_credentials: true,
            ..CorsSettings::default()
        };
        let cors = format!("{:?}", settings.build().unwrap());
        assert!(cors.contains("https://app.example.com") && cors.contains("[GET]"));

        settings.allowed_origins.push("*".into());
        assert!(settings.build().is_err());

        settings.allow_credentials = false;
        settings.exposed_headers = vec!["not a header".into()];
        assert!(settings.build().is_err());
    }
}
