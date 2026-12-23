use std::error::Error;
use std::fmt;

use rustgeek_core::Method;

use crate::Constraint;

/// Errors raised while registering routes or generating URLs.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RouteError {
    /// The route pattern is malformed.
    InvalidPattern {
        /// The offending pattern.
        pattern: String,
        /// Why the pattern was rejected.
        reason: String,
    },
    /// A route with the same method and pattern is already registered.
    Conflict {
        /// HTTP method of the conflicting route.
        method: Method,
        /// The conflicting pattern.
        pattern: String,
    },
    /// The pattern names a parameter differently from an existing route at the same
    /// position, which would make the parameter name ambiguous.
    ConflictingParameter {
        /// The offending pattern.
        pattern: String,
        /// The parameter name already registered at this position.
        existing: String,
        /// The parameter name used by the new pattern.
        new: String,
    },
    /// Another route already uses this name.
    DuplicateName(String),
    /// No route has this name.
    UnknownName(String),
    /// The route identifier does not belong to this router.
    UnknownRoute,
    /// A parameter required to build a URL was not provided.
    MissingParameter(String),
    /// A parameter value does not satisfy the route constraint.
    InvalidParameter {
        /// Parameter name.
        name: String,
        /// The constraint that was violated.
        constraint: Constraint,
    },
}

impl fmt::Display for RouteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPattern { pattern, reason } => {
                write!(f, "invalid route pattern '{pattern}': {reason}")
            }
            Self::Conflict { method, pattern } => {
                write!(f, "route '{method} {pattern}' is already registered")
            }
            Self::ConflictingParameter {
                pattern,
                existing,
                new,
            } => write!(
                f,
                "route '{pattern}' names parameter ':{new}' but an existing route uses \
                 ':{existing}' at the same position; use the same name"
            ),
            Self::DuplicateName(name) => write!(f, "route name '{name}' is already in use"),
            Self::UnknownName(name) => write!(f, "no route is named '{name}'"),
            Self::UnknownRoute => f.write_str("route does not belong to this router"),
            Self::MissingParameter(name) => write!(f, "missing value for parameter '{name}'"),
            Self::InvalidParameter { name, constraint } => write!(
                f,
                "value for parameter '{name}' does not satisfy the '{constraint}' constraint"
            ),
        }
    }
}

impl Error for RouteError {}
