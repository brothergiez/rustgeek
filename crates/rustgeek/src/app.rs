use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use rustgeek_config::{Config, ConfigError};
use rustgeek_context::DEFAULT_BODY_LIMIT;
use rustgeek_controller::{BoxedHandler, Controller, ControllerRoutes, Handler};
use rustgeek_core::lifecycle::shutdown_signal;
use rustgeek_core::{
    AppState, Extensions, GeekError, GeekResult, HeaderValue, IntoResponse, Method, header,
};
use rustgeek_di::{ContainerBuilder, DiError, Lifetime};
use rustgeek_http::{Server, ServerConfig};
use rustgeek_middleware::{BoxMiddleware, Metrics, Middleware};
use rustgeek_router::{RouteError, RouteId, RouteInfo, Router};
use tokio::net::{TcpListener, ToSocketAddrs};

use crate::error_handler::{ErrorHandlerFn, ErrorResponse};
use crate::group::{RouteGroup, join_paths};
use crate::health::Health;
use crate::introspect;
use crate::kernel::{GeekService, KernelParts};
use crate::settings::{ServerSettings, TlsSettings};

/// Default time a request may take to produce a response: 30 seconds.
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The RustGeek application.
///
/// `GeekApp` collects routes, middleware, shared state and configuration. Once
/// configured, call [`GeekApp::run`] or [`GeekApp::listen`] to serve it over
/// HTTP, or [`GeekApp::into_service`] to drive it directly (for example in tests).
///
/// Route registration methods panic when a route is malformed or conflicts with an
/// existing route, so configuration mistakes surface immediately at startup. Use
/// [`GeekApp::try_route`] to handle these errors instead.
pub struct GeekApp {
    router: Router<usize>,
    endpoints: Vec<RouteEndpoint>,
    middleware: Vec<BoxMiddleware>,
    state: AppState,
    services: ContainerBuilder,
    fallback: Option<BoxedHandler>,
    error_handler: Option<ErrorHandlerFn>,
    body_limit: usize,
    request_timeout: Option<Duration>,
    server: ServerConfig,
    settings: ServerSettings,
    /// From `[server.tls]`, kept apart so that replacing the server
    /// configuration cannot drop it.
    #[cfg(feature = "tls")]
    tls: Option<rustgeek_http::TlsConfig>,
    config: Option<Arc<Config>>,
    #[cfg(feature = "openapi")]
    pub(crate) openapi: Option<rustgeek_openapi::OpenApi>,
}

/// A registered route handler together with its route-level middleware.
pub(crate) struct RouteEndpoint {
    pub(crate) handler: BoxedHandler,
    pub(crate) middleware: Vec<BoxMiddleware>,
    /// Data about the route for tooling, such as its documentation.
    pub(crate) meta: Extensions,
}

impl Default for GeekApp {
    fn default() -> Self {
        Self::new()
    }
}

