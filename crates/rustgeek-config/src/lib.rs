//! Layered configuration management for ForgeApi.
//!
//! A [`Config`] is an immutable tree of values addressed with dotted keys such as
//! `server.port`. Values are read with [`Config::get`] or deserialized wholesale
//! into settings structs with [`Config::extract`].
//!
//! Configurations are assembled by a [`ConfigBuilder`] from defaults, TOML, YAML
//! and JSON files, `.env` files, environment variables and overrides, with
//! per-profile files and `${VAR}` secret injection. [`Config::load`] uses the
//! conventional sources:
//!
//! ```toml
//! # forge.toml
//! [server]
//! host = "0.0.0.0"
//! port = 3000
//!
//! [database]
//! url = "${DATABASE_URL}"
//! ```
//!
//! Any key can then be overridden from the environment, such as
//! `FORGE_SERVER__PORT=8080`, and `FORGE_PROFILE=production` additionally loads
//! `forge.production.toml`.
//!
//! Extraction is lenient about scalar types, because environment variables and
//! `${VAR}` interpolation always produce strings: `"3000"` deserializes into a
//! `u16`, `"true"` into a `bool`, and `"a,b"` into a `Vec<String>`.
//!
//! Wrap sensitive values in [`Secret`] so they are redacted from logs. Errors never
//! include configuration values.

mod builder;
mod de;
mod env;
mod error;
mod format;
mod secret;
mod value;

use std::fmt;

use serde::de::DeserializeOwned;
use serde_json::Value;

pub use builder::{ConfigBuilder, DEFAULT_ENV_PREFIX};
pub use error::ConfigError;
pub use format::Format;
pub use secret::Secret;

/// The profile used when none is configured.
pub const DEFAULT_PROFILE: &str = "development";

/// Loaded application configuration.
///
/// `Debug` output lists keys only, never values.
#[derive(Clone)]
pub struct Config {
    profile: String,
    root: Value,
}

impl Default for Config {
    fn default() -> Self {
        Self::from_parts(
            DEFAULT_PROFILE.to_owned(),
            Value::Object(Default::default()),
        )
    }
}

impl Config {
    /// Starts building a configuration from layered sources.
    pub fn builder() -> ConfigBuilder {
        ConfigBuilder::new()
    }

    /// Loads configuration from the conventional sources described in
    /// [`ConfigBuilder::standard_sources`].
    pub fn load() -> Result<Self, ConfigError> {
        ConfigBuilder::new().standard_sources().build()
    }

    pub(crate) fn from_parts(profile: String, root: Value) -> Self {
        Self { profile, root }
    }

    /// The active profile, such as `development` or `production`.
    pub fn profile(&self) -> &str {
        &self.profile
    }

    /// Whether the active profile equals `profile`.
    pub fn is_profile(&self, profile: &str) -> bool {
        self.profile == profile
    }

    /// Whether `key` is present with a non-null value.
    pub fn contains(&self, key: &str) -> bool {
        value::lookup(&self.root, key).is_some_and(|value| !value.is_null())
    }

    /// Reads and deserializes the value at `key`.
    ///
    /// Fails with [`ConfigError::Missing`] when the key is absent and with
    /// [`ConfigError::Invalid`] when the value has the wrong shape.
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Result<T, ConfigError> {
        self.get_opt(key)?.ok_or_else(|| ConfigError::Missing {
            key: key.to_owned(),
        })
    }

    /// Like [`Config::get`], but returns `None` when the key is absent or null.
    pub fn get_opt<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, ConfigError> {
        match value::lookup(&self.root, key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => deserialize(value.clone(), key).map(Some),
        }
    }

    /// Deserializes the value at `key`, or returns `T::default()` when it is absent.
    pub fn get_or_default<T: DeserializeOwned + Default>(
        &self,
        key: &str,
    ) -> Result<T, ConfigError> {
        self.get_opt(key).map(Option::unwrap_or_default)
    }

    /// Deserializes the whole configuration.
    pub fn extract<T: DeserializeOwned>(&self) -> Result<T, ConfigError> {
        deserialize(self.root.clone(), "")
    }

    /// The dotted keys of every value, in sorted order.
    pub fn keys(&self) -> Vec<String> {
        let mut keys = Vec::new();
        value::leaf_keys(&self.root, "", &mut keys);
        keys.sort();
        keys
    }
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("profile", &self.profile)
            .field("keys", &self.keys())
            .finish()
    }
}

