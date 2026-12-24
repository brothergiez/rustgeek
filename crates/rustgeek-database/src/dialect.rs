use std::borrow::Cow;
use std::fmt;

use crate::error::DbError;

/// The SQL dialect spoken by a database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Dialect {
    /// PostgreSQL: `$1` placeholders, `"quoted"` identifiers, `RETURNING`.
    Postgres,
    /// MySQL and MariaDB: `?` placeholders, `` `quoted` `` identifiers.
    MySql,
    /// SQLite: `?` placeholders, `"quoted"` identifiers, `RETURNING`.
    Sqlite,
    /// SQL Server: `@P1` placeholders, `[quoted]` identifiers, `OUTPUT`.
    SqlServer,
}

impl Dialect {
    /// The placeholder of the parameter at `index`, starting at 1.
    pub fn placeholder(self, index: usize) -> Cow<'static, str> {
        match self {
            Dialect::Postgres => Cow::Owned(format!("${index}")),
            Dialect::MySql | Dialect::Sqlite => Cow::Borrowed("?"),
            Dialect::SqlServer => Cow::Owned(format!("@P{index}")),
        }
    }

    /// Validates and quotes an identifier such as `users` or `users.email`.
    ///
    /// Identifiers may only contain ASCII letters, digits, `_` and `$`, must not
    /// start with a digit, and may be qualified with dots. `*` is accepted as the
    /// last part when `allow_wildcard` is set.
    pub fn quote_identifier(self, name: &str, allow_wildcard: bool) -> Result<String, DbError> {
        let (open, close) = match self {
            Dialect::MySql => ('`', '`'),
            Dialect::Postgres | Dialect::Sqlite => ('"', '"'),
            Dialect::SqlServer => ('[', ']'),
        };
        let parts: Vec<&str> = name.split('.').collect();
        let mut quoted = String::with_capacity(name.len() + 2 * parts.len());
        for (index, part) in parts.iter().enumerate() {
            if index > 0 {
                quoted.push('.');
            }
            if *part == "*" && allow_wildcard && index == parts.len() - 1 {
                quoted.push('*');
                continue;
            }
            if !is_identifier(part) {
                return Err(DbError::build(format!("invalid identifier `{name}`")));
            }
            quoted.push(open);
            quoted.push_str(part);
            quoted.push(close);
        }
        Ok(quoted)
    }

    /// Whether `INSERT`, `UPDATE` and `DELETE` can return the changed rows.
    ///
    /// PostgreSQL and SQLite use `RETURNING`. SQL Server uses `OUTPUT`.
    pub fn supports_returning(self) -> bool {
        matches!(
            self,
            Dialect::Postgres | Dialect::Sqlite | Dialect::SqlServer
        )
    }

    /// The statement that starts a transaction.
    pub fn begin_transaction(self) -> &'static str {
        match self {
            Dialect::MySql => "START TRANSACTION",
            Dialect::Postgres | Dialect::Sqlite => "BEGIN",
            Dialect::SqlServer => "BEGIN TRANSACTION",
        }
    }
}

impl fmt::Display for Dialect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Dialect::Postgres => "PostgreSQL",
            Dialect::MySql => "MySQL",
            Dialect::Sqlite => "SQLite",
            Dialect::SqlServer => "SQL Server",
        })
    }
}

fn is_identifier(part: &str) -> bool {
    let mut chars = part.chars();
    matches!(chars.next(), Some(first) if first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_placeholders() {
        assert_eq!(Dialect::Postgres.placeholder(3), "$3");
        assert_eq!(Dialect::MySql.placeholder(3), "?");
        assert_eq!(Dialect::SqlServer.placeholder(3), "@P3");
    }

    #[test]
    fn quotes_identifiers() {
        assert_eq!(
            Dialect::Postgres
                .quote_identifier("users.email", false)
                .unwrap(),
            r#""users"."email""#
        );
        assert_eq!(
            Dialect::MySql.quote_identifier("users.*", true).unwrap(),
            "`users`.*"
        );
        assert_eq!(
            Dialect::SqlServer
                .quote_identifier("users.email", false)
                .unwrap(),
            "[users].[email]"
        );
        for invalid in ["", "1abc", "a b", "a;DROP", "a\"b", "a.", "*"] {
            assert!(
                Dialect::Postgres.quote_identifier(invalid, false).is_err(),
                "{invalid}"
            );
        }
    }
}
