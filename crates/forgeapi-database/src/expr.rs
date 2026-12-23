use crate::error::DbError;
use crate::statement::SqlWriter;
use crate::value::Value;

/// A boolean SQL condition, used in `WHERE` clauses.
///
/// Build conditions from [`col`] and combine them with [`Expr::and`],
/// [`Expr::or`] and [`Expr::not`]. Values are always sent as parameters.
///
/// ```
/// use forgeapi_database::{Dialect, Select, ToStatement, col};
///
/// let query = Select::from("users")
///     .filter(col("age").gte(18).and(col("country").is_in(["ID", "SG"])));
/// let statement = query.to_statement(Dialect::Postgres)?;
/// assert_eq!(
///     statement.sql(),
///     r#"SELECT * FROM "users" WHERE ("age" >= $1 AND "country" IN ($2, $3))"#
/// );
/// # Ok::<(), forgeapi_database::DbError>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Expr(Kind);

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Compare {
        column: String,
        op: &'static str,
        value: Value,
    },
    Null {
        column: String,
        negated: bool,
    },
    In {
        column: String,
        values: Vec<Value>,
        negated: bool,
    },
    Between {
        column: String,
        low: Value,
        high: Value,
    },
    And(Vec<Expr>),
    Or(Vec<Expr>),
    Not(Box<Expr>),
    Raw {
        sql: String,
        params: Vec<Value>,
    },
}

/// Starts a condition on `column`, such as `col("email").eq(email)`.
pub fn col(column: impl Into<String>) -> Column {
    Column(column.into())
}

/// A column reference, from which conditions are built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column(String);

impl Column {
    fn compare(self, op: &'static str, value: impl Into<Value>) -> Expr {
        Expr(Kind::Compare {
            column: self.0,
            op,
            value: value.into(),
        })
    }

    /// `column = value`, or `column IS NULL` when the value is null.
    pub fn eq(self, value: impl Into<Value>) -> Expr {
        self.compare("=", value)
    }

    /// `column <> value`, or `column IS NOT NULL` when the value is null.
    pub fn ne(self, value: impl Into<Value>) -> Expr {
        self.compare("<>", value)
    }

    /// `column < value`.
    pub fn lt(self, value: impl Into<Value>) -> Expr {
        self.compare("<", value)
    }

    /// `column <= value`.
    pub fn lte(self, value: impl Into<Value>) -> Expr {
        self.compare("<=", value)
    }

    /// `column > value`.
    pub fn gt(self, value: impl Into<Value>) -> Expr {
        self.compare(">", value)
    }

    /// `column >= value`.
    pub fn gte(self, value: impl Into<Value>) -> Expr {
        self.compare(">=", value)
    }

    /// `column LIKE pattern`.
    pub fn like(self, pattern: impl Into<Value>) -> Expr {
        self.compare("LIKE", pattern)
    }

    /// `column NOT LIKE pattern`.
    pub fn not_like(self, pattern: impl Into<Value>) -> Expr {
        self.compare("NOT LIKE", pattern)
    }

    /// `column IS NULL`.
    pub fn is_null(self) -> Expr {
        Expr(Kind::Null {
            column: self.0,
            negated: false,
        })
    }

    /// `column IS NOT NULL`.
    pub fn is_not_null(self) -> Expr {
        Expr(Kind::Null {
            column: self.0,
            negated: true,
        })
    }

    /// `column IN (...)`. An empty list matches nothing.
    pub fn is_in<V: Into<Value>>(self, values: impl IntoIterator<Item = V>) -> Expr {
        Expr(Kind::In {
            column: self.0,
            values: values.into_iter().map(Into::into).collect(),
            negated: false,
        })
    }

    /// `column NOT IN (...)`. An empty list matches everything.
    pub fn not_in<V: Into<Value>>(self, values: impl IntoIterator<Item = V>) -> Expr {
        Expr(Kind::In {
            column: self.0,
            values: values.into_iter().map(Into::into).collect(),
            negated: true,
        })
    }

