use std::fmt;
use std::str::FromStr;

use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};

use crate::RouteError;

/// A constraint restricting the values accepted by a route parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Constraint {
    /// Any non-empty segment (`:id`).
    Any,
    /// An optionally negative decimal integer (`:id<int>`).
    Int,
    /// A non-negative decimal integer (`:id<uint>`).
    Uint,
    /// ASCII letters only (`:name<alpha>`).
    Alpha,
    /// ASCII letters and digits only (`:code<alnum>`).
    Alnum,
    /// Lowercase ASCII letters, digits and dashes (`:slug<slug>`).
    Slug,
    /// A hyphenated UUID (`:id<uuid>`).
    Uuid,
}

impl Constraint {
    /// Returns `true` when `value` satisfies the constraint.
    pub fn matches(self, value: &str) -> bool {
        if value.is_empty() {
            return false;
        }
        match self {
            Self::Any => true,
            Self::Int => {
                let digits = value.strip_prefix('-').unwrap_or(value);
                !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
            }
            Self::Uint => value.bytes().all(|b| b.is_ascii_digit()),
            Self::Alpha => value.bytes().all(|b| b.is_ascii_alphabetic()),
            Self::Alnum => value.bytes().all(|b| b.is_ascii_alphanumeric()),
            Self::Slug => value
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
            Self::Uuid => is_uuid(value),
        }
    }
}

impl FromStr for Constraint {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "int" => Self::Int,
            "uint" => Self::Uint,
            "alpha" => Self::Alpha,
            "alnum" => Self::Alnum,
            "slug" => Self::Slug,
            "uuid" => Self::Uuid,
            _ => return Err(()),
        })
    }
}

impl fmt::Display for Constraint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Any => "any",
            Self::Int => "int",
            Self::Uint => "uint",
            Self::Alpha => "alpha",
            Self::Alnum => "alnum",
            Self::Slug => "slug",
            Self::Uuid => "uuid",
        })
    }
}

fn is_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Segment {
    Static(String),
    Param {
        name: String,
        constraint: Constraint,
    },
    Wildcard(String),
}

pub(crate) fn parse_pattern(pattern: &str) -> Result<Vec<Segment>, RouteError> {
    let invalid = |reason: &str| RouteError::InvalidPattern {
        pattern: pattern.to_owned(),
        reason: reason.to_owned(),
    };

    if !pattern.starts_with('/') {
        return Err(invalid("patterns must start with '/'"));
    }

    let raw: Vec<&str> = pattern.split('/').filter(|s| !s.is_empty()).collect();
    let mut segments = Vec::with_capacity(raw.len());
    let mut names: Vec<&str> = Vec::new();

    for (index, part) in raw.iter().enumerate() {
        let segment = if let Some(rest) = part.strip_prefix(':') {
            let (name, constraint) = match rest.split_once('<') {
                Some((name, constraint)) => {
                    let constraint = constraint
                        .strip_suffix('>')
                        .ok_or_else(|| invalid("unterminated parameter constraint"))?;
                    let constraint = constraint
                        .parse()
                        .map_err(|()| invalid(&format!("unknown constraint '{constraint}'")))?;
                    (name, constraint)
                }
                None => (rest, Constraint::Any),
            };
            validate_name(name).map_err(|reason| invalid(&reason))?;
            if names.contains(&name) {
                return Err(invalid(&format!("duplicate parameter '{name}'")));
            }
            names.push(name);
            Segment::Param {
                name: name.to_owned(),
                constraint,
            }
        } else if let Some(name) = part.strip_prefix('*') {
            if index != raw.len() - 1 {
                return Err(invalid("wildcards must be the last segment"));
            }
            let name = if name.is_empty() { "wildcard" } else { name };
            validate_name(name).map_err(|reason| invalid(&reason))?;
            if names.contains(&name) {
                return Err(invalid(&format!("duplicate parameter '{name}'")));
            }
            Segment::Wildcard(name.to_owned())
        } else {
            Segment::Static((*part).to_owned())
        };
        segments.push(segment);
    }

    Ok(segments)
}

fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("parameter names must not be empty".to_owned());
    }
    if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(format!(
            "invalid parameter name '{name}': use ASCII letters, digits and '_'"
        ));
    }
    Ok(())
}

const SEGMENT: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'/')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}');

const WILDCARD: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}');

pub(crate) fn build_url(pattern: &str, params: &[(&str, &str)]) -> Result<String, RouteError> {
    let lookup = |name: &str| {
        params
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| *value)
            .ok_or_else(|| RouteError::MissingParameter(name.to_owned()))
    };

    let mut url = String::with_capacity(pattern.len());
    for segment in parse_pattern(pattern)? {
        url.push('/');
        match segment {
            Segment::Static(literal) => url.push_str(&literal),
            Segment::Param { name, constraint } => {
                let value = lookup(&name)?;
                if !constraint.matches(value) {
                    return Err(RouteError::InvalidParameter { name, constraint });
                }
                url.extend(utf8_percent_encode(value, SEGMENT));
            }
            Segment::Wildcard(name) => {
                let value = lookup(&name)?;
                url.extend(utf8_percent_encode(value.trim_start_matches('/'), WILDCARD));
            }
        }
    }

    if url.is_empty() {
        url.push('/');
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_segment_kinds() {
        let segments = parse_pattern("/users/:id<int>/files/*path").unwrap();
        assert_eq!(
            segments,
            vec![
                Segment::Static("users".into()),
                Segment::Param {
                    name: "id".into(),
                    constraint: Constraint::Int
                },
                Segment::Static("files".into()),
                Segment::Wildcard("path".into()),
            ]
        );
    }

    #[test]
    fn rejects_malformed_patterns() {
        for pattern in [
            "users",
            "/users/:",
            "/users/:id<nope>",
            "/users/:id<int",
            "/files/*path/more",
            "/a/:id/b/:id",
            "/a/:bad-name",
        ] {
            assert!(
                parse_pattern(pattern).is_err(),
                "{pattern} should be rejected"
            );
        }
    }

    #[test]
    fn constraints() {
        assert!(Constraint::Int.matches("-42"));
        assert!(!Constraint::Int.matches("-"));
        assert!(!Constraint::Uint.matches("-1"));
        assert!(Constraint::Slug.matches("hello-world-2"));
        assert!(!Constraint::Slug.matches("Hello"));
        assert!(Constraint::Uuid.matches("67e55044-10b1-426f-9247-bb680e5fe0c8"));
        assert!(!Constraint::Uuid.matches("67e55044-10b1-426f-9247-bb680e5fe0c"));
    }

    #[test]
    fn builds_urls_with_encoding() {
        let url = build_url("/search/:term", &[("term", "a b/c")]).unwrap();
        assert_eq!(url, "/search/a%20b%2Fc");
        assert_eq!(build_url("/", &[]).unwrap(), "/");
        assert!(matches!(
            build_url("/users/:id<int>", &[("id", "abc")]),
            Err(RouteError::InvalidParameter { .. })
        ));
        assert!(matches!(
            build_url("/users/:id", &[]),
            Err(RouteError::MissingParameter(_))
        ));
    }
}