macro_rules! method_routes {
    ($($(#[$doc:meta])* $name:ident => $method:ident;)*) => {
        $(
            $(#[$doc])*
            ///
            /// # Panics
            ///
            /// Panics when the path is malformed or the route is already registered.
            pub fn $name<H, Args>(&mut self, path: &str, handler: H) -> RouteBuilder<'_>
            where
                H: Handler<Args>,
                Args: 'static,
            {
                self.route(Method::$method, path, handler)
            }
        )*
    };
}

pub(crate) use method_routes;

impl GeekApp {
    /// Creates an application with default settings.
    pub fn new() -> Self {
        Self {
            router: Router::new(),
            endpoints: Vec::new(),
            middleware: Vec::new(),
            state: AppState::new(),
            services: ContainerBuilder::new(),
            fallback: None,
            error_handler: None,
            body_limit: DEFAULT_BODY_LIMIT,
            request_timeout: Some(DEFAULT_REQUEST_TIMEOUT),
            server: ServerConfig::default(),
            settings: ServerSettings::default(),
            #[cfg(feature = "tls")]
            tls: None,
            config: None,
            #[cfg(feature = "openapi")]
            openapi: None,
        }
    }

    /// Creates an application configured from `config`.
    ///
    /// The `[server]` section, described by [`ServerSettings`], sets the address
    /// used by [`GeekApp::run`], the request timeout, the body limit and the
    /// transport settings. The configuration itself is registered as shared state
    /// and as a singleton service, so handlers can read it with `State<Config>` and
    /// services can depend on `Arc<Config>`.
    ///
    /// ```no_run
    /// use rustgeek::prelude::*;
    ///
    /// #[tokio::main]
    /// async fn main() -> GeekResult<()> {
    ///     let mut app = GeekApp::from_config(Config::load()?)?;
    ///     app.get("/health", || async { "OK" });
    ///     app.run().await
    /// }
    /// ```
    pub fn from_config(config: Config) -> Result<Self, ConfigError> {
        let settings: ServerSettings = config.get_or_default("server")?;
        let config = Arc::new(config);

        let mut app = Self::new();
        app.body_limit = settings.body_limit;
        app.request_timeout = settings.request_timeout();
        app.server = settings.server_config();
        if let Some(tls) = &settings.tls {
            app.load_tls(tls)?;
        }
        app.settings = settings;
        app.state.insert_arc(Arc::clone(&config));
        app.services.instance_arc(Arc::clone(&config));
        app.config = Some(config);
        Ok(app)
    }

    #[cfg(feature = "tls")]
    fn load_tls(&mut self, tls: &TlsSettings) -> Result<(), ConfigError> {
        let tls = rustgeek_http::TlsConfig::from_pem_files(&tls.cert, &tls.key)
            .map_err(|error| ConfigError::validation(format!("server.tls: {error}")))?;
        self.tls = Some(tls);
        Ok(())
    }

    /// Failing beats serving what was meant to be HTTPS in plain text.
    #[cfg(not(feature = "tls"))]
    #[allow(clippy::unused_self)]
    fn load_tls(&mut self, _: &TlsSettings) -> Result<(), ConfigError> {
        Err(ConfigError::validation(
            "server.tls requires the `tls` feature of rustgeek",
        ))
    }

    /// The configuration the application was created from, if any.
    pub fn config(&self) -> Option<&Config> {
        self.config.as_deref()
    }

    /// The server settings, which default to `127.0.0.1:3000` without configuration.
    pub fn server_settings(&self) -> &ServerSettings {
        &self.settings
    }

    method_routes! {
        /// Registers a `GET` route. `HEAD` requests are served by the same handler.
        get => GET;
        /// Registers a `POST` route.
        post => POST;
        /// Registers a `PUT` route.
        put => PUT;
        /// Registers a `PATCH` route.
        patch => PATCH;
        /// Registers a `DELETE` route.
        delete => DELETE;
        /// Registers an `OPTIONS` route, overriding the automatic `OPTIONS` response.
        options => OPTIONS;
        /// Registers a `HEAD` route, overriding the automatic fallback to `GET`.
        head => HEAD;
    }

    /// Registers a route for an arbitrary method.
    ///
    /// # Panics
    ///
    /// Panics when the path is malformed or the route is already registered.
    pub fn route<H, Args>(&mut self, method: Method, path: &str, handler: H) -> RouteBuilder<'_>
    where
        H: Handler<Args>,
        Args: 'static,
    {
        match self.try_route(method, path, handler) {
            Ok(builder) => builder,
            Err(err) => panic!("RustGeek: {err}"),
        }
    }

    /// Registers a route, returning an error instead of panicking.
    pub fn try_route<H, Args>(
        &mut self,
        method: Method,
        path: &str,
        handler: H,
    ) -> Result<RouteBuilder<'_>, RouteError>
    where
        H: Handler<Args>,
        Args: 'static,
    {
        self.try_route_boxed(method, path, BoxedHandler::new(handler))
    }

    pub(crate) fn try_route_boxed(
        &mut self,
        method: Method,
        path: &str,
        handler: BoxedHandler,
    ) -> Result<RouteBuilder<'_>, RouteError> {
        let index = self.endpoints.len();
        let id = self.router.insert(method, path, index)?;
        self.endpoints.push(RouteEndpoint {
            handler,
            middleware: Vec::new(),
            meta: Extensions::new(),
        });
        Ok(RouteBuilder {
            router: &mut self.router,
            endpoint: &mut self.endpoints[index],
            id,
        })
    }

    /// Serves a GraphQL schema at `path`.
    ///
    /// `GET` and `POST` run queries and mutations. The same path accepts
    /// WebSocket subscriptions. A schema converts into the endpoint, and
    /// [`GraphQl`](rustgeek_graphql::GraphQl) turns the playground off or allows
    /// other page origins.
    ///
    /// Schema macros expand to the `async_graphql` crate. The application
    /// depends on `async-graphql` 7.0.17 with default features off, and builds
    /// the schema with that crate. `rustgeek::graphql` serves it.
    ///
    /// # Panics
    ///
    /// Panics when the path is malformed or the route is already registered.
    #[cfg(feature = "graphql")]
    pub fn graphql<Q, M, S>(
        &mut self,
        path: &str,
        graphql: impl Into<rustgeek_graphql::GraphQl<Q, M, S>>,
    ) -> &mut Self
    where
        Q: rustgeek_graphql::ObjectType + 'static,
        M: rustgeek_graphql::ObjectType + 'static,
        S: rustgeek_graphql::SubscriptionType + 'static,
    {
        let endpoint = std::sync::Arc::new(graphql.into());
        let get = {
            let endpoint = std::sync::Arc::clone(&endpoint);
            move |ctx: rustgeek_context::RequestContext| {
                let endpoint = std::sync::Arc::clone(&endpoint);
                async move { endpoint.handle(ctx).await }
            }
        };
        let post = {
            let endpoint = std::sync::Arc::clone(&endpoint);
            move |ctx: rustgeek_context::RequestContext| {
                let endpoint = std::sync::Arc::clone(&endpoint);
                async move { endpoint.handle(ctx).await }
            }
        };
        self.get(path, get);
        self.post(path, post);
        self
    }

    /// Registers the same handler for `GET`, `POST`, `PUT`, `PATCH`, `DELETE` and
    /// `OPTIONS`.
    ///
    /// # Panics
    ///
    /// Panics when the path is malformed or any of the routes is already registered.
    pub fn any<H, Args>(&mut self, path: &str, handler: H) -> &mut Self
    where
        H: Handler<Args>,
        Args: 'static,
    {
        for method in ANY_METHODS {
            self.route(method, path, handler.clone());
        }
        self
    }

    /// Registers a group of routes sharing a path prefix and middleware.
    ///
    /// ```
    /// use rustgeek::prelude::*;
    ///
    /// let mut app = GeekApp::new();
    /// app.group("/api", |api| {
    ///     api.middleware(from_fn(|ctx, next: Next| async move { next.run(ctx).await }));
    ///     api.get("/health", || async { "OK" });
    /// });
    /// ```
    pub fn group<F>(&mut self, prefix: &str, configure: F) -> &mut Self
    where
        F: FnOnce(&mut RouteGroup<'_>),
    {
        let mut group = RouteGroup::new(self, join_paths("", prefix));
        configure(&mut group);
        group.finish();
        self
    }

    /// Registers a [`Controller`] and its routes under the controller prefix.
    ///
    /// The controller is registered as a request-scoped service, so a new instance
    /// is injected into every request it handles. Concrete [`Injectable`](rustgeek_di::Injectable)
    /// services it depends on are registered as singletons when they are missing.
    /// Controller middleware runs inside global middleware and outside route middleware.
    ///
    /// # Panics
    ///
    /// Panics when a controller route is malformed, conflicts with an existing
    /// route, or reuses a route name.
    pub fn controller<C: Controller>(&mut self) -> &mut Self {
        C::register_dependencies(&mut self.services);
        self.services.add::<C>(Lifetime::Scoped);

        let mut routes = ControllerRoutes::<C>::new();
        C::routes(&mut routes);
        let (middleware, routes) = routes.into_parts();

        self.group(C::PREFIX, |group| {
            for middleware in middleware {
                group.middleware_boxed(middleware);
            }
            for mut route in routes {
                let meta = route.take_meta();
                let (method, path, handler, name, middleware) = route.into_parts();
                let mut builder = match group.try_route_boxed(method, &path, handler) {
                    Ok(builder) => builder,
                    Err(err) => panic!("RustGeek: {err}"),
                };
                builder.endpoint.meta = meta;
                if let Some(name) = name {
                    builder = builder.name(name);
                }
                for middleware in middleware {
                    builder = builder.middleware_boxed(middleware);
                }
            }
        });
        self
    }

    /// The dependency injection container builder.
    ///
    /// Services registered here can be injected into handlers with
    /// [`Inject`](rustgeek_controller::Inject) and into controllers. The container
    /// is built and validated when the application is finalized, so missing or
    /// circular dependencies are reported at startup.
    ///
    /// ```
    /// use std::sync::Arc;
    /// use rustgeek::prelude::*;
    ///
    /// struct Greeter;
    ///
    /// let mut app = GeekApp::new();
    /// app.services().singleton(|()| Arc::new(Greeter));
    /// app.get("/", |Inject(_greeter): Inject<Greeter>| async { "hello" });
    /// ```
    pub fn services(&mut self) -> &mut ContainerBuilder {
        &mut self.services
    }

    /// Collects request metrics and serves them to Prometheus at
    /// `GET /metrics`.
    ///
    /// Call this before adding other middleware, so that the metrics cover
    /// them too. The endpoint is public unless protected, which the returned
    /// builder allows; otherwise keep it off the internet at the proxy.
    ///
    /// ```
    /// use rustgeek::prelude::*;
    /// use rustgeek::middleware::Metrics;
    ///
    /// let mut app = GeekApp::new();
    /// app.metrics(Metrics::new());
    /// ```
    ///
    /// # Panics
    ///
    /// Panics when `GET /metrics` is already registered.
    pub fn metrics(&mut self, metrics: Metrics) -> RouteBuilder<'_> {
        self.middleware(metrics.clone());
        self.get("/metrics", move || {
            let metrics = metrics.clone();
            async move {
                let mut response = metrics.render().into_response();
                response.headers_mut().insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"),
                );
                response
            }
        })
    }

    /// Serves `GET /health`, `GET /health/live` and `GET /health/ready`; see
    /// [`health`](crate::health).
    ///
    /// Global middleware applies to them as to any route.
    ///
    /// # Panics
    ///
    /// Panics when one of the three routes is already registered.
    pub fn health(&mut self, health: Health) -> &mut Self {
        self.get("/health/live", || async { Health::live() });
        for path in ["/health", "/health/ready"] {
            let health = health.clone();
            self.get(path, move || {
                let health = health.clone();
                async move { health.ready().await }
            });
        }
        self
    }

    /// Adds global middleware, which runs for every request, including requests
    /// that match no route.
    ///
    /// Middleware runs in registration order: the first registered middleware is
    /// the outermost layer.
    pub fn middleware(&mut self, middleware: impl Middleware) -> &mut Self {
        self.middleware.push(Arc::new(middleware));
        self
    }

    /// Sets the handler used when no route matches. Defaults to a JSON
    /// `404 Not Found` response.
    pub fn fallback<H, Args>(&mut self, handler: H) -> &mut Self
    where
        H: Handler<Args>,
        Args: 'static,
    {
        self.fallback = Some(BoxedHandler::new(handler));
        self
    }

    /// Sets the application-wide error handler.
    ///
    /// Every error response passes through this handler exactly once, after all
    /// middleware ran: errors returned by handlers, extractors and middleware,
    /// unmatched routes and methods, timeouts and panics. Use it to give every
    /// error a consistent shape, to add the request ID to error bodies, or to
    /// report errors. Responses that are not errors are left untouched.
    ///
    /// The handler should not panic: it runs outside the panic boundary that
    /// protects route handlers. See [`ErrorResponse`] for an example.
    pub fn error_handler<F, R>(&mut self, handler: F) -> &mut Self
    where
        F: Fn(ErrorResponse) -> R + Send + Sync + 'static,
        R: IntoResponse,
    {
        self.error_handler = Some(Arc::new(move |error| handler(error).into_response()));
        self
    }

    /// Registers shared application state, available through the
    /// [`State`](rustgeek_controller::State) extractor.
    pub fn state<T: Send + Sync + 'static>(&mut self, value: T) -> &mut Self {
        self.state.insert(value);
        self
    }

    /// Registers already shared application state.
    pub fn state_arc<T: Send + Sync + 'static>(&mut self, value: Arc<T>) -> &mut Self {
        self.state.insert_arc(value);
        self
    }

    /// Sets the maximum size of a buffered request body. Defaults to 2 MiB.
    pub fn body_limit(&mut self, bytes: usize) -> &mut Self {
        self.body_limit = bytes;
        self
    }

    /// Sets the maximum time a request may take, including middleware, or `None`
    /// to disable the timeout. Defaults to 30 seconds. Timed-out requests receive
    /// `408 Request Timeout`.
    pub fn request_timeout(&mut self, timeout: Option<Duration>) -> &mut Self {
        self.request_timeout = timeout;
        self
    }

    /// Replaces the HTTP transport configuration.
    pub fn server_config(&mut self, config: ServerConfig) -> &mut Self {
        self.server = config;
        self
    }

    /// Iterates over the registered routes in registration order.
    pub fn routes(&self) -> impl ExactSizeIterator<Item = &RouteInfo> {
        self.router.routes()
    }

    /// Builds the URL of a named route.
    pub fn url_for(&self, name: &str, params: &[(&str, &str)]) -> Result<String, RouteError> {
        self.router.url_for(name, params)
    }

    /// The registered routes with their endpoints.
    #[cfg_attr(not(feature = "openapi"), allow(dead_code))]
    pub(crate) fn route_table(&self) -> impl Iterator<Item = (&RouteInfo, &RouteEndpoint)> {
        // Both are appended to together, so positions correspond.
        self.router.routes().zip(&self.endpoints)
    }

    /// Whether authentication middleware protects the endpoint.
    #[cfg_attr(not(feature = "openapi"), allow(dead_code))]
    pub(crate) fn is_secured(&self, endpoint: &RouteEndpoint) -> bool {
        self.middleware
            .iter()
            .chain(&endpoint.middleware)
            .any(|middleware| middleware.requires_authentication())
    }

    pub(crate) fn endpoint_count(&self) -> usize {
        self.endpoints.len()
    }

    pub(crate) fn endpoint_mut(&mut self, index: usize) -> &mut RouteEndpoint {
        &mut self.endpoints[index]
    }

    /// Finalizes the application into a [`GeekService`].
    ///
    /// # Panics
    ///
    /// Panics when the dependency injection container is invalid; use
    /// [`GeekApp::try_into_service`] to handle the error instead.
    pub fn into_service(self) -> GeekService {
        match self.try_into_service() {
            Ok(service) => service,
            Err(err) => panic!("RustGeek: {err}"),
        }
    }

    /// Finalizes the application into a [`GeekService`], building and validating
    /// the dependency injection container.
    pub fn try_into_service(mut self) -> Result<GeekService, DiError> {
        #[cfg(feature = "openapi")]
        self.serve_openapi();
        let container = self.services.build()?;
        #[cfg(feature = "jobs")]
        if let Ok(queue) = container.resolve::<crate::jobs::Queue>() {
            queue.attach_services(container.clone());
        }
        self.state.insert(container);
        Ok(GeekService::new(KernelParts {
            router: self.router,
            endpoints: self.endpoints,
            middleware: self.middleware,
            state: Arc::new(self.state),
            fallback: self.fallback,
            body_limit: self.body_limit,
            request_timeout: self.request_timeout,
            error_handler: self.error_handler,
        }))
    }

    /// Serves the application on the configured address, `127.0.0.1:3000` by
    /// default, until `Ctrl+C` or `SIGTERM`.
    pub async fn run(self) -> GeekResult<()> {
        let address = self.settings.address();
        self.listen(address).await
    }

    /// Binds to `addr` and serves the application until `Ctrl+C` or `SIGTERM`.
    pub async fn listen(self, addr: impl ToSocketAddrs) -> GeekResult<()> {
        self.listen_with_shutdown(addr, shutdown_signal()).await
    }

    /// Binds to `addr` and serves the application until `signal` resolves.
    pub async fn listen_with_shutdown<F>(
        self,
        addr: impl ToSocketAddrs,
        signal: F,
    ) -> GeekResult<()>
    where
        F: Future<Output = ()> + Send,
    {
        // Tooling only wants a description, so do not take the port.
        if let Some(path) = introspect::target() {
            return self.write_introspection(path);
        }
        let listener = TcpListener::bind(addr).await?;
        self.serve(listener, signal).await
    }

    /// Serves the application on an existing listener until `signal` resolves.
    pub async fn serve<F>(self, listener: TcpListener, signal: F) -> GeekResult<()>
    where
        F: Future<Output = ()> + Send,
    {
        if let Some(path) = introspect::target() {
            return self.write_introspection(path);
        }
        #[cfg_attr(not(feature = "tls"), allow(unused_mut))]
        let mut config = self.server.clone();
        #[cfg(feature = "tls")]
        if config.tls.is_none() {
            config.tls.clone_from(&self.tls);
        }
        let service = self.try_into_service().map_err(GeekError::from)?;
        tracing::info!(
            routes = service.route_count(),
            "starting RustGeek application"
        );
        Server::from_listener(listener, config)
            .serve_with_shutdown(service, signal)
            .await?;
        Ok(())
    }
}

