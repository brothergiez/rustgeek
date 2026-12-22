use std::path::Path;

use serde_json::{Map, Value};

use crate::ConfigError;

/// A configuration file format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Format {
    /// TOML, for `.toml` files.
    Toml,
    /// JSON, for `.json` files.
    Json,
    /// YAML, for `.yaml` and `.yml` files. Requires the `yaml` feature.
    Yaml,
}

impl Format {
    /// Detects the format from a file extension.
    pub fn from_path(path: impl AsRef<Path>) -> Option<Self> {
        let extension = path.as_ref().extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "toml" => Some(Self::Toml),
            "json" => Some(Self::Json),
            "yaml" | "yml" => Some(Self::Yaml),
            _ => None,
        }
    }

    /// The human-readable name of the format.
    pub fn name(self) -> &'static str {
        match self {
            Self::Toml => "TOML",
            Self::Json => "JSON",
            Self::Yaml => "YAML",
        }
    }

    /// Parses `content` into a table. An empty document yields an empty table.
    pub(crate) fn parse(self, content: &str, source_name: &str) -> Result<Value, ConfigError> {
        let error = |message: String| ConfigError::Parse {
            source_name: source_name.to_owned(),
            format: self.name(),
            message,
        };
        let value = match self {
            Self::Toml => {
                toml::from_str::<Value>(content).map_err(|e| error(toml_message(&e, content)))?
            }
            Self::Json => {
                serde_json::from_str::<Value>(content).map_err(|e| error(e.to_string()))?
            }
            Self::Yaml => parse_yaml(content).map_err(error)?,
        };
        match value {
            Value::Object(_) => Ok(value),
            Value::Null => Ok(Value::Object(Map::new())),
            _ => Err(error("the top level must be a table".to_owned())),
        }
    }
}

/// Describes a TOML error by message and line, without the source excerpt that
/// the default rendering includes, so values never reach logs.
fn toml_message(error: &toml::de::Error, content: &str) -> String {
    match error.span() {
        Some(span) => {
            let line = content[..span.start.min(content.len())]
                .matches('\n')
                .count()
                + 1;
            format!("{} (line {line})", error.message().trim_end())
        }
        None => error.message().trim_end().to_owned(),
    }
}

#[cfg(feature = "yaml")]
fn parse_yaml(content: &str) -> Result<Value, String> {
    serde_norway::from_str(content).map_err(|e| e.to_string())
}

#[cfg(not(feature = "yaml"))]
fn parse_yaml(_content: &str) -> Result<Value, String> {
    Err("YAML support requires the `yaml` feature of forgeapi-config".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn detects_formats() {
        assert_eq!(Format::from_path("forge.toml"), Some(Format::Toml));
        assert_eq!(Format::from_path("config/app.JSON"), Some(Format::Json));
        assert_eq!(Format::from_path("app.yml"), Some(Format::Yaml));
        assert_eq!(Format::from_path("app.ini"), None);
        assert_eq!(Format::from_path("app"), None);
    }

    #[test]
    fn parses_toml_and_json() {
        let toml = Format::Toml
            .parse("[server]\nport = 3000\nhost = \"0.0.0.0\"\n", "forge.toml")
            .unwrap();
        assert_eq!(
            toml,
            json!({ "server": { "port": 3000, "host": "0.0.0.0" } })
        );

        let json = Format::Json
            .parse(r#"{"server":{"port":3000}}"#, "forge.json")
            .unwrap();
        assert_eq!(json, json!({ "server": { "port": 3000 } }));
        assert_eq!(Format::Toml.parse("", "empty.toml").unwrap(), json!({}));
    }

    #[cfg(feature = "yaml")]
    #[test]
    fn parses_yaml() {
        let yaml = Format::Yaml
            .parse("server:\n  port: 3000\n  tags: [a, b]\n", "forge.yaml")
            .unwrap();
        assert_eq!(
            yaml,
            json!({ "server": { "port": 3000, "tags": ["a", "b"] } })
        );
        assert_eq!(Format::Yaml.parse("", "empty.yaml").unwrap(), json!({}));
    }

    #[test]
    fn reports_errors_without_values() {
        let error = Format::Toml
            .parse("[database]\npassword = \"hunter2\nport = 1\n", "forge.toml")
            .unwrap_err();
        let message = error.to_string();
        assert!(message.contains("forge.toml"), "{message}");
        assert!(message.contains("line 2"), "{message}");
        assert!(!message.contains("hunter2"), "{message}");

        let error = Format::Json.parse("[1, 2]", "forge.json").unwrap_err();
        assert!(error.to_string().contains("top level"), "{error}");
    }
}
