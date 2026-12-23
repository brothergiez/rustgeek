use std::error::Error as StdError;
use std::fmt;

use forgeapi_error::{BoxError, ForgeError, StatusCode};

/// The kind of integrity constraint a statement violated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConstraintKind {
    /// A unique or primary key constraint.
    Unique,
    /// A foreign key constraint.
    ForeignKey,
    /// A `NOT NULL` constraint.
    NotNull,
    /// A `CHECK` constraint.
    Check,
}

impl fmt::Display for ConstraintKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ConstraintKind::Unique => "unique",
            ConstraintKind::ForeignKey => "foreign key",
            ConstraintKind::NotNull => "not null",
            ConstraintKind::Check => "check",
        })
    }
}

/// A database failure.
///
/// Messages never contain bound parameter values. Converting into [`ForgeError`]
/// maps missing rows to `404`, constraint violations to `409`, an exhausted pool
/// to `503` and everything else to a sanitized `500`.
#[derive(Debug)]
#[non_exhaustive]
pub enum DbError {
    /// A connection could not be established.
    #[non_exhaustive]
    Connect {
        /// Why connecting failed.
        message: String,
        /// The underlying driver error.
        source: Option<BoxError>,
    },
    /// No connection became available within the acquire timeout.
    PoolTimedOut,
    /// The pool was closed.
    PoolClosed,
    /// A query expected a row but returned none.
    NotFound,
    /// A statement violated an integrity constraint.
    #[non_exhaustive]
    Constraint {
        /// The kind of constraint.
        kind: ConstraintKind,
        /// The constraint name, when the database reports it.
        constraint: Option<String>,
        /// The database message.
        message: String,
    },
    /// The database rejected a statement.
    #[non_exhaustive]
    Query {
        /// The database error code, such as a PostgreSQL SQLSTATE.
        code: Option<String>,
        /// The database message.
        message: String,
    },
    /// A column could not be converted into the requested type.
    #[non_exhaustive]
    Decode {
        /// The column, when known.
        column: Option<String>,
        /// Why decoding failed.
        message: String,
    },
    /// A parameter could not be converted into the column type.
    #[non_exhaustive]
    Encode {
        /// Why encoding failed.
        message: String,
    },
    /// A query builder produced an invalid statement.
    #[non_exhaustive]
    Build {
        /// What is invalid.
        message: String,
    },
    /// A migration failed or the migration history is inconsistent.
    #[non_exhaustive]
    Migration {
        /// What failed.
        message: String,
    },
    /// The configuration is invalid, such as a malformed URL.
    #[non_exhaustive]
    Config {
        /// What is invalid.
        message: String,
    },
    /// A driver or I/O failure.
    Driver(BoxError),
}

impl DbError {
    /// Creates a [`DbError::Connect`] error.
    pub fn connect(message: impl Into<String>, source: impl Into<BoxError>) -> Self {
        DbError::Connect {
            message: message.into(),
            source: Some(source.into()),
        }
    }

    /// Creates a [`DbError::Constraint`] error, for drivers.
    pub fn constraint(
        kind: ConstraintKind,
        constraint: Option<String>,
        message: impl Into<String>,
    ) -> Self {
        DbError::Constraint {
            kind,
            constraint,
            message: message.into(),
        }
    }

    /// Creates a [`DbError::Query`] error, for drivers.
    pub fn query(code: Option<String>, message: impl Into<String>) -> Self {
        DbError::Query {
            code,
            message: message.into(),
        }
    }

    /// Creates a [`DbError::Decode`] error.
    pub fn decode(column: Option<&str>, message: impl Into<String>) -> Self {
        DbError::Decode {
            column: column.map(str::to_owned),
            message: message.into(),
        }
    }

    /// Creates a [`DbError::Encode`] error.
    pub fn encode(message: impl Into<String>) -> Self {
        DbError::Encode {
            message: message.into(),
        }
    }

    /// Creates a [`DbError::Build`] error.
    pub fn build(message: impl Into<String>) -> Self {
        DbError::Build {
            message: message.into(),
        }
    }

    /// Creates a [`DbError::Config`] error.
    pub fn config(message: impl Into<String>) -> Self {
        DbError::Config {
            message: message.into(),
        }
    }

