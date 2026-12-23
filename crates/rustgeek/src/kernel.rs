use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use rustgeek_context::RequestContext;
use rustgeek_controller::BoxedHandler;
use rustgeek_core::lifecycle::{catch_unwind_future, panic_message};
use rustgeek_core::{
    AppState, BoxFuture, ErrorInfo, ForgeError, HeaderValue, IntoResponse, MatchedRoute, Method,
    Request, Response, Service, StatusCode, header,
};
use rustgeek_di::Container;
use rustgeek_middleware::{BoxMiddleware, Endpoint, Pipeline};
use rustgeek_router::{Lookup, RouteInfo, Router};

use crate::app::RouteEndpoint;
use crate::canonical::canonicalize;
use crate::error_handler::{ErrorHandlerFn, ErrorResponse};

/// A finalized, immutable ForgeApi application.
///
/// `ForgeService` implements the core [`Service`] contract driven by the HTTP
/// transport. It is cheap to clone, and [`ForgeService::handle`] lets tests send
/// requests without opening a TCP socket.
#[derive(Clone)]
pub struct ForgeService {
    kernel: Arc<Kernel>,
}

pub(crate) struct KernelParts {
    pub(crate) router: Router<usize>,
    pub(crate) endpoints: Vec<RouteEndpoint>,
    pub(crate) middleware: Vec<BoxMiddleware>,
    pub(crate) state: Arc<AppState>,
    pub(crate) fallback: Option<BoxedHandler>,
    pub(crate) body_limit: usize,
    pub(crate) request_timeout: Option<Duration>,
    pub(crate) error_handler: Option<ErrorHandlerFn>,
}

struct Kernel {
    pipeline: Pipeline,
    routing: Arc<RoutingEndpoint>,
    state: Arc<AppState>,
    body_limit: usize,
    request_timeout: Option<Duration>,
    error_handler: Option<ErrorHandlerFn>,
}

/// The innermost layer of the global pipeline: resolves the route and runs its
/// route-level pipeline.
struct RoutingEndpoint {
    router: Router<usize>,
    routes: Vec<Pipeline>,
    fallback: Option<Pipeline>,
}

/// How much longer than the route the global middleware may take.
const TIMEOUT_GRACE: Duration = Duration::from_secs(1);

/// When the current request times out.
#[derive(Clone, Copy)]
struct Deadline(Instant);

/// Runs `call`, turning a panic or a missed deadline into an error response.
async fn guarded(call: impl Future<Output = Response>, deadline: Option<Instant>) -> Response {
    let call = catch_unwind_future(call);
    let outcome = match deadline {
        Some(deadline) => match tokio::time::timeout_at(deadline, call).await {
            Ok(outcome) => outcome,
            Err(_) => {
                return ForgeError::new(
                    StatusCode::REQUEST_TIMEOUT,
                    "REQUEST_TIMEOUT",
                    "The request took too long to process",
                )
                .into_response();
            }
        },
        None => call.await,
    };
    outcome.unwrap_or_else(|payload| {
        tracing::error!(panic = panic_message(&*payload), "request handler panicked");
        ForgeError::internal("request handler panicked").into_response()
    })
}

fn handler_endpoint(handler: BoxedHandler) -> Arc<dyn Endpoint> {
    Arc::new(move |ctx: RequestContext| handler.call(ctx))
}

impl ForgeService {
    pub(crate) fn new(parts: KernelParts) -> Self {
        let routes = parts
            .endpoints
            .into_iter()
            .map(|endpoint| Pipeline::new(endpoint.middleware, handler_endpoint(endpoint.handler)))
            .collect();
        let fallback = parts
            .fallback
            .map(|handler| Pipeline::new(Vec::new(), handler_endpoint(handler)));
        let routing = Arc::new(RoutingEndpoint {
            router: parts.router,
            routes,
            fallback,
        });

        Self {
            kernel: Arc::new(Kernel {
                pipeline: Pipeline::new(parts.middleware, routing.clone()),
                routing,
                state: parts.state,
                body_limit: parts.body_limit,
                request_timeout: parts.request_timeout,
                error_handler: parts.error_handler,
            }),
        }
    }

