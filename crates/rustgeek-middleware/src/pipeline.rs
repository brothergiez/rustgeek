use std::fmt;
use std::future::Future;
use std::sync::Arc;

use rustgeek_context::RequestContext;
use rustgeek_core::{BoxFuture, IntoResponse, Response};

/// A layer wrapping request handling.
///
/// Implement this trait for reusable, configurable middleware, or use [`from_fn`]
/// for one-off closures.
///
/// ```
/// use rustgeek_context::RequestContext;
/// use rustgeek_core::{BoxFuture, HeaderValue, Response};
/// use rustgeek_middleware::{Middleware, Next};
///
/// struct PoweredBy(HeaderValue);
///
/// impl Middleware for PoweredBy {
///     fn handle<'a>(&'a self, ctx: RequestContext, next: Next) -> BoxFuture<'a, Response> {
///         Box::pin(async move {
///             let mut response = next.run(ctx).await;
///             response.headers_mut().insert("x-powered-by", self.0.clone());
///             response
///         })
///     }
/// }
/// ```
pub trait Middleware: Send + Sync + 'static {
    /// Processes a request, usually by calling [`Next::run`] exactly once.
    fn handle<'a>(&'a self, ctx: RequestContext, next: Next) -> BoxFuture<'a, Response>;

    /// Whether requests without valid credentials are rejected. Tooling such as
    /// OpenAPI generation uses it to mark protected routes.
    fn requires_authentication(&self) -> bool {
        false
    }
}

/// A shared, type-erased middleware.
pub type BoxMiddleware = Arc<dyn Middleware>;

impl<M: Middleware + ?Sized> Middleware for Arc<M> {
    fn handle<'a>(&'a self, ctx: RequestContext, next: Next) -> BoxFuture<'a, Response> {
        (**self).handle(ctx, next)
    }

    fn requires_authentication(&self) -> bool {
        (**self).requires_authentication()
    }
}

/// The innermost layer of a pipeline, typically a route handler.
pub trait Endpoint: Send + Sync + 'static {
    /// Produces the response for a request.
    fn call(&self, ctx: RequestContext) -> BoxFuture<'static, Response>;
}

impl<F> Endpoint for F
where
    F: Fn(RequestContext) -> BoxFuture<'static, Response> + Send + Sync + 'static,
{
    fn call(&self, ctx: RequestContext) -> BoxFuture<'static, Response> {
        self(ctx)
    }
}

/// The remainder of a middleware pipeline.
pub struct Next {
    chain: Arc<[BoxMiddleware]>,
    index: usize,
    endpoint: Arc<dyn Endpoint>,
}

impl Next {
    /// Runs the remaining middleware and the endpoint.
    pub async fn run(mut self, ctx: RequestContext) -> Response {
        match self.chain.get(self.index).cloned() {
            Some(middleware) => {
                self.index += 1;
                middleware.handle(ctx, self).await
            }
            None => self.endpoint.call(ctx).await,
        }
    }
}

impl fmt::Debug for Next {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Next")
            .field("remaining", &(self.chain.len() - self.index))
            .finish_non_exhaustive()
    }
}

/// An immutable chain of middleware in front of an endpoint.
#[derive(Clone)]
pub struct Pipeline {
    chain: Arc<[BoxMiddleware]>,
    endpoint: Arc<dyn Endpoint>,
}

impl Pipeline {
    /// Builds a pipeline. `chain[0]` is the outermost middleware.
    pub fn new(chain: impl Into<Arc<[BoxMiddleware]>>, endpoint: Arc<dyn Endpoint>) -> Self {
        Self {
            chain: chain.into(),
            endpoint,
        }
    }

    /// Number of middleware layers.
    pub fn len(&self) -> usize {
        self.chain.len()
    }

    /// Returns `true` when the pipeline has no middleware.
    pub fn is_empty(&self) -> bool {
        self.chain.is_empty()
    }
}

impl Endpoint for Pipeline {
    fn call(&self, ctx: RequestContext) -> BoxFuture<'static, Response> {
        if self.chain.is_empty() {
            return self.endpoint.call(ctx);
        }
        let next = Next {
            chain: self.chain.clone(),
            index: 0,
            endpoint: self.endpoint.clone(),
        };
        Box::pin(next.run(ctx))
    }
}

impl fmt::Debug for Pipeline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pipeline")
            .field("middleware", &self.chain.len())
            .finish_non_exhaustive()
    }
}

/// Middleware created from an async closure. See [`from_fn`].
#[derive(Clone)]
pub struct FromFn<F> {
    f: F,
}

/// Creates middleware from an async closure taking the context and [`Next`].
///
/// The closure may return any [`IntoResponse`] type.
pub fn from_fn<F, Fut, R>(f: F) -> FromFn<F>
where
    F: Fn(RequestContext, Next) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: IntoResponse,
{
    FromFn { f }
}

impl<F, Fut, R> Middleware for FromFn<F>
where
    F: Fn(RequestContext, Next) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: IntoResponse,
{
    fn handle<'a>(&'a self, ctx: RequestContext, next: Next) -> BoxFuture<'a, Response> {
        let future = (self.f)(ctx, next);
        Box::pin(async move { future.await.into_response() })
    }
}

impl<F> fmt::Debug for FromFn<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FromFn")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustgeek_core::{Body, Request, StatusCode};
    use std::sync::Mutex;

    fn context() -> RequestContext {
        RequestContext::from_request(Request::new(Body::empty()))
    }

    fn recorder(log: Arc<Mutex<Vec<String>>>, name: &'static str) -> BoxMiddleware {
        Arc::new(from_fn(move |ctx, next: Next| {
            let log = log.clone();
            async move {
                log.lock().unwrap().push(format!("before {name}"));
                let response = next.run(ctx).await;
                log.lock().unwrap().push(format!("after {name}"));
                response
            }
        }))
    }

    fn endpoint(log: Arc<Mutex<Vec<String>>>) -> Arc<dyn Endpoint> {
        Arc::new(
            move |_ctx: RequestContext| -> BoxFuture<'static, Response> {
                log.lock().unwrap().push("handler".into());
                Box::pin(async { "ok".into_response() })
            },
        )
    }

    #[tokio::test]
    async fn runs_middleware_in_onion_order() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let pipeline = Pipeline::new(
            vec![recorder(log.clone(), "a"), recorder(log.clone(), "b")],
            endpoint(log.clone()),
        );

        let response = pipeline.call(context()).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            *log.lock().unwrap(),
            ["before a", "before b", "handler", "after b", "after a"]
        );
    }

    #[tokio::test]
    async fn middleware_can_short_circuit() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let deny: BoxMiddleware =
            Arc::new(from_fn(|_ctx, _next: Next| async { StatusCode::FORBIDDEN }));
        let pipeline = Pipeline::new(
            vec![recorder(log.clone(), "outer"), deny],
            endpoint(log.clone()),
        );

        let response = pipeline.call(context()).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(*log.lock().unwrap(), ["before outer", "after outer"]);
    }

    #[tokio::test]
    async fn empty_pipelines_call_the_endpoint_directly() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let pipeline = Pipeline::new(Vec::new(), endpoint(log.clone()));
        assert!(pipeline.is_empty());
        pipeline.call(context()).await;
        assert_eq!(*log.lock().unwrap(), ["handler"]);
    }
}
