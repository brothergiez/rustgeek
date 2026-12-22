//! Logging setup built on `tracing-subscriber`.
//!
//! ```no_run
//! use forgeapi::prelude::*;
//!
//! # fn main() -> ForgeResult<()> {
//! let config = Config::load()?;
//! forgeapi::logging::init_from_config(&config)?;
//! # Ok(())
//! # }
//! ```

use forgeapi_config::Config;
use forgeapi_core::{ForgeError, ForgeResult};
use tracing_subscriber::EnvFilter;

use crate::settings::{LogFormat, LoggingSettings};

/// Installs the global `tracing` subscriber described by `settings`.
///
/// The `RUST_LOG` environment variable takes precedence over
/// [`LoggingSettings::level`]. Fails when the filter is invalid or a global
/// subscriber is already installed.
pub fn init(settings: &LoggingSettings) -> ForgeResult<()> {
    let filter = match std::env::var("RUST_LOG") {
        Ok(directives) if !directives.trim().is_empty() => filter(&directives)?,
        _ => filter(&settings.level)?,
    };
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    let result = match settings.format {
        LogFormat::Pretty => builder.pretty().try_init(),
        LogFormat::Compact => builder.compact().try_init(),
        LogFormat::Json => builder
            .json()
            .flatten_event(true)
            .with_current_span(true)
            .with_span_list(false)
            .try_init(),
    };
    result.map_err(|error| {
        ForgeError::internal("failed to initialize logging")
            .with_code("LOGGING_ERROR")
            .with_source(error)
    })
}

/// Installs the global `tracing` subscriber described by the `[logging]` section
/// of `config`, using [`LoggingSettings`] defaults for missing values.
pub fn init_from_config(config: &Config) -> ForgeResult<()> {
    let settings: LoggingSettings = config.get_or_default("logging")?;
    init(&settings)
}

fn filter(directives: &str) -> ForgeResult<EnvFilter> {
    EnvFilter::try_new(directives).map_err(|error| {
        ForgeError::internal("invalid log filter")
            .with_code("LOGGING_ERROR")
            .with_source(error)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_filters() {
        assert!(filter("info,forgeapi=debug").is_ok());
        assert!(filter("info,[unterminated").is_err());
    }

    #[test]
    fn installs_a_single_global_subscriber() {
        let settings = LoggingSettings::default();
        let first = init(&settings);
        assert!(first.is_ok() || std::env::var("RUST_LOG").is_ok());
        assert!(init(&settings).is_err());
    }
}
