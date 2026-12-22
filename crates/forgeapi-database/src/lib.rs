//! The SQL database layer of ForgeApi.
//!
//! `forgeapi-database` is driver-agnostic: drivers such as `forgeapi-postgres` and
//! `forgeapi-mysql` convert between their native types and [`Value`], and result
//! rows decode into any `serde::Deserialize` type through [`FromRow`].
//!
//! ```
//! use std::sync::Arc;
//! use forgeapi_database::{FromRow, Row, Value};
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
//! # Ok::<(), forgeapi_database::DbError>(())
//! ```

mod de;
mod error;
mod row;
mod value;

pub use error::{ConstraintKind, DbError};
pub use row::{FromRow, Row};
pub use value::{Json, Value};
