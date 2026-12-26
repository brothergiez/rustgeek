//! # RustGeek
//!
//! A native, modular, async-first REST API framework for Rust.
//!
//! ```no_run
//! use rustgeek::prelude::*;
//!
//! #[derive(Serialize)]
//! struct HelloResponse {
//!     message: String,
//! }
//!
//! async fn health() -> &'static str {
//!     "RustGeek is running"
//! }
//!
//! async fn hello(Path(name): Path<String>) -> GeekResult<Json<HelloResponse>> {
//!     Ok(Json(HelloResponse {
//!         message: format!("Hello, {}!", name),
//!     }))
//! }
//!
//! #[tokio::main]
//! async fn main() -> GeekResult<()> {
//!     let mut app = GeekApp::new();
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
//! | [`error`] | `rustgeek-error` | `GeekError`, `GeekResult` |
//! | [`config`] | `rustgeek-config` | layered configuration |
//! | root items | `rustgeek-core` | bodies, responses, state, lifecycle |
//! | [`router`] | `rustgeek-router` | routing engine |
//! | [`context`] | `rustgeek-context` | request context |
//! | [`controller`](mod@controller) | `rustgeek-controller` | handlers, extractors and controllers |
//! | [`middleware`] | `rustgeek-middleware` | middleware engine |
//! | [`di`] | `rustgeek-di` | dependency injection |
//! | [`validation`] | `rustgeek-validation` | request validation |
//! | root items | `rustgeek-macros` | derive and attribute macros (`macros` feature) |
//! | [`serializer`] | `rustgeek-serializer` | JSON |
//! | [`server`] | `rustgeek-http` | HTTP transport |
//! | `http_client` | `rustgeek-http-client` | outbound HTTP requests (`http-client` feature) |
//! | `auth` | `rustgeek-auth` | authentication and authorization (`auth` feature) |
//! | `database` | `rustgeek-database`, `-postgres`, `-mysql`, `-mssql`, `-sqlite`, `-mongodb` | databases (opt-in features) |
//! | `openapi` | `rustgeek-openapi` | OpenAPI documents and Swagger UI (`openapi` feature) |
//! | `testing` | `rustgeek-testing` | in-process testing (`testing` feature) |
//! | `cache` | `rustgeek-cache` | caching (`cache` feature) |
//! | `jobs` | `rustgeek-jobs` | background jobs and scheduling (`jobs` feature) |
//! | `redis` | `rustgeek-redis` | Redis cache and queue (`redis` feature) |
//! | `kafka` | `rustgeek-kafka` | Kafka producer and consumer (`kafka` feature) |
//! | `rabbitmq` | `rustgeek-rabbitmq` | RabbitMQ publisher and consumer (`rabbitmq` feature) |
//! | `realtime` | `rustgeek-realtime` | server-sent events and WebSockets (`realtime` feature) |
//! | `graphql` | `rustgeek-graphql` | GraphQL queries, mutations and subscriptions (`graphql` feature) |
//! | `multipart` | `rustgeek-multipart` | form uploads (`multipart` feature) |
//! | `storage` | `rustgeek-storage`, `rustgeek-objects` | file storage (`storage` feature; `s3`, `azure` and `gcs` add object stores) |
//! | `mail` | `rustgeek-mail` | SMTP email (`mail` feature) |
//! | `search` | `rustgeek-search` | Meilisearch and Elasticsearch (`meilisearch`, `elasticsearch`) |
//! | `oauth` | `rustgeek-oauth` | Google and GitHub login (`oauth` feature) |
//! | `cloud` | `rustgeek-cloud` | SQS, Pub/Sub and Service Bus (`sqs`, `pubsub`, `servicebus`) |
//! | `push` | `rustgeek-push` | Firebase Cloud Messaging (`push` feature) |
//! | `pay` | `rustgeek-pay` | Stripe and Xendit (`stripe`, `xendit`) |
//! | `telemetry` | `rustgeek-telemetry` | OTLP metric export (`telemetry` feature) |
//! | `session` | `rustgeek-session` | cookie sessions (`session` feature) |
//!
//! [`GeekApp`] is the application kernel: it owns the route table, the shared
//! state, the service container and the configuration, and turns into a
//! [`GeekService`] that the transport drives.