    /// Creates a [`DbError::Migration`] error.
    pub fn migration(message: impl Into<String>) -> Self {
        DbError::Migration {
            message: message.into(),
        }
    }

    /// Whether this error means a query found no row.
    pub fn is_not_found(&self) -> bool {
        matches!(self, DbError::NotFound)
    }

    /// The violated constraint kind, if this is a constraint violation.
    pub fn constraint_kind(&self) -> Option<ConstraintKind> {
        match self {
            DbError::Constraint { kind, .. } => Some(*kind),
            _ => None,
        }
    }

    /// Whether this error means a unique constraint was violated.
    pub fn is_unique_violation(&self) -> bool {
        self.constraint_kind() == Some(ConstraintKind::Unique)
    }
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DbError::Connect { message, .. } => write!(f, "failed to connect: {message}"),
            DbError::PoolTimedOut => f.write_str("timed out waiting for a database connection"),
            DbError::PoolClosed => f.write_str("the connection pool is closed"),
            DbError::NotFound => f.write_str("no row found"),
            DbError::Constraint {
                kind,
                constraint: Some(constraint),
                ..
            } => write!(f, "{kind} constraint `{constraint}` violated"),
            DbError::Constraint { kind, message, .. } => {
                write!(f, "{kind} constraint violated: {message}")
            }
            DbError::Query {
                code: Some(code),
                message,
            } => write!(f, "query failed ({code}): {message}"),
            DbError::Query { message, .. } => write!(f, "query failed: {message}"),
            DbError::Decode {
                column: Some(column),
                message,
            } => write!(f, "cannot decode column `{column}`: {message}"),
            DbError::Decode { message, .. } => write!(f, "cannot decode value: {message}"),
            DbError::Encode { message } => write!(f, "cannot encode parameter: {message}"),
            DbError::Build { message } => write!(f, "invalid query: {message}"),
            DbError::Migration { message } => write!(f, "migration failed: {message}"),
            DbError::Config { message } => write!(f, "invalid database configuration: {message}"),
            DbError::Driver(source) => write!(f, "database driver error: {source}"),
        }
    }
}

impl StdError for DbError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            DbError::Connect {
                source: Some(source),
                ..
            }
            | DbError::Driver(source) => Some(source.as_ref()),
            _ => None,
        }
    }
}

impl From<DbError> for ForgeError {
    fn from(error: DbError) -> Self {
        match error {
            DbError::NotFound => ForgeError::not_found("Resource not found"),
            DbError::Constraint {
                kind: ConstraintKind::Unique,
                ..
            } => ForgeError::conflict("Resource already exists"),
            DbError::Constraint {
                kind: ConstraintKind::ForeignKey,
                ..
            } => ForgeError::conflict("Resource is referenced by or references another resource"),
            DbError::PoolTimedOut | DbError::PoolClosed => ForgeError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "DATABASE_UNAVAILABLE",
                error.to_string(),
            ),
            error => {
                let message = error.to_string();
                ForgeError::internal(message)
                    .with_code("DATABASE_ERROR")
                    .with_source(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_to_http_errors() {
        let cases = [
            (DbError::NotFound, 404, "NOT_FOUND"),
            (
                DbError::Constraint {
                    kind: ConstraintKind::Unique,
                    constraint: Some("users_email_key".into()),
                    message: "duplicate key".into(),
                },
                409,
                "CONFLICT",
            ),
            (DbError::PoolTimedOut, 503, "DATABASE_UNAVAILABLE"),
            (
                DbError::Query {
                    code: Some("42P01".into()),
                    message: "relation \"users\" does not exist".into(),
                },
                500,
                "DATABASE_ERROR",
            ),
        ];
        for (error, status, code) in cases {
            let error = ForgeError::from(error);
            assert_eq!(error.status().as_u16(), status);
            assert_eq!(error.code(), code);
        }
    }

    #[test]
    fn server_errors_are_sanitized() {
        let error = ForgeError::from(DbError::Query {
            code: None,
            message: "relation \"secret_table\" does not exist".into(),
        });
        assert_eq!(error.public_message(), "Internal Server Error");
        assert!(error.message().contains("secret_table"));
    }
}
