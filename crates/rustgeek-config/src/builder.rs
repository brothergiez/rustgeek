use std::collections::HashMap;
use std::io;
use std::path::PathBuf;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::env::{env_layer, interpolate, parse_dotenv};
use crate::value::{insert, merge, segments};
use crate::{Config, ConfigError, DEFAULT_PROFILE, Format};

/// The environment variable prefix used by [`ConfigBuilder::standard_sources`].
pub const DEFAULT_ENV_PREFIX: &str = "FORGE";

const CONFIG_EXTENSIONS: [&str; 4] = ["toml", "yaml", "yml", "json"];

type Validator = Box<dyn Fn(&Config) -> Result<(), ConfigError> + Send + Sync>;

enum Layer {
    Value(Result<Value, ConfigError>),
    File { path: String, required: bool },
    Source { format: Format, content: String },
}

/// Builds a [`Config`] from layered sources.
///
/// Sources are merged with the following precedence, lowest first:
///
/// 1. defaults, files and inline sources, in the order they were added,
/// 2. environment variables, when enabled with [`ConfigBuilder::env_prefix`],
/// 3. overrides set with [`ConfigBuilder::set`].
///
/// Tables merge key by key; any other value, including arrays, replaces the value
/// from lower layers. File paths may contain a `{profile}` placeholder, which is
/// replaced with the active profile.
///
/// # Profiles
///
/// The active profile is the one set with [`ConfigBuilder::profile`], otherwise
/// the `{PREFIX}_PROFILE` environment variable (`FORGE_PROFILE` by default),
/// otherwise `development`.
///
/// # Secret injection
///
/// String values in files and inline sources may reference environment
/// variables as `${NAME}` or `${NAME:-default}`, so secrets such as database
/// passwords stay out of configuration files. `$${` produces a literal `${`.
/// Variables from `.env` files loaded with [`ConfigBuilder::env_file`] are
/// visible too; the process environment takes precedence over them. `.env`
/// files never modify the process environment.
///
/// ```
/// use rustgeek_config::Config;
///
/// let config = Config::builder()
///     .set_default("server.port", 3000)
///     .set("server.port", 8080)
///     .require("server.port")
///     .build()?;
///
/// assert_eq!(config.get::<u16>("server.port")?, 8080);
/// # Ok::<(), rustgeek_config::ConfigError>(())
/// ```
#[must_use]
#[derive(Default)]
pub struct ConfigBuilder {
    profile: Option<String>,
    layers: Vec<Layer>,
    env_prefix: Option<String>,
    env_files: Vec<String>,
    env_vars: Option<HashMap<String, String>>,
    overrides: Vec<(String, Result<Value, ConfigError>)>,
    required: Vec<String>,
    validators: Vec<Validator>,
}

impl ConfigBuilder {
    /// Creates an empty builder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the conventional ForgeApi sources:
    ///
    /// 1. the optional `.env` file,
    /// 2. the optional `forge.toml`, `forge.yaml`, `forge.yml` and `forge.json` files,
    /// 3. the optional `forge.{profile}.*` files with the same extensions,
    /// 4. environment variables prefixed with `FORGE_`.
    pub fn standard_sources(mut self) -> Self {
        for extension in CONFIG_EXTENSIONS {
            self = self.optional_file(format!("forge.{extension}"));
        }
        for extension in CONFIG_EXTENSIONS {
            self = self.optional_file(format!("forge.{{profile}}.{extension}"));
        }
        self.env_file(".env").env_prefix(DEFAULT_ENV_PREFIX)
    }

    /// Selects the active profile, overriding the profile environment variable.
    pub fn profile(mut self, profile: impl Into<String>) -> Self {
        self.profile = Some(profile.into());
        self
    }

