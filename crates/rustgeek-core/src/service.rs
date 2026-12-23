use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::{Request, Response};

/// A pinned, boxed, `Send` future.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The contract between the HTTP transport and the application kernel.
///
/// The transport converts every incoming request into a [`Request`] and hands it to
/// a `Service`. A service is infallible: every failure must already be rendered as a
/// [`Response`].
pub trait Service: Send + Sync + 'static {
    /// Processes a single request.
    fn call(&self, request: Request) -> BoxFuture<'static, Response>;
}

impl<S: Service + ?Sized> Service for Arc<S> {
    fn call(&self, request: Request) -> BoxFuture<'static, Response> {
        (**self).call(request)
    }
}

impl<S: Service + ?Sized> Service for Box<S> {
    fn call(&self, request: Request) -> BoxFuture<'static, Response> {
        (**self).call(request)
    }
}

/// A [`Service`] implemented by an async function. Created by [`service_fn`].
#[derive(Debug, Clone, Copy)]
pub struct ServiceFn<F> {
    f: F,
}

/// Creates a [`Service`] from an async function.
///
/// ```
/// use rustgeek_core::{IntoResponse, Request, service_fn};
///
/// let service = service_fn(|_request: Request| async { "pong".into_response() });
/// ```
pub fn service_fn<F, Fut>(f: F) -> ServiceFn<F>
where
    F: Fn(Request) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Response> + Send + 'static,
{
    ServiceFn { f }
}

impl<F, Fut> Service for ServiceFn<F>
where
    F: Fn(Request) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Response> + Send + 'static,
{
    fn call(&self, request: Request) -> BoxFuture<'static, Response> {
        Box::pin((self.f)(request))
    }
}