    /// `column BETWEEN low AND high`.
    pub fn between(self, low: impl Into<Value>, high: impl Into<Value>) -> Expr {
        Expr(Kind::Between {
            column: self.0,
            low: low.into(),
            high: high.into(),
        })
    }
}

impl Expr {
    /// A raw SQL condition. Each `?` is replaced with the next parameter, in the
    /// placeholder syntax of the dialect.
    ///
    /// Never build `sql` from user input: pass user input as parameters.
    pub fn raw(sql: impl Into<String>, params: impl IntoIterator<Item = Value>) -> Expr {
        Expr(Kind::Raw {
            sql: sql.into(),
            params: params.into_iter().collect(),
        })
    }

    /// Both conditions.
    pub fn and(self, other: Expr) -> Expr {
        match self.0 {
            Kind::And(mut all) => {
                all.push(other);
                Expr(Kind::And(all))
            }
            kind => Expr(Kind::And(vec![Expr(kind), other])),
        }
    }

    /// Either condition.
    pub fn or(self, other: Expr) -> Expr {
        match self.0 {
            Kind::Or(mut any) => {
                any.push(other);
                Expr(Kind::Or(any))
            }
            kind => Expr(Kind::Or(vec![Expr(kind), other])),
        }
    }

    /// The negated condition.
    #[allow(clippy::should_implement_trait)]
    pub fn not(self) -> Expr {
        Expr(Kind::Not(Box::new(self)))
    }

    /// All of the conditions. An empty list matches everything.
    pub fn all(conditions: impl IntoIterator<Item = Expr>) -> Expr {
        Expr(Kind::And(conditions.into_iter().collect()))
    }

    /// Any of the conditions. An empty list matches nothing.
    pub fn any(conditions: impl IntoIterator<Item = Expr>) -> Expr {
        Expr(Kind::Or(conditions.into_iter().collect()))
    }

    /// Whether every row matches whatever it contains, as for an empty
    /// [`Expr::all`] or `not_in` of nothing.
    pub(crate) fn matches_everything(&self) -> bool {
        match &self.0 {
            Kind::In {
                values, negated, ..
            } => *negated && values.is_empty(),
            Kind::And(all) => all.iter().all(Expr::matches_everything),
            Kind::Or(any) => any.iter().any(Expr::matches_everything),
            Kind::Not(inner) => inner.matches_nothing(),
            _ => false,
        }
    }

    fn matches_nothing(&self) -> bool {
        match &self.0 {
            Kind::In {
                values, negated, ..
            } => !*negated && values.is_empty(),
            Kind::And(all) => all.iter().any(Expr::matches_nothing),
            Kind::Or(any) => any.iter().all(Expr::matches_nothing),
            Kind::Not(inner) => inner.matches_everything(),
            _ => false,
        }
    }

    pub(crate) fn write(&self, out: &mut SqlWriter) -> Result<(), DbError> {
        match &self.0 {
            Kind::Compare {
                column,
                op: op @ ("=" | "<>"),
                value: Value::Null,
            } => {
                out.identifier(column)?;
                out.push(if *op == "=" {
                    " IS NULL"
                } else {
                    " IS NOT NULL"
                });
            }
            Kind::Compare { column, op, value } => {
                out.identifier(column)?;
                out.push(" ");
                out.push(op);
                out.push(" ");
                out.param(value.clone());
            }
            Kind::Null { column, negated } => {
                out.identifier(column)?;
                out.push(if *negated { " IS NOT NULL" } else { " IS NULL" });
            }
            Kind::In {
                values, negated, ..
            } if values.is_empty() => out.push(if *negated { "1 = 1" } else { "1 = 0" }),
            Kind::In {
                column,
                values,
                negated,
            } => {
                out.identifier(column)?;
                out.push(if *negated { " NOT IN (" } else { " IN (" });
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        out.push(", ");
                    }
                    out.param(value.clone());
                }
                out.push(")");
            }
            Kind::Between { column, low, high } => {
                out.identifier(column)?;
                out.push(" BETWEEN ");
                out.param(low.clone());
                out.push(" AND ");
                out.param(high.clone());
            }
            Kind::And(all) => write_group(out, all, " AND ", "1 = 1")?,
            Kind::Or(any) => write_group(out, any, " OR ", "1 = 0")?,
            Kind::Not(inner) => {
                out.push("NOT (");
                inner.write(out)?;
                out.push(")");
            }
            Kind::Raw { sql, params } => {
                out.push("(");
                out.raw(sql, params)?;
                out.push(")");
            }
        }
        Ok(())
    }
}