    /// Reads environment variables named `{prefix}_{KEY}` as configuration.
    ///
    /// Double underscores separate nesting levels and names are lowercased, so
    /// with the prefix `FORGE`, `FORGE_DATABASE__MAX_CONNECTIONS` sets
    /// `database.max_connections`. The prefix also selects the profile variable,
    /// `{prefix}_PROFILE`.
    pub fn env_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.env_prefix = Some(prefix.into());
        self
    }

    /// Loads variables from a `.env` file, if it exists, for environment
    /// configuration and `${VAR}` interpolation. The process environment takes
    /// precedence, and the process environment is never modified.
    pub fn env_file(mut self, path: impl Into<String>) -> Self {
        self.env_files.push(path.into());
        self
    }

    /// Replaces the process environment with the given variables, which is useful
    /// for tests and embedding.
    pub fn env_vars<I, K, V>(mut self, vars: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        let vars = vars
            .into_iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect();
        self.env_vars = Some(vars);
        self
    }

    /// Adds a layer of defaults from any serializable value, typically a settings
    /// struct implementing `Default`.
    pub fn defaults<T: Serialize>(mut self, defaults: T) -> Self {
        let layer = to_value("", &defaults).and_then(|value| match value {
            Value::Object(_) => Ok(value),
            _ => Err(ConfigError::Invalid {
                key: String::new(),
                message: "defaults must serialize to a table".to_owned(),
            }),
        });
        self.layers.push(Layer::Value(layer));
        self
    }

    /// Adds a default for a single dotted key.
    pub fn set_default<T: Serialize>(mut self, key: &str, value: T) -> Self {
        let layer = to_value(key, &value).map(|value| {
            let mut root = Value::Object(Map::new());
            insert(&mut root, segments(key), value);
            root
        });
        self.layers.push(Layer::Value(layer));
        self
    }

    /// Adds a required configuration file. The format is detected from the
    /// extension: `.toml`, `.json`, `.yaml` or `.yml`.
    pub fn file(mut self, path: impl Into<String>) -> Self {
        self.layers.push(Layer::File {
            path: path.into(),
            required: true,
        });
        self
    }

    /// Adds a configuration file that is skipped when it does not exist, such as
    /// `forge.{profile}.toml`.
    pub fn optional_file(mut self, path: impl Into<String>) -> Self {
        self.layers.push(Layer::File {
            path: path.into(),
            required: false,
        });
        self
    }

    /// Adds an inline source in the given format.
    pub fn source(mut self, format: Format, content: impl Into<String>) -> Self {
        self.layers.push(Layer::Source {
            format,
            content: content.into(),
        });
        self
    }

    /// Overrides a dotted key. Overrides take precedence over every source.
    pub fn set<T: Serialize>(mut self, key: &str, value: T) -> Self {
        let value = to_value(key, &value);
        self.overrides.push((key.to_owned(), value));
        self
    }

    /// Fails the build with [`ConfigError::Missing`] unless `key` has a non-null value.
    pub fn require(mut self, key: impl Into<String>) -> Self {
        self.required.push(key.into());
        self
    }

    /// Adds a validation rule that runs after the configuration is assembled.
    ///
    /// ```
    /// use rustgeek_config::{Config, ConfigError};
    ///
    /// let result = Config::builder()
    ///     .set("server.port", 0)
    ///     .validate(|config| match config.get::<u16>("server.port")? {
    ///         0 => Err(ConfigError::validation("server.port must not be 0")),
    ///         _ => Ok(()),
    ///     })
    ///     .build();
    ///
    /// assert!(result.is_err());
    /// ```
    pub fn validate<F>(mut self, rule: F) -> Self
    where
        F: Fn(&Config) -> Result<(), ConfigError> + Send + Sync + 'static,
    {
        self.validators.push(Box::new(rule));
        self
    }

    /// Assembles and validates the configuration.
    pub fn build(self) -> Result<Config, ConfigError> {
        let vars = environment(&self.env_files, self.env_vars)?;
        let prefix = self.env_prefix.as_deref().unwrap_or(DEFAULT_ENV_PREFIX);
        let profile_var = format!("{prefix}_PROFILE");
        let profile = self
            .profile
            .or_else(|| vars.get(&profile_var).cloned())
            .map(|profile| profile.trim().to_owned())
            .filter(|profile| !profile.is_empty())
            .unwrap_or_else(|| DEFAULT_PROFILE.to_owned());

        let mut root = Value::Object(Map::new());
        for layer in self.layers {
            let value = match layer {
                Layer::Value(value) => value?,
                Layer::File { path, required } => {
                    match load_file(&path.replace("{profile}", &profile), required)? {
                        Some(mut value) => {
                            interpolate(&mut value, "", &vars)?;
                            value
                        }
                        None => continue,
                    }
                }
                Layer::Source { format, content } => {
                    let mut value = format.parse(&content, "<inline>")?;
                    interpolate(&mut value, "", &vars)?;
                    value
                }
            };
            merge(&mut root, value);
        }
        if self.env_prefix.is_some() {
            merge(&mut root, env_layer(&vars, prefix, &profile_var));
        }
        for (key, value) in self.overrides {
            insert(&mut root, segments(&key), value?);
        }

        let config = Config::from_parts(profile, root);
        if let Some(key) = self.required.into_iter().find(|key| !config.contains(key)) {
            return Err(ConfigError::Missing { key });
        }
        for rule in &self.validators {
            rule(&config)?;
        }
        Ok(config)
    }
}