mod app;
#[cfg(feature = "auth")]
pub mod auth;
mod canonical;
#[cfg(any(feature = "sqs", feature = "pubsub", feature = "servicebus"))]
pub mod cloud;
#[cfg(feature = "database")]
pub mod database;
mod error_handler;
mod group;
pub mod health;
mod introspect;
mod kernel;
#[cfg(feature = "logging")]
pub mod logging;
#[cfg(feature = "http-client")]
pub use rustgeek_http_client as http_client;
#[cfg(feature = "mail")]
pub use rustgeek_mail as mail;
#[cfg(feature = "oauth")]
pub use rustgeek_oauth as oauth;
#[cfg(feature = "openapi")]
pub mod openapi;
#[cfg(any(feature = "stripe", feature = "xendit"))]
pub mod pay;
#[cfg(feature = "push")]
pub use rustgeek_push as push;
#[cfg(any(feature = "meilisearch", feature = "elasticsearch"))]
pub mod search;
#[cfg(feature = "session")]
pub mod session;
pub mod settings;
#[cfg(feature = "telemetry")]
pub use rustgeek_telemetry as telemetry;
#[cfg(feature = "testing")]
pub mod testing;

pub use app::{GeekApp, RouteBuilder};
pub use error_handler::ErrorResponse;
pub use group::RouteGroup;
pub use kernel::GeekService;

pub use rustgeek_config as config;
pub use rustgeek_context as context;
pub use rustgeek_controller as controller;
pub use rustgeek_di as di;
pub use rustgeek_error as error;
pub use rustgeek_http as server;
pub use rustgeek_middleware as middleware;
pub use rustgeek_router as router;
pub use rustgeek_serializer as serializer;
pub use rustgeek_validation as validation;

#[cfg(feature = "cache")]
pub use rustgeek_cache as cache;
#[cfg(feature = "jobs")]
pub mod jobs;
#[cfg(feature = "graphql")]
pub use rustgeek_graphql as graphql;
#[cfg(feature = "kafka")]
pub use rustgeek_kafka as kafka;
#[cfg(feature = "multipart")]
pub use rustgeek_multipart as multipart;
#[cfg(feature = "rabbitmq")]
pub use rustgeek_rabbitmq as rabbitmq;
#[cfg(feature = "realtime")]
pub use rustgeek_realtime as realtime;
#[cfg(feature = "redis")]
pub use rustgeek_redis as redis;
#[cfg(feature = "storage")]
pub mod storage;

pub use rustgeek_core::{
    AppState, Body, BoxError, BoxFuture, Bytes, ErrorInfo, Extensions, GeekError, GeekResult,
    HeaderMap, HeaderName, HeaderValue, Html, IntoResponse, MatchedRoute, Method, PathParams,
    RemoteAddr, Request, Response, Service, StatusCode, Uri, Version, header, http, lifecycle,
};

#[cfg(all(feature = "macros", feature = "openapi"))]
pub use rustgeek_macros::ApiSchema;
#[cfg(feature = "macros")]
pub use rustgeek_macros::{Injectable, Validate, controller, routes};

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

/// The most commonly used RustGeek items.
///
/// ```
/// use rustgeek::prelude::*;
/// ```
pub mod prelude {
    #[cfg(feature = "openapi")]
    pub use crate::openapi::{OpenApi, OperationDoc};
    pub use crate::{ErrorResponse, GeekApp, GeekService};
    pub use rustgeek_config::{Config, Secret};
    pub use rustgeek_context::{RequestContext, RequestId};
    pub use rustgeek_controller::{
        Controller, ControllerRoutes, Extension, FromContext, Inject, Json, Path, Query, State,
        Valid,
    };
    pub use rustgeek_core::{
        Body, Bytes, GeekError, GeekResult, HeaderMap, Html, IntoResponse, Method, Request,
        Response, StatusCode, Uri,
    };
    pub use rustgeek_di::{Container, Injectable, Lifetime};
    #[cfg(all(feature = "macros", feature = "openapi"))]
    pub use rustgeek_macros::ApiSchema;
    #[cfg(feature = "macros")]
    pub use rustgeek_macros::{Injectable, Validate, controller, routes};
    pub use rustgeek_middleware::{Middleware, Next, from_fn};
    #[cfg(feature = "multipart")]
    pub use rustgeek_multipart::Multipart;
    #[cfg(feature = "realtime")]
    pub use rustgeek_realtime::{Sse, WebSocketUpgrade};
    pub use rustgeek_serializer::json;
    pub use rustgeek_validation::{Validate, ValidationErrors, Validator};
    pub use serde::{Deserialize, Serialize};
}
