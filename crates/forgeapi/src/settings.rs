//! Typed settings for the configuration sections ForgeApi reads itself.

use std::time::Duration;

use forgeapi_context::DEFAULT_BODY_LIMIT;
use forgeapi_http::ServerConfig;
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
/// max_connections = 10000  # optional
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
    /// Maximum number of concurrent connections. Unlimited by default.
    pub max_connections: Option<usize>,
}

impl Default for ServerSettings {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_owned(),
            port: 3000,
            request_timeout: 30,
            body_limit: DEFAULT_BODY_LIMIT,
            shutdown_timeout: 30,
            max_connections: None,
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

    /// The transport configuration described by these settings.
    pub fn server_config(&self) -> ServerConfig {
        let config =
            ServerConfig::default().shutdown_timeout(Duration::from_secs(self.shutdown_timeout));
        match self.max_connections {
            Some(limit) => config.max_connections(limit),
            None => config,
        }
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
}
