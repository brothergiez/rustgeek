use std::fmt;

use rustgeek_error::{BoxError, ForgeError};

/// Errors reported while building a container or resolving services.
#[derive(Debug)]
#[non_exhaustive]
pub enum DiError {
    /// A service depends on a type that is not registered.
    Missing {
        /// The service that needs the dependency, or `None` for a direct resolve.
        service: Option<&'static str>,
        /// The unregistered type.
        dependency: &'static str,
    },
    /// Services depend on each other in a cycle.
    Circular {
        /// The services forming the cycle; the first one is repeated at the end.
        cycle: Vec<&'static str>,
    },
    /// A singleton depends, directly or through transient services, on a
    /// request-scoped service, which would outlive its scope.
    LifetimeMismatch {
        /// The singleton or transient service.
        service: &'static str,
        /// The scoped dependency.
        dependency: &'static str,
    },
    /// A scoped service was resolved outside of a scope.
    ScopeRequired {
        /// The scoped service.
        service: &'static str,
    },
    /// A factory failed to construct a service.
    Factory {
        /// The service being constructed.
        service: &'static str,
        /// The factory error.
        source: BoxError,
    },
}

impl fmt::Display for DiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing {
                service: Some(service),
                dependency,
            } => write!(
                f,
                "`{service}` depends on `{dependency}`, which is not registered"
            ),
            Self::Missing {
                service: None,
                dependency,
            } => write!(f, "`{dependency}` is not registered"),
            Self::Circular { cycle } => {
                write!(f, "circular dependency: {}", cycle.join(" -> "))
            }
            Self::LifetimeMismatch {
                service,
                dependency,
            } => write!(
                f,
                "`{service}` cannot depend on the request-scoped `{dependency}` because it outlives the request"
            ),
            Self::ScopeRequired { service } => write!(
                f,
                "`{service}` is request-scoped and can only be resolved inside a scope"
            ),
            Self::Factory { service, source } => {
                write!(f, "failed to construct `{service}`: {source}")
            }
        }
    }
}

impl std::error::Error for DiError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Factory { source, .. } => Some(source.as_ref()),
            _ => None,
        }
    }
}

impl From<DiError> for ForgeError {
    fn from(error: DiError) -> Self {
        ForgeError::internal(error.to_string())
            .with_code("DEPENDENCY_ERROR")
            .with_source(error)
    }
}
