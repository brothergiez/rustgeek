use crate::dialect::Dialect;
use crate::error::DbError;
use crate::value::Value;

/// A SQL statement with its bound parameters.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Statement {
    sql: String,
    params: Vec<Value>,
}

impl Statement {
    /// Creates a statement without parameters.
    pub fn new(sql: impl Into<String>) -> Self {
        Self {
            sql: sql.into(),
            params: Vec::new(),
        }
    }

    /// Creates a statement with parameters.
    pub fn with_params(sql: impl Into<String>, params: Vec<Value>) -> Self {
        Self {
            sql: sql.into(),
            params,
        }
    }

    /// The SQL text.
    pub fn sql(&self) -> &str {
        &self.sql
    }

    /// The bound parameters, in placeholder order.
    pub fn params(&self) -> &[Value] {
        &self.params
    }

    /// Appends a parameter.
    pub fn bind(&mut self, value: impl Into<Value>) -> &mut Self {
        self.params.push(value.into());
        self
    }

    /// Splits the statement into its SQL and parameters.
    pub fn into_parts(self) -> (String, Vec<Value>) {
        (self.sql, self.params)
    }
}

/// Anything that renders into a [`Statement`] for a dialect: raw SQL strings and
/// the query builders.
pub trait ToStatement {
    /// Renders the statement for `dialect`.
    fn to_statement(&self, dialect: Dialect) -> Result<Statement, DbError>;
}

impl ToStatement for Statement {
    fn to_statement(&self, _dialect: Dialect) -> Result<Statement, DbError> {
        Ok(self.clone())
    }
}

impl ToStatement for str {
    fn to_statement(&self, _dialect: Dialect) -> Result<Statement, DbError> {
        Ok(Statement::new(self))
    }
}

impl ToStatement for String {
    fn to_statement(&self, _dialect: Dialect) -> Result<Statement, DbError> {
        Ok(Statement::new(self.as_str()))
    }
}

impl<T: ToStatement + ?Sized> ToStatement for &T {
    fn to_statement(&self, dialect: Dialect) -> Result<Statement, DbError> {
        (**self).to_statement(dialect)
    }
}

/// Accumulates SQL text and parameters while rendering builders.
pub(crate) struct SqlWriter {
    dialect: Dialect,
    sql: String,
    params: Vec<Value>,
}

impl SqlWriter {
    pub(crate) fn new(dialect: Dialect) -> Self {
        Self {
            dialect,
            sql: String::new(),
            params: Vec::new(),
        }
    }

    pub(crate) fn dialect(&self) -> Dialect {
        self.dialect
    }

    pub(crate) fn push(&mut self, sql: &str) {
        self.sql.push_str(sql);
    }

    pub(crate) fn identifier(&mut self, name: &str) -> Result<(), DbError> {
        let quoted = self.dialect.quote_identifier(name, false)?;
        self.sql.push_str(&quoted);
        Ok(())
    }

    pub(crate) fn column(&mut self, name: &str) -> Result<(), DbError> {
        let quoted = self.dialect.quote_identifier(name, true)?;
        self.sql.push_str(&quoted);
        Ok(())
    }

    pub(crate) fn identifiers(&mut self, names: &[String]) -> Result<(), DbError> {
        for (index, name) in names.iter().enumerate() {
            if index > 0 {
                self.push(", ");
            }
            self.column(name)?;
        }
        Ok(())
    }

    pub(crate) fn param(&mut self, value: Value) {
        self.params.push(value);
        let placeholder = self.dialect.placeholder(self.params.len());
        self.sql.push_str(&placeholder);
    }

    /// Appends a raw fragment, replacing each `?` with the next parameter.
    pub(crate) fn raw(&mut self, sql: &str, params: &[Value]) -> Result<(), DbError> {
        let mut params = params.iter();
        for (index, part) in sql.split('?').enumerate() {
            if index > 0 {
                let value = params.next().ok_or_else(|| {
                    DbError::build("raw SQL has more `?` placeholders than parameters")
                })?;
                self.param(value.clone());
            }
            self.sql.push_str(part);
        }
        if params.next().is_some() {
            return Err(DbError::build(
                "raw SQL has fewer `?` placeholders than parameters",
            ));
        }
        Ok(())
    }

    pub(crate) fn finish(self) -> Statement {
        Statement {
            sql: self.sql,
            params: self.params,
        }
    }
}