/// Collects `.env` variables overlaid with the process environment, or the
/// explicit replacement variables.
fn environment(
    env_files: &[String],
    explicit: Option<HashMap<String, String>>,
) -> Result<HashMap<String, String>, ConfigError> {
    let mut vars = HashMap::new();
    for path in env_files {
        let content = match std::fs::read_to_string(path) {
            Ok(content) => content,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(source) => {
                return Err(ConfigError::Io {
                    path: path.into(),
                    source,
                });
            }
        };
        vars.extend(parse_dotenv(&content, path)?);
    }
    match explicit {
        Some(explicit) => vars.extend(explicit),
        None => vars.extend(std::env::vars_os().filter_map(|(name, value)| {
            Some((name.into_string().ok()?, value.into_string().ok()?))
        })),
    }
    Ok(vars)
}

fn load_file(path: &str, required: bool) -> Result<Option<Value>, ConfigError> {
    let path = PathBuf::from(path);
    let format = Format::from_path(&path)
        .ok_or_else(|| ConfigError::UnsupportedFormat { path: path.clone() })?;
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return match required {
                true => Err(ConfigError::NotFound { path }),
                false => Ok(None),
            };
        }
        Err(source) => return Err(ConfigError::Io { path, source }),
    };
    format
        .parse(&content, &path.display().to_string())
        .map(Some)
}

