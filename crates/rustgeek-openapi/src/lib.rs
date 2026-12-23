//! OpenAPI 3.1 generation for RustGeek.
//!
//! An [`OpenApi`] turns a list of routes into a document. Request and response
//! types describe their JSON Schema through [`ApiSchema`], and routes carry an
//! [`OperationDoc`] with their inputs, outputs and descriptions.
//!
//! Applications use it through the facade's `openapi` feature, which serves the
//! document at `/openapi.json` and Swagger UI at `/docs`.

#[doc(hidden)]
pub mod docs;
mod document;
mod operation;
mod schema;

pub use document::{OpenApi, RouteDoc};
pub use operation::{DescribeInput, DescribeOutput, Operation, OperationDoc, probe};
pub use schema::{ApiSchema, Components, ObjectSchema, constraint};
pub use serde_json::{Value, json};