fn deserialize<T: DeserializeOwned>(value: Value, key: &str) -> Result<T, ConfigError> {
    T::deserialize(de::ValueDeserializer::new(value, key)).map_err(|error| ConfigError::Invalid {
        key: error.path.unwrap_or_else(|| key.to_owned()),
        message: error.message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use serde_json::json;

    fn config(root: Value) -> Config {
        Config::from_parts(DEFAULT_PROFILE.to_owned(), root)
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct Server {
        host: String,
        port: u16,
        #[serde(default)]
        tls: bool,
        origins: Vec<String>,
    }

    #[test]
    fn reads_typed_values() {
        let config = config(json!({ "server": { "port": 3000, "host": "0.0.0.0" } }));
        assert_eq!(config.get::<u16>("server.port").unwrap(), 3000);
        assert_eq!(config.get::<String>("server.port").unwrap(), "3000");
        assert!(config.contains("server.host"));
        assert!(!config.contains("server.tls"));
        assert_eq!(config.get_opt::<bool>("server.tls").unwrap(), None);
        assert_eq!(config.get_or_default::<u32>("server.workers").unwrap(), 0);
    }

    #[test]
    fn coerces_strings_into_scalars_and_lists() {
        let config = config(json!({
            "server": { "host": "localhost", "port": "8080", "tls": "true", "origins": "a.com, b.com" }
        }));
        let server: Server = config.get("server").unwrap();
        assert_eq!(
            server,
            Server {
                host: "localhost".into(),
                port: 8080,
                tls: true,
                origins: vec!["a.com".into(), "b.com".into()],
            }
        );
    }

    #[test]
    fn reports_missing_keys() {
        let error = config(json!({})).get::<u16>("server.port").unwrap_err();
        assert!(matches!(error, ConfigError::Missing { ref key } if key == "server.port"));
    }

    #[test]
    fn reports_invalid_values_by_path_without_leaking_them() {
        let config = config(json!({ "server": { "host": "h", "port": "s3cret", "origins": [] } }));
        let error = config.get::<Server>("server").unwrap_err();
        let message = error.to_string();
        assert!(matches!(error, ConfigError::Invalid { ref key, .. } if key == "server.port"));
        assert!(!message.contains("s3cret"), "{message}");

        let error = config.get::<Vec<u8>>("server.host").unwrap_err();
        assert!(!error.to_string().contains("\"h\""), "{error}");
    }

    #[test]
    fn reports_missing_fields_at_the_struct() {
        let config = config(json!({ "server": { "port": 1 } }));
        let error = config.get::<Server>("server").unwrap_err();
        assert!(matches!(error, ConfigError::Invalid { ref key, .. } if key == "server"));
        assert!(error.to_string().contains("missing field"), "{error}");
    }

    #[test]
    fn extracts_nested_settings_with_secrets_and_enums() {
        #[derive(Debug, Deserialize)]
        #[serde(rename_all = "lowercase")]
        enum Format {
            Json,
            Pretty,
        }

        #[derive(Debug, Deserialize)]
        struct Settings {
            database: Database,
            format: Format,
        }

        #[derive(Debug, Deserialize)]
        struct Database {
            url: Secret<String>,
            pool: Option<u32>,
        }

        let config = config(json!({
            "database": { "url": "postgres://user:pw@db/app", "pool": "10" },
            "format": "json"
        }));
        let settings: Settings = config.extract().unwrap();
        assert_eq!(settings.database.url.expose(), "postgres://user:pw@db/app");
        assert_eq!(settings.database.pool, Some(10));
        assert!(matches!(settings.format, Format::Json));
        assert!(!format!("{settings:?}").contains("pw@db"));
        let _ = Format::Pretty;
    }

    #[test]
    fn debug_output_lists_keys_only() {
        let config = config(json!({ "database": { "password": "hunter2" } }));
        let debug = format!("{config:?}");
        assert!(debug.contains("database.password"), "{debug}");
        assert!(!debug.contains("hunter2"), "{debug}");
    }

    #[test]
    fn converts_into_internal_forge_errors() {
        let error: rustgeek_error::ForgeError = ConfigError::validation("bad").into();
        assert_eq!(
            error.status(),
            rustgeek_error::StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(error.code(), "CONFIGURATION_ERROR");
    }
}
