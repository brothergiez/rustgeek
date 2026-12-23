use std::collections::HashMap;

use serde_json::{Map, Value};

use crate::ConfigError;
use crate::value::{insert, join_key};

/// Parses a `.env` file into `(name, value)` pairs.
///
/// Supports `KEY=value`, an optional `export ` prefix, `#` comments, single-quoted
/// literal values and double-quoted values with `\n`, `\r`, `\t`, `\\` and `\"`
/// escapes. Errors mention line numbers only, never values.
pub(crate) fn parse_dotenv(
    content: &str,
    source_name: &str,
) -> Result<Vec<(String, String)>, ConfigError> {
    let mut pairs = Vec::new();
    for (index, line) in content.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").map_or(line, str::trim_start);
        let error = |message: &str| ConfigError::Parse {
            source_name: source_name.to_owned(),
            format: "dotenv",
            message: format!("{message} (line {})", index + 1),
        };

        let (name, raw) = line
            .split_once('=')
            .ok_or_else(|| error("expected NAME=value"))?;
        let name = name.trim();
        if !is_variable_name(name) {
            return Err(error("invalid variable name"));
        }
        let value = parse_dotenv_value(raw.trim()).map_err(error)?;
        pairs.push((name.to_owned(), value));
    }
    Ok(pairs)
}

fn parse_dotenv_value(raw: &str) -> Result<String, &'static str> {
    if let Some(rest) = raw.strip_prefix('"') {
        let mut value = String::with_capacity(rest.len());
        let mut chars = rest.chars();
        loop {
            match chars.next() {
                None => return Err("unterminated double-quoted value"),
                Some('"') => return Ok(value),
                Some('\\') => match chars.next() {
                    Some('n') => value.push('\n'),
                    Some('r') => value.push('\r'),
                    Some('t') => value.push('\t'),
                    Some(other) => value.push(other),
                    None => return Err("unterminated double-quoted value"),
                },
                Some(other) => value.push(other),
            }
        }
    }
    if let Some(rest) = raw.strip_prefix('\'') {
        return rest
            .find('\'')
            .map(|end| rest[..end].to_owned())
            .ok_or("unterminated single-quoted value");
    }
    let value = raw.find(" #").map_or(raw, |comment| &raw[..comment]);
    Ok(value.trim_end().to_owned())
}

pub(crate) fn is_variable_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Builds a table from variables named `{prefix}_{SEGMENT}__{SEGMENT}`.
///
/// Segments are lowercased and `__` separates nesting levels, so
/// `FORGE_DATABASE__MAX_CONNECTIONS` becomes `database.max_connections`. Values
/// stay strings; typed extraction converts them.
pub(crate) fn env_layer(vars: &HashMap<String, String>, prefix: &str, skip: &str) -> Value {
    let marker = format!("{prefix}_");
    let mut names: Vec<&String> = vars
        .keys()
        .filter(|name| name.as_str() != skip && name.starts_with(&marker))
        .collect();
    names.sort();

    let mut root = Value::Object(Map::new());
    for name in names {
        let segments: Vec<String> = name[marker.len()..]
            .split("__")
            .map(str::to_ascii_lowercase)
            .collect();
        if segments.iter().any(String::is_empty) {
            continue;
        }
        insert(
            &mut root,
            segments.iter().map(String::as_str),
            Value::String(vars[name].clone()),
        );
    }
    root
}