pub(crate) const ANY_METHODS: [Method; 6] = [
    Method::GET,
    Method::POST,
    Method::PUT,
    Method::PATCH,
    Method::DELETE,
    Method::OPTIONS,
];

impl std::fmt::Debug for GeekApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeekApp")
            .field("routes", &self.router.len())
            .field("middleware", &self.middleware.len())
            .field("state", &self.state)
            .field("body_limit", &self.body_limit)
            .field("request_timeout", &self.request_timeout)
            .field("address", &self.settings.address())
            .finish_non_exhaustive()
    }
}

/// Returned by route registration methods to configure the new route.
pub struct RouteBuilder<'a> {
    router: &'a mut Router<usize>,
    endpoint: &'a mut RouteEndpoint,
    id: RouteId,
}

impl RouteBuilder<'_> {
    /// Names the route so its URL can be generated with [`GeekApp::url_for`].
    ///
    /// # Panics
    ///
    /// Panics when another route already uses `name`.
    pub fn name(self, name: impl Into<String>) -> Self {
        if let Err(err) = self.router.set_name(self.id, name) {
            panic!("RustGeek: {err}");
        }
        self
    }

    /// Adds middleware that only runs for this route.
    ///
    /// Route middleware runs inside global and group middleware, in registration
    /// order.
    pub fn middleware(self, middleware: impl Middleware) -> Self {
        self.middleware_boxed(Arc::new(middleware))
    }

    pub(crate) fn middleware_boxed(self, middleware: BoxMiddleware) -> Self {
        self.endpoint.middleware.push(middleware);
        self
    }

    /// Attaches data about the route for tooling, such as its documentation.
    pub fn meta<T: Clone + Send + Sync + 'static>(self, value: T) -> Self {
        self.endpoint.meta.insert(value);
        self
    }

    /// The identifier of the route in the router.
    pub fn id(&self) -> RouteId {
        self.id
    }
}

impl std::fmt::Debug for RouteBuilder<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RouteBuilder")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}