fn to_value<T: Serialize>(key: &str, value: &T) -> Result<Value, ConfigError> {
    serde_json::to_value(value).map_err(|error| ConfigError::Invalid {
        key: key.to_owned(),
        message: error.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Serialize)]
    struct Defaults {
        server: Server,
    }

    #[derive(Serialize)]
    struct Server {
        host: &'static str,
        port: u16,
    }

    #[test]
    fn layers_defaults_and_overrides() {
        let config = ConfigBuilder::new()
            .defaults(Defaults {
                server: Server {
                    host: "127.0.0.1",
                    port: 3000,
                },
            })
            .set("server.port", 8080)
            .set_default("logging.level", "info")
            .build()
            .unwrap();

        assert_eq!(config.get::<String>("server.host").unwrap(), "127.0.0.1");
        assert_eq!(config.get::<u16>("server.port").unwrap(), 8080);
        assert_eq!(config.get::<String>("logging.level").unwrap(), "info");
        assert_eq!(config.profile(), "development");
    }

    #[test]
    fn selects_profiles() {
        let config = ConfigBuilder::new().profile("production").build().unwrap();
        assert!(config.is_profile("production"));
    }

    #[test]
    fn enforces_required_keys_and_validation() {
        let error = ConfigBuilder::new()
            .require("database.url")
            .build()
            .unwrap_err();
        assert!(matches!(error, ConfigError::Missing { ref key } if key == "database.url"));

        let error = ConfigBuilder::new()
            .validate(|_| Err(ConfigError::validation("nope")))
            .build()
            .unwrap_err();
        assert_eq!(error.to_string(), "invalid configuration: nope");
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("rustgeek-config-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn write(&self, name: &str, content: &str) -> String {
            let path = self.0.join(name);
            std::fs::write(&path, content).unwrap();
            path.display().to_string()
        }

        fn path(&self, name: &str) -> String {
            self.0.join(name).display().to_string()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn loads_files_with_profile_overlays() {
        let dir = TempDir::new("profiles");
        let base = dir.write(
            "forge.toml",
            "[server]\nhost = \"127.0.0.1\"\nport = 3000\n\n[logging]\nlevel = \"info\"\n",
        );
        dir.write("forge.production.json", r#"{ "server": { "port": 80 } }"#);
        let overlay = dir.path("forge.{profile}.json");

        let config = ConfigBuilder::new()
            .profile("production")
            .file(&base)
            .optional_file(&overlay)
            .build()
            .unwrap();
        assert_eq!(config.get::<u16>("server.port").unwrap(), 80);
        assert_eq!(config.get::<String>("server.host").unwrap(), "127.0.0.1");

        let config = ConfigBuilder::new()
            .file(&base)
            .optional_file(&overlay)
            .build()
            .unwrap();
        assert_eq!(config.get::<u16>("server.port").unwrap(), 3000);
    }

    #[test]
    fn reports_missing_and_unsupported_files() {
        let dir = TempDir::new("missing");
        let error = ConfigBuilder::new()
            .file(dir.path("forge.toml"))
            .build()
            .unwrap_err();
        assert!(matches!(error, ConfigError::NotFound { .. }), "{error}");

        let error = ConfigBuilder::new()
            .optional_file(dir.path("forge.ini"))
            .build()
            .unwrap_err();
        assert!(
            matches!(error, ConfigError::UnsupportedFormat { .. }),
            "{error}"
        );
    }

    #[test]
    fn merges_inline_sources_in_order() {
        let config = ConfigBuilder::new()
            .set_default("server.port", 1)
            .source(Format::Toml, "[server]\nport = 2\nhost = \"a\"")
            .source(Format::Json, r#"{ "server": { "host": "b" } }"#)
            .build()
            .unwrap();
        assert_eq!(config.get::<u16>("server.port").unwrap(), 2);
        assert_eq!(config.get::<String>("server.host").unwrap(), "b");
    }

    #[test]
    fn layers_environment_over_files_and_under_overrides() {
        let config = ConfigBuilder::new()
            .source(
                Format::Toml,
                "[server]\nport = 3000\nhost = \"a\"\nworkers = 1",
            )
            .env_prefix("APP")
            .env_vars([
                ("APP_SERVER__PORT", "8080"),
                ("APP_SERVER__HOST", "b"),
                ("FORGE_SERVER__PORT", "1"),
            ])
            .set("server.host", "c")
            .build()
            .unwrap();
        assert_eq!(config.get::<u16>("server.port").unwrap(), 8080);
        assert_eq!(config.get::<String>("server.host").unwrap(), "c");
        assert_eq!(config.get::<u8>("server.workers").unwrap(), 1);
    }

    #[test]
    fn ignores_environment_without_prefix() {
        let config = ConfigBuilder::new()
            .env_vars([("FORGE_SERVER__PORT", "1")])
            .build()
            .unwrap();
        assert!(!config.contains("server.port"));
    }

    #[test]
    fn resolves_profiles_from_the_environment() {
        let vars = [("FORGE_PROFILE", "staging")];
        let config = ConfigBuilder::new().env_vars(vars).build().unwrap();
        assert_eq!(config.profile(), "staging");

        let config = ConfigBuilder::new()
            .env_vars(vars)
            .profile("test")
            .build()
            .unwrap();
        assert_eq!(config.profile(), "test");

        let config = ConfigBuilder::new()
            .env_prefix("APP")
            .env_vars([("APP_PROFILE", "production")])
            .build()
            .unwrap();
        assert_eq!(config.profile(), "production");
        assert!(!config.contains("profile"));
    }

    #[test]
    fn injects_secrets_from_env_files_and_variables() {
        let dir = TempDir::new("dotenv");
        let env_file = dir.write(
            ".env",
            "DATABASE_PASSWORD=from-file\nDATABASE_HOST=file-host\nFORGE_PROFILE=production\n",
        );
        let config = ConfigBuilder::new()
            .env_file(&env_file)
            .env_file(dir.path("missing.env"))
            .env_vars([("DATABASE_HOST", "process-host")])
            .source(
                Format::Toml,
                "[database]\nurl = \"postgres://app:${DATABASE_PASSWORD}@${DATABASE_HOST}/${DB:-app}\"",
            )
            .build()
            .unwrap();
        assert_eq!(
            config.get::<String>("database.url").unwrap(),
            "postgres://app:from-file@process-host/app"
        );
        assert_eq!(config.profile(), "production");
    }

    #[test]
    fn fails_on_unresolved_references() {
        let error = ConfigBuilder::new()
            .env_vars(Vec::<(String, String)>::new())
            .source(Format::Toml, "[database]\nurl = \"${DATABASE_URL}\"")
            .build()
            .unwrap_err();
        assert!(
            matches!(error, ConfigError::Interpolation { ref key, .. } if key == "database.url")
        );
    }

    #[test]
    fn rejects_scalar_defaults() {
        assert!(ConfigBuilder::new().defaults(3).build().is_err());
    }
}