/// Replaces `${VAR}` and `${VAR:-default}` references in every string value.
///
/// The default applies when the variable is unset or empty. `$${` produces a
/// literal `${`.
pub(crate) fn interpolate(
    value: &mut Value,
    path: &str,
    vars: &HashMap<String, String>,
) -> Result<(), ConfigError> {
    match value {
        Value::String(text) if text.contains("${") => *text = expand(text, path, vars)?,
        Value::Array(items) => {
            for (index, item) in items.iter_mut().enumerate() {
                interpolate(item, &format!("{path}[{index}]"), vars)?;
            }
        }
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                interpolate(child, &join_key(path, key), vars)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn expand(input: &str, key: &str, vars: &HashMap<String, String>) -> Result<String, ConfigError> {
    let error = |message: String| ConfigError::Interpolation {
        key: key.to_owned(),
        message,
    };
    let mut output = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(position) = rest.find('$') {
        output.push_str(&rest[..position]);
        let after = &rest[position + 1..];
        if let Some(escaped) = after.strip_prefix("${") {
            output.push_str("${");
            rest = escaped;
            continue;
        }
        let Some(body) = after.strip_prefix('{') else {
            output.push('$');
            rest = after;
            continue;
        };
        let end = body
            .find('}')
            .ok_or_else(|| error("unterminated `${` reference".to_owned()))?;
        let (name, default) = match body[..end].split_once(":-") {
            Some((name, default)) => (name.trim(), Some(default)),
            None => (body[..end].trim(), None),
        };
        if !is_variable_name(name) {
            return Err(error(format!("invalid variable name `{name}`")));
        }
        match (vars.get(name), default) {
            (Some(value), Some(default)) if value.is_empty() => output.push_str(default),
            (Some(value), _) => output.push_str(value),
            (None, Some(default)) => output.push_str(default),
            (None, None) => {
                return Err(error(format!("environment variable `{name}` is not set")));
            }
        }
        rest = &body[end + 1..];
    }
    output.push_str(rest);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn vars(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn parses_dotenv_files() {
        let content = r#"
# comment
PLAIN=value
export EXPORTED = spaced value # trailing comment
DOUBLE="line\nbreak \"quoted\""
SINGLE='$literal # kept'
EMPTY=
"#;
        let pairs = parse_dotenv(content, ".env").unwrap();
        assert_eq!(
            pairs,
            [
                ("PLAIN".to_owned(), "value".to_owned()),
                ("EXPORTED".to_owned(), "spaced value".to_owned()),
                ("DOUBLE".to_owned(), "line\nbreak \"quoted\"".to_owned()),
                ("SINGLE".to_owned(), "$literal # kept".to_owned()),
                ("EMPTY".to_owned(), String::new()),
            ]
        );
    }

    #[test]
    fn reports_dotenv_errors_by_line() {
        let error = parse_dotenv("OK=1\nSECRET=\"hunter2", ".env").unwrap_err();
        let message = error.to_string();
        assert!(message.contains("line 2"), "{message}");
        assert!(!message.contains("hunter2"), "{message}");
        assert!(parse_dotenv("1BAD=x", ".env").is_err());
        assert!(parse_dotenv("novalue", ".env").is_err());
    }

    #[test]
    fn maps_prefixed_variables_to_keys() {
        let vars = vars(&[
            ("FORGE_SERVER__PORT", "8080"),
            ("FORGE_DATABASE__MAX_CONNECTIONS", "5"),
            ("FORGE_PROFILE", "production"),
            ("FORGE_BROKEN__", "x"),
            ("OTHER_SERVER__PORT", "1"),
        ]);
        assert_eq!(
            env_layer(&vars, "FORGE", "FORGE_PROFILE"),
            json!({ "server": { "port": "8080" }, "database": { "max_connections": "5" } })
        );
    }

    #[test]
    fn interpolates_variables() {
        let vars = vars(&[("DB_HOST", "db"), ("EMPTY", "")]);
        let mut value = json!({
            "url": "postgres://${DB_HOST}:${DB_PORT:-5432}/app",
            "fallback": "${EMPTY:-default}",
            "literal": "$${HOME} costs $5",
            "list": ["${DB_HOST}"],
        });
        interpolate(&mut value, "", &vars).unwrap();
        assert_eq!(
            value,
            json!({
                "url": "postgres://db:5432/app",
                "fallback": "default",
                "literal": "${HOME} costs $5",
                "list": ["db"],
            })
        );
    }

    #[test]
    fn reports_interpolation_errors_with_keys() {
        let mut value = json!({ "database": { "url": "${DATABASE_URL}" } });
        let error = interpolate(&mut value, "", &HashMap::new()).unwrap_err();
        assert_eq!(
            error.to_string(),
            "failed to interpolate `database.url`: environment variable `DATABASE_URL` is not set"
        );

        let mut value = json!({ "a": "${OPEN" });
        assert!(interpolate(&mut value, "", &HashMap::new()).is_err());
    }
}
