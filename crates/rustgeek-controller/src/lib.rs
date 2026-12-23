//! Handler abstraction and typed request extraction for RustGeek.
//!
//! A handler is any async function whose arguments implement [`FromContext`] and
//! whose output implements [`IntoResponse`](rustgeek_core::IntoResponse):
//!
//! ```
//! use rustgeek_controller::{BoxedHandler, Path, Query};
//! use serde::Deserialize;
//!
//! #[derive(Deserialize)]
//! struct Paging { page: Option<u32> }
//!
//! async fn list_posts(Path(user): Path<String>, Query(paging): Query<Paging>) -> String {
//!     format!("posts of {user}, page {}", paging.page.unwrap_or(1))
//! }
//!
//! let handler = BoxedHandler::new(list_posts);
//! ```
//!
//! Extractors run in argument order. Extractors that consume the request body
//! ([`Json`], `Bytes`, `String`, `Body`) must come last, and only one of them may be
//! used per handler.
//!
//! Handlers can also be grouped into [`Controller`]s, which are constructed per
//! request by the dependency injection container, and services can be injected
//! into any handler with [`Inject`].

mod controller;
mod extract;
mod handler;
mod inject;
mod path;
mod valid;

pub use controller::{Controller, ControllerDefinition, ControllerRoute, ControllerRoutes};
pub use extract::{Extension, FromContext, Path, Query, State};
pub use handler::{BoxedHandler, Handler};
pub use inject::{Inject, request_scope};
pub use path::PathDeserializer;
pub use rustgeek_context::RequestId;
pub use rustgeek_serializer::Json;
pub use valid::{Valid, ValidatedExtractor};