fn write_group(
    out: &mut SqlWriter,
    exprs: &[Expr],
    separator: &str,
    empty: &str,
) -> Result<(), DbError> {
    match exprs {
        [] => out.push(empty),
        [single] => single.write(out)?,
        exprs => {
            out.push("(");
            for (index, expr) in exprs.iter().enumerate() {
                if index > 0 {
                    out.push(separator);
                }
                expr.write(out)?;
            }
            out.push(")");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialect::Dialect;

    fn render(expr: &Expr, dialect: Dialect) -> (String, Vec<Value>) {
        let mut out = SqlWriter::new(dialect);
        expr.write(&mut out).unwrap();
        out.finish().into_parts()
    }

    #[test]
    fn renders_comparisons() {
        let (sql, params) = render(
            &col("age").gte(18).and(col("name").like("A%")),
            Dialect::Postgres,
        );
        assert_eq!(sql, r#"("age" >= $1 AND "name" LIKE $2)"#);
        assert_eq!(params, vec![Value::Int(18), Value::from("A%")]);

        let (sql, _) = render(&col("deleted_at").eq(None::<String>), Dialect::MySql);
        assert_eq!(sql, "`deleted_at` IS NULL");
    }

    #[test]
    fn renders_groups() {
        let expr = col("a")
            .eq(1)
            .or(col("b").eq(2))
            .or(col("c").is_null())
            .and(col("d").between(1, 5).not());
        let (sql, params) = render(&expr, Dialect::MySql);
        assert_eq!(
            sql,
            "((`a` = ? OR `b` = ? OR `c` IS NULL) AND NOT (`d` BETWEEN ? AND ?))"
        );
        assert_eq!(params.len(), 4);
        assert_eq!(render(&Expr::all([]), Dialect::MySql).0, "1 = 1");
        assert_eq!(render(&Expr::any([]), Dialect::MySql).0, "1 = 0");
    }

    #[test]
    fn renders_lists() {
        let (sql, params) = render(&col("id").is_in([1, 2, 3]), Dialect::Postgres);
        assert_eq!(sql, r#""id" IN ($1, $2, $3)"#);
        assert_eq!(params.len(), 3);
        assert_eq!(
            render(&col("id").is_in(Vec::<i32>::new()), Dialect::Postgres).0,
            "1 = 0"
        );
        assert_eq!(
            render(&col("id").not_in(Vec::<i32>::new()), Dialect::Postgres).0,
            "1 = 1"
        );
    }

    #[test]
    fn renders_raw_fragments() {
        let expr = col("a")
            .eq(1)
            .and(Expr::raw("lower(email) = ?", [Value::from("x")]));
        assert_eq!(
            render(&expr, Dialect::Postgres).0,
            r#"("a" = $1 AND (lower(email) = $2))"#
        );

        let mut out = SqlWriter::new(Dialect::Postgres);
        assert!(Expr::raw("a = ?", []).write(&mut out).is_err());
    }

    #[test]
    fn rejects_unsafe_identifiers() {
        let mut out = SqlWriter::new(Dialect::Postgres);
        assert!(col("id; DROP TABLE users").eq(1).write(&mut out).is_err());
    }
}
