//! Middleware engine for ForgeApi.
//!
//! A [`Middleware`] receives the [`RequestContext`](forgeapi_context::RequestContext)
//! and a [`Next`] handle to the rest
//! of the pipeline. It can:
//!
//! - run code before the request continues (authentication, request ids, ...),
//! - short-circuit by returning a response without calling [`Next::run`],
//! - inspect or modify the response after the inner layers ran (logging, headers),
//! - intercept errors through the [`ErrorInfo`](forgeapi_core::ErrorInfo) response
//!   extension.
//!
//! Middleware executes in a deterministic order: the first registered middleware is
//! the outermost layer, so it runs first on the way in and last on the way out.
//!
//! Built-in middleware:
//!
//! - [`RequestIdMiddleware`]: assigns and propagates request ids.
//! - [`Logger`]: structured request logging with `tracing`.
//! - [`Metrics`]: request metrics in the Prometheus format.
//! - [`SecurityHeaders`]: secure default response headers.
//! - [`Cors`]: cross-origin resource sharing, including preflight requests.
//! - [`CrossOriginProtection`]: protection against cross-site request forgery.
//! - [`RateLimit`]: per-client request limits.
//! - [`BodyLimit`]: a different request body limit for some routes.
//!
//! ```
//! use forgeapi_core::{IntoResponse, StatusCode};
//! use forgeapi_middleware::{Next, from_fn};
//!
//! let maintenance = from_fn(|ctx, next: Next| async move {
//!     if ctx.header("x-maintenance").is_some() {
//!         return StatusCode::SERVICE_UNAVAILABLE.into_response();
//!     }
//!     next.run(ctx).await
//! });
//! ```

mod body_limit;
mod cors;
mod cross_origin;
mod logger;
mod metrics;
mod pipeline;
mod rate_limit;
mod request_id;
mod security;

pub use body_limit::BodyLimit;
pub use cors::Cors;
pub use cross_origin::CrossOriginProtection;
pub use logger::Logger;
pub use metrics::Metrics;
pub use pipeline::{BoxMiddleware, Endpoint, FromFn, Middleware, Next, Pipeline, from_fn};
pub use rate_limit::RateLimit;
pub use request_id::{REQUEST_ID_HEADER, RequestIdMiddleware, generate_request_id};
pub use security::SecurityHeaders;
