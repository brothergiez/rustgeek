use std::fmt;
use std::io;
use std::path::PathBuf;

use forgeapi_error::ForgeError;

/// Errors produced while loading or reading configuration.
///
/// Messages identify files, keys and variable names but never configuration
/// values, so they are safe to log even when the configuration contains secrets.
#[derive(Debug)]
#[non_exhaustive]
pub enum ConfigError {
    /// A required configuration file does not exist.
    #[non_exhaustive]
    NotFound {
        /// Path of the missing file.
        path: PathBuf,
    },
    /// A configuration file could not be read.
    #[non_exhaustive]
    Io {
        /// Path of the file.
        path: PathBuf,
        /// The underlying I/O error.
        source: io::Error,
    },
    /// A configuration file has an extension that is not supported.
    #[non_exhaustive]
    UnsupportedFormat {
        /// Path of the file.
        path: PathBuf,
    },
    /// A configuration source could not be parsed.
    #[non_exhaustive]
    Parse {
        /// Name of the source, usually a file path.
        source_name: String,
        /// The source format, such as `TOML`.
        format: &'static str,
        /// Description of the problem.
        message: String,
    },
    /// A required key is missing.
    #[non_exhaustive]
    Missing {
        /// The dotted key, such as `database.url`.
        key: String,
    },
    /// A value could not be converted to the requested type.
    #[non_exhaustive]
    Invalid {
        /// The dotted key of the offending value; empty for the root.
        key: String,
        /// Description of the problem.
        message: String,
    },
    /// A `${VAR}` reference could not be resolved.
    #[non_exhaustive]
    Interpolation {
        /// The dotted key containing the reference.
        key: String,
        /// Description of the problem.
        message: String,
    },
    /// A validation rule rejected the configuration.
    #[non_exhaustive]
    Validation {
        /// Description of the problem.
        message: String,
    },
}

impl ConfigError {
    /// Creates a validation error, for use in validation rules.
    pub fn validation(message: impl Into<String>) -> Self {
        Self::Validation {
            message: message.into(),
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound { path } => {
                write!(f, "configuration file `{}` was not found", path.display())
            }
            Self::Io { path, source } => write!(
                f,
                "failed to read configuration file `{}`: {source}",
                path.display()
            ),
            Self::UnsupportedFormat { path } => write!(
                f,
                "unsupported configuration file format: `{}`",
                path.display()
            ),
            Self::Parse {
                source_name,
                format,
                message,
            } => write!(
                f,
                "failed to parse {format} configuration `{source_name}`: {message}"
            ),
            Self::Missing { key } => write!(f, "missing configuration key `{key}`"),
            Self::Invalid { key, message } if key.is_empty() => {
                write!(f, "invalid configuration: {message}")
            }
            Self::Invalid { key, message } => {
                write!(f, "invalid configuration value for `{key}`: {message}")
            }
            Self::Interpolation { key, message } => {
                write!(f, "failed to interpolate `{key}`: {message}")
            }
            Self::Validation { message } => write!(f, "invalid configuration: {message}"),
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<ConfigError> for ForgeError {
    fn from(error: ConfigError) -> Self {
        ForgeError::internal(error.to_string())
            .with_code("CONFIGURATION_ERROR")
            .with_source(error)
    }
}