    /// Processes a single request in-process.
    ///
    /// ```
    /// use rustgeek::prelude::*;
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() {
    /// let mut app = ForgeApp::new();
    /// app.get("/ping", || async { "pong" });
    ///
    /// let service = app.into_service();
    /// let request = Request::builder().uri("/ping").body(Body::empty()).unwrap();
    /// let response = service.handle(request).await;
    /// assert_eq!(response.status(), StatusCode::OK);
    /// # }
    /// ```
    pub async fn handle(&self, request: Request) -> Response {
        self.kernel.clone().dispatch(request).await
    }

    /// Iterates over the registered routes.
    pub fn routes(&self) -> impl ExactSizeIterator<Item = &RouteInfo> {
        self.kernel.routing.router.routes()
    }

    /// Number of registered routes.
    pub fn route_count(&self) -> usize {
        self.kernel.routing.router.len()
    }

    /// The shared application state.
    pub fn state(&self) -> &Arc<AppState> {
        &self.kernel.state
    }

    /// The dependency injection container, to share the application's services
    /// with work outside requests, such as a background worker.
    pub fn container(&self) -> Container {
        let container = self.kernel.state.get::<Container>();
        Container::clone(&container.expect("every application has a container"))
    }
}

impl Service for ForgeService {
    fn call(&self, request: Request) -> BoxFuture<'static, Response> {
        Box::pin(self.kernel.clone().dispatch(request))
    }
}

impl std::fmt::Debug for ForgeService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ForgeService")
            .field("routes", &self.route_count())
            .field("middleware", &self.kernel.pipeline.len())
            .finish_non_exhaustive()
    }
}

impl Kernel {
    async fn dispatch(self: Arc<Self>, request: Request) -> Response {
        let Some(error_handler) = self.error_handler.clone() else {
            return self.process(request).await;
        };

        let method = request.method().clone();
        let uri = request.uri().clone();
        let response = self.process(request).await;
        match response.extensions().get::<ErrorInfo>().cloned() {
            Some(info) => error_handler(ErrorResponse::new(method, uri, info, response)),
            None => response,
        }
    }

    async fn process(self: Arc<Self>, mut request: Request) -> Response {
        if let Err(error) = canonicalize(&mut request) {
            return error.into_response();
        }
        let mut ctx = RequestContext::new(request, self.state.clone());
        ctx.set_body_limit(self.body_limit);

        // The route is held to the deadline, so that global middleware still sees
        // the response. The later one covers the middleware itself.
        let deadline = self
            .request_timeout
            .and_then(|timeout| Instant::now().checked_add(timeout));
        if let Some(deadline) = deadline {
            ctx.extensions_mut().insert(Deadline(deadline));
        }

        let pipeline = self.pipeline.clone();
        let deadline = deadline.and_then(|deadline| deadline.checked_add(TIMEOUT_GRACE));
        guarded(async move { pipeline.call(ctx).await }, deadline).await
    }
}

impl Endpoint for RoutingEndpoint {
    fn call(&self, mut ctx: RequestContext) -> BoxFuture<'static, Response> {
        let method = ctx.method().clone();
        let deadline = ctx
            .extensions()
            .get::<Deadline>()
            .map(|deadline| deadline.0);

        let response = match self.router.lookup(&method, ctx.path()) {
            Lookup::Found(found) => {
                let pipeline = self.routes[*found.value].clone();
                let route = found.route.shared_pattern();
                ctx.set_params(found.params);
                ctx.set_route(route.clone());
                return Box::pin(async move {
                    let mut response = guarded(pipeline.call(ctx), deadline).await;
                    response.extensions_mut().insert(MatchedRoute(route));
                    response
                });
            }
            Lookup::MethodNotAllowed { allowed } if method == Method::OPTIONS => {
                options_response(&allowed)
            }
            Lookup::MethodNotAllowed { allowed } => method_not_allowed(&method, &allowed),
            // `NotFound`; `Lookup` is non-exhaustive.
            _ => match &self.fallback {
                Some(fallback) => return Box::pin(guarded(fallback.call(ctx), deadline)),
                None => ForgeError::not_found(format!("No route matches {method} {}", ctx.path()))
                    .into_response(),
            },
        };

        Box::pin(std::future::ready(response))
    }
}

fn allow_header(allowed: &[Method]) -> HeaderValue {
    let list = allowed
        .iter()
        .map(Method::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    HeaderValue::from_str(&list).unwrap_or_else(|_| HeaderValue::from_static(""))
}

fn options_response(allowed: &[Method]) -> Response {
    let mut allowed = allowed.to_vec();
    allowed.push(Method::OPTIONS);
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .insert(header::ALLOW, allow_header(&allowed));
    response
}

fn method_not_allowed(method: &Method, allowed: &[Method]) -> Response {
    let mut response =
        ForgeError::method_not_allowed(format!("Method {method} is not allowed for this route"))
            .into_response();
    response
        .headers_mut()
        .insert(header::ALLOW, allow_header(allowed));
    response
}
