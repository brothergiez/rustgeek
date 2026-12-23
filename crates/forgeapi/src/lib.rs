//! # ForgeApi
//!
//! A native, modular, async-first REST API framework for Rust.
//!
//! ```no_run
//! use forgeapi::prelude::*;
//!
//! #[derive(Serialize)]
//! struct HelloResponse {
//!     message: String,
//! }
//!
//! async fn health() -> &'static str {
//!     "ForgeApi is running"
//! }
//!
//! async fn hello(Path(name): Path<String>) -> ForgeResult<Json<HelloResponse>> {
//!     Ok(Json(HelloResponse {
//!         message: format!("Hello, {}!", name),
//!     }))
//! }
//!
//! #[tokio::main]
//! async fn main() -> ForgeResult<()> {
//!     let mut app = ForgeApp::new();
//!
//!     app.get("/health", health);
//!     app.get("/hello/:name", hello);
//!
//!     app.listen("127.0.0.1:3000").await?;
//!
//!     Ok(())
//! }
//! ```
//!
//! # Architecture
//!
//! The facade assembles independent crates, each re-exported as a module:
//!
//! | Module | Crate | Responsibility |
//! |---|---|---|
//! | [`error`] | `forgeapi-error` | `ForgeError`, `ForgeResult` |
//! | [`config`] | `forgeapi-config` | layered configuration |
//! | root items | `forgeapi-core` | bodies, responses, state, lifecycle |
//! | [`router`] | `forgeapi-router` | routing engine |
//! | [`context`] | `forgeapi-context` | request context |
//! | [`controller`](mod@controller) | `forgeapi-controller` | handlers, extractors and controllers |
//! | [`middleware`] | `forgeapi-middleware` | middleware engine |
//! | [`di`] | `forgeapi-di` | dependency injection |
//! | [`validation`] | `forgeapi-validation` | request validation |
//! | root items | `forgeapi-macros` | derive and attribute macros (`macros` feature) |
//! | [`serializer`] | `forgeapi-serializer` | JSON |
//! | [`server`] | `forgeapi-http` | HTTP transport |
//! | `auth` | `forgeapi-auth` | authentication and authorization (`auth` feature) |
//! | `database` | `forgeapi-database`, `-postgres`, `-mysql`, `-mongodb` | databases (opt-in features) |
//! | `openapi` | `forgeapi-openapi` | OpenAPI documents and Swagger UI (`openapi` feature) |
//! | `testing` | `forgeapi-testing` | in-process testing (`testing` feature) |
//! | `cache` | `forgeapi-cache` | caching (`cache` feature) |
//! | `jobs` | `forgeapi-jobs` | background jobs and scheduling (`jobs` feature) |
//! | `redis` | `forgeapi-redis` | Redis cache and queue (`redis` feature) |
//! | `realtime` | `forgeapi-realtime` | server-sent events and WebSockets (`realtime` feature) |
//! | `multipart` | `forgeapi-multipart` | form uploads (`multipart` feature) |
//! | `storage` | `forgeapi-storage` | file storage (`storage` feature) |
//!
//! [`ForgeApp`] is the application kernel: it owns the route table, the shared
//! state, the service container and the configuration, and turns into a
//! [`ForgeService`] that the transport drives.

mod app;
#[cfg(feature = "auth")]
pub mod auth;
mod canonical;
#[cfg(feature = "database")]
pub mod database;
mod error_handler;
mod group;
pub mod health;
mod introspect;
mod kernel;
#[cfg(feature = "logging")]
pub mod logging;
#[cfg(feature = "openapi")]
pub mod openapi;
pub mod settings;
#[cfg(feature = "testing")]
pub mod testing;

pub use app::{ForgeApp, RouteBuilder};
pub use error_handler::ErrorResponse;
pub use group::RouteGroup;
pub use kernel::ForgeService;

pub use forgeapi_config as config;
pub use forgeapi_context as context;
pub use forgeapi_controller as controller;
pub use forgeapi_di as di;
pub use forgeapi_error as error;
pub use forgeapi_http as server;
pub use forgeapi_middleware as middleware;
pub use forgeapi_router as router;
pub use forgeapi_serializer as serializer;
pub use forgeapi_validation as validation;

#[cfg(feature = "cache")]
pub use forgeapi_cache as cache;
#[cfg(feature = "jobs")]
pub use forgeapi_jobs as jobs;
#[cfg(feature = "multipart")]
pub use forgeapi_multipart as multipart;
#[cfg(feature = "realtime")]
pub use forgeapi_realtime as realtime;
#[cfg(feature = "redis")]
pub use forgeapi_redis as redis;
#[cfg(feature = "storage")]
pub use forgeapi_storage as storage;

pub use forgeapi_core::{
    AppState, Body, BoxError, BoxFuture, Bytes, ErrorInfo, Extensions, ForgeError, ForgeResult,
    HeaderMap, HeaderName, HeaderValue, Html, IntoResponse, MatchedRoute, Method, PathParams,
    RemoteAddr, Request, Response, Service, StatusCode, Uri, Version, header, http, lifecycle,
};

#[cfg(all(feature = "macros", feature = "openapi"))]
pub use forgeapi_macros::ApiSchema;
#[cfg(feature = "macros")]
pub use forgeapi_macros::{Injectable, Validate, controller, routes};

pub use serde;
pub use serde_json;

/// Documentation is only collected with the `openapi` feature.
#[cfg(not(feature = "openapi"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __describe_route {
    ($route:ident, $($rest:tt)*) => {
        let _ = &$route;
    };
}

/// The most commonly used ForgeApi items.
///
/// ```
/// use forgeapi::prelude::*;
/// ```
pub mod prelude {
    #[cfg(feature = "openapi")]
    pub use crate::openapi::{OpenApi, OperationDoc};
    pub use crate::{ErrorResponse, ForgeApp, ForgeService};
    pub use forgeapi_config::{Config, Secret};
    pub use forgeapi_context::{RequestContext, RequestId};
    pub use forgeapi_controller::{
        Controller, ControllerRoutes, Extension, FromContext, Inject, Json, Path, Query, State,
        Valid,
    };
    pub use forgeapi_core::{
        Body, Bytes, ForgeError, ForgeResult, HeaderMap, Html, IntoResponse, Method, Request,
        Response, StatusCode, Uri,
    };
    pub use forgeapi_di::{Container, Injectable, Lifetime};
    #[cfg(all(feature = "macros", feature = "openapi"))]
    pub use forgeapi_macros::ApiSchema;
    #[cfg(feature = "macros")]
    pub use forgeapi_macros::{Injectable, Validate, controller, routes};
    pub use forgeapi_middleware::{Middleware, Next, from_fn};
    #[cfg(feature = "multipart")]
    pub use forgeapi_multipart::Multipart;
    #[cfg(feature = "realtime")]
    pub use forgeapi_realtime::{Sse, WebSocketUpgrade};
    pub use forgeapi_serializer::json;
    pub use forgeapi_validation::{Validate, ValidationErrors, Validator};
    pub use serde::{Deserialize, Serialize};
}
