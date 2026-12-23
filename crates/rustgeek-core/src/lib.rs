//! Core primitives of the ForgeApi framework.
//!
//! This crate defines the building blocks shared by every other ForgeApi crate:
//!
//! - [`Body`]: the request and response body, buffered or streaming.
//! - [`IntoResponse`]: conversion of handler output into a [`Response`].
//! - [`AppState`]: typed, shared, read-only application state.
//! - [`Service`]: the contract between the HTTP transport and the application kernel.
//! - [`PathParams`]: decoded route parameters.
//! - [`lifecycle`]: shutdown signals and panic isolation.
//!
//! The core is intentionally free of optional framework concerns such as databases,
//! authentication or caching.

mod body;
mod credentialed;
mod info;
pub mod lifecycle;
mod params;
mod remote;
mod response;
mod service;
mod state;

pub use body::Body;
pub use credentialed::Credentialed;
pub use info::{ErrorInfo, MatchedRoute};
pub use params::PathParams;
pub use remote::RemoteAddr;
pub use response::{Html, IntoResponse, Response};
pub use service::{BoxFuture, Service, ServiceFn, service_fn};
pub use state::AppState;

pub use bytes::Bytes;
pub use http::{
    self, Extensions, HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, Version, header,
};
pub use rustgeek_error::{BoxError, ForgeError, ForgeResult};

/// An HTTP request with a ForgeApi [`Body`].
pub type Request<B = Body> = http::Request<B>;
