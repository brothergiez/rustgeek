//! The SQL database layer of RustGeek.
//!
//! `rustgeek-database` is driver-agnostic: drivers such as `rustgeek-postgres` and
//! `rustgeek-mysql` convert between their native types and [`Value`], and result
//! rows decode into any `serde::Deserialize` type through [`FromRow`].
//!
//! ```
//! use std::sync::Arc;
//! use rustgeek_database::{FromRow, Row, Value};
//! use serde::Deserialize;
//!
//! #[derive(Deserialize)]
//! struct User {
//!     id: i64,
//!     email: String,
//! }
//!
//! let columns: Arc<[String]> = Arc::from(["id".to_owned(), "email".to_owned()]);
//! let row = Row::new(columns, vec![Value::Int(1), Value::from("ana@example.com")]);
//! let user = User::from_row(row)?;
//! assert_eq!(user.email, "ana@example.com");
//! # Ok::<(), rustgeek_database::DbError>(())
//! ```

mod builder;
mod database;
mod de;
mod dialect;
pub mod driver;
mod error;
mod expr;
pub mod migrate;
mod pool;
mod row;
pub mod seed;
mod statement;
#[cfg(test)]
mod testing;
#[doc(hidden)]
pub mod time;
mod value;

pub use builder::{Delete, Insert, Order, Select, Update};
pub use database::{Database, DatabaseStatistics, Query, Transaction};
pub use dialect::Dialect;
pub use driver::ExecResult;
pub use error::{ConstraintKind, DbError};
pub use expr::{Column, Expr, col};
pub use migrate::{Migration, Migrator};
pub use pool::{Pool, PoolOptions, PooledConnection};
pub use row::{FromRow, Row};
pub use seed::{Seed, Seeder};
pub use statement::{Statement, ToStatement};
pub use value::{Json, Value};
