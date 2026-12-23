//! The contract between ForgeApi and database drivers.
//!
//! A driver crate implements [`Driver`], which opens [`Connection`]s. Everything
//! else, including pooling, transactions, query building, row decoding and
//! migrations, is provided by `rustgeek-database` on top of these two traits.

use std::future::Future;
use std::pin::Pin;

use crate::dialect::Dialect;
use crate::error::DbError;
use crate::row::Row;
use crate::statement::Statement;

/// A boxed, `Send` future, as returned by driver methods.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The outcome of a statement that returns no rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExecResult {
    rows_affected: u64,
    last_insert_id: Option<u64>,
}

impl ExecResult {
    /// Creates a result.
    pub fn new(rows_affected: u64, last_insert_id: Option<u64>) -> Self {
        Self {
            rows_affected,
            last_insert_id,
        }
    }

    /// Number of rows inserted, updated or deleted.
    pub fn rows_affected(&self) -> u64 {
        self.rows_affected
    }

    /// The generated key of the last inserted row, for databases that report it,
    /// such as MySQL. Use `RETURNING` with PostgreSQL.
    pub fn last_insert_id(&self) -> Option<u64> {
        self.last_insert_id
    }
}

/// An open database connection.
///
/// Statements use the placeholder syntax of the driver's [`Dialect`]. Drivers
/// should prepare and cache statements per connection.
pub trait Connection: Send + 'static {
    /// Runs a statement and returns its rows.
    fn query<'a>(
        &'a mut self,
        statement: &'a Statement,
    ) -> BoxFuture<'a, Result<Vec<Row>, DbError>>;

    /// Runs a statement and returns the number of affected rows.
    fn execute<'a>(
        &'a mut self,
        statement: &'a Statement,
    ) -> BoxFuture<'a, Result<ExecResult, DbError>>;

    /// Runs one or more `;`-separated statements without parameters, such as
    /// migrations or transaction control.
    fn batch<'a>(&'a mut self, sql: &'a str) -> BoxFuture<'a, Result<(), DbError>>;

    /// Checks that the connection is still usable.
    fn ping(&mut self) -> BoxFuture<'_, Result<(), DbError>>;

    /// Whether the connection is known to be closed or broken.
    fn is_closed(&self) -> bool;
}

/// Opens connections to a database.
pub trait Driver: Send + Sync + 'static {
    /// A short name for logs, such as `postgres`.
    fn name(&self) -> &'static str;

    /// The SQL dialect of the database.
    fn dialect(&self) -> Dialect;

    /// Opens a new connection.
    fn connect(&self) -> BoxFuture<'_, Result<Box<dyn Connection>, DbError>>;
}
