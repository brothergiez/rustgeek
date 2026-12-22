use std::sync::Arc;
use std::time::Duration;

use forgeapi_context::RequestContext;
use forgeapi_controller::BoxedHandler;
use forgeapi_core::lifecycle::{catch_unwind_future, panic_message};
use forgeapi_core::{
    AppState, BoxFuture, ForgeError, HeaderValue, IntoResponse, Method, PathParams, Request,
    Response, Service, StatusCode, header,
};
use forgeapi_router::{Lookup, RouteInfo, Router};

/// A finalized, immutable ForgeApi application.
///
/// `ForgeService` implements the core [`Service`] contract driven by the HTTP
/// transport. It is cheap to clone, and [`ForgeService::handle`] lets tests send
/// requests without opening a TCP socket.
#[derive(Clone)]
pub struct ForgeService {
    kernel: Arc<Kernel>,
}

pub(crate) struct Kernel {
    pub(crate) router: Router<BoxedHandler>,
    pub(crate) state: Arc<AppState>,
    pub(crate) fallback: Option<BoxedHandler>,
    pub(crate) body_limit: usize,
    pub(crate) request_timeout: Option<Duration>,
}

impl ForgeService {
    pub(crate) fn new(kernel: Kernel) -> Self {
        Self {
            kernel: Arc::new(kernel),
        }
    }

    /// Processes a single request in-process.
    ///
    /// ```
    /// use forgeapi::prelude::*;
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
        self.kernel.router.routes()
    }

    /// Number of registered routes.
    pub fn route_count(&self) -> usize {
        self.kernel.router.len()
    }

    /// The shared application state.
    pub fn state(&self) -> &Arc<AppState> {
        &self.kernel.state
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
            .field("routes", &self.kernel.router.len())
            .finish_non_exhaustive()
    }
}

impl Kernel {
    async fn dispatch(self: Arc<Self>, request: Request) -> Response {
        let method = request.method().clone();

        let (handler, params, route) = match self.router.lookup(&method, request.uri().path()) {
            Lookup::Found(found) => (
                found.value.clone(),
                found.params,
                Some(found.route.shared_pattern()),
            ),
            Lookup::MethodNotAllowed { allowed } if method == Method::OPTIONS => {
                return options_response(&allowed);
            }
            Lookup::MethodNotAllowed { allowed } => {
                return method_not_allowed(&method, &allowed);
            }
            Lookup::NotFound => match &self.fallback {
                Some(fallback) => (fallback.clone(), PathParams::new(), None),
                None => {
                    return ForgeError::not_found(format!(
                        "No route matches {method} {}",
                        request.uri().path()
                    ))
                    .into_response();
                }
            },
        };

        let mut ctx = RequestContext::new(request, self.state.clone());
        ctx.set_params(params);
        ctx.set_body_limit(self.body_limit);
        if let Some(route) = route {
            ctx.set_route(route);
        }

        let call = catch_unwind_future(handler.call(ctx));
        let outcome = match self.request_timeout {
            Some(timeout) => match tokio::time::timeout(timeout, call).await {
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
