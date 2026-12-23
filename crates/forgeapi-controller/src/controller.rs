use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use forgeapi_context::RequestContext;
use forgeapi_core::{Extensions, ForgeResult, Method};
use forgeapi_di::Injectable;
use forgeapi_middleware::{BoxMiddleware, Middleware};

use crate::{BoxedHandler, FromContext, Handler, request_scope};

/// A group of routes sharing a path prefix, middleware and injected dependencies.
///
/// A controller is constructed per request by the dependency injection container
/// through [`Injectable`], so it can depend on services of any lifetime. Route
/// handlers are methods taking `self: Arc<Self>` followed by any extractors:
///
/// ```
/// use std::sync::Arc;
/// use forgeapi_controller::{Controller, ControllerRoutes, Json, Path};
/// use forgeapi_core::ForgeResult;
/// use forgeapi_di::Injectable;
///
/// struct UserService;
///
/// impl UserService {
///     fn name(&self, id: u64) -> String {
///         format!("user {id}")
///     }
/// }
///
/// struct UserController {
///     users: Arc<UserService>,
/// }
///
/// impl Injectable for UserController {
///     type Dependencies = Arc<UserService>;
///
///     fn inject(users: Arc<UserService>) -> Self {
///         Self { users }
///     }
/// }
///
/// impl Controller for UserController {
///     const PREFIX: &'static str = "/users";
///
///     fn routes(routes: &mut ControllerRoutes<Self>) {
///         routes.get("/:id", Self::show).name("users.show");
///     }
/// }
///
/// impl UserController {
///     async fn show(self: Arc<Self>, Path(id): Path<u64>) -> ForgeResult<Json<String>> {
///         Ok(Json(self.users.name(id)))
///     }
/// }
/// ```
pub trait Controller: Injectable {
    /// The path prefix of every route, such as `/users`.
    const PREFIX: &'static str;

    /// Declares the controller's routes and middleware.
    fn routes(routes: &mut ControllerRoutes<Self>);
}

/// The prefix and middleware of a controller declared with `#[controller]`.
///
/// `#[routes]` uses it to implement [`Controller`]; there is no need to implement
/// it by hand.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` needs `#[controller(\"/prefix\")]` to use `#[routes]`",
    label = "add `#[controller]` to this type"
)]
pub trait ControllerDefinition: Sized {
    /// The path prefix of every route.
    const PREFIX: &'static str;

    /// The tag grouping the routes in documentation.
    const TAG: Option<&'static str> = None;

    /// Adds the controller's middleware.
    fn configure(routes: &mut ControllerRoutes<Self>);
}

/// Resolves the current request's controller instance.
impl<C: Controller> FromContext for Arc<C> {
    async fn from_context(ctx: &mut RequestContext) -> ForgeResult<Self> {
        request_scope(ctx)?.resolve::<C>().map_err(Into::into)
    }
}

/// The routes declared by a [`Controller`].
pub struct ControllerRoutes<C> {
    routes: Vec<ControllerRoute>,
    middleware: Vec<BoxMiddleware>,
    _controller: PhantomData<fn() -> C>,
}

impl<C> Default for ControllerRoutes<C> {
    fn default() -> Self {
        Self {
            routes: Vec::new(),
            middleware: Vec::new(),
            _controller: PhantomData,
        }
    }
}

macro_rules! controller_methods {
    ($($(#[$doc:meta])* $name:ident => $method:ident;)*) => {$(
        $(#[$doc])*
        pub fn $name<H, Args>(&mut self, path: &str, handler: H) -> &mut ControllerRoute
        where
            H: Handler<Args>,
            Args: 'static,
        {
            self.route(Method::$method, path, handler)
        }
    )*};
}

impl<C> ControllerRoutes<C> {
    /// Creates an empty route list.
    pub fn new() -> Self {
        Self::default()
    }

    controller_methods! {
        /// Declares a `GET` route relative to the controller prefix.
        get => GET;
        /// Declares a `POST` route relative to the controller prefix.
        post => POST;
        /// Declares a `PUT` route relative to the controller prefix.
        put => PUT;
        /// Declares a `PATCH` route relative to the controller prefix.
        patch => PATCH;
        /// Declares a `DELETE` route relative to the controller prefix.
        delete => DELETE;
        /// Declares an `OPTIONS` route relative to the controller prefix.
        options => OPTIONS;
        /// Declares a `HEAD` route relative to the controller prefix.
        head => HEAD;
    }

    /// Declares a route for an arbitrary method relative to the controller prefix.
    pub fn route<H, Args>(&mut self, method: Method, path: &str, handler: H) -> &mut ControllerRoute
    where
        H: Handler<Args>,
        Args: 'static,
    {
        self.routes.push(ControllerRoute {
            method,
            path: path.to_owned(),
            handler: BoxedHandler::new(handler),
            name: None,
            middleware: Vec::new(),
            meta: Extensions::new(),
        });
        let index = self.routes.len() - 1;
        &mut self.routes[index]
    }

    /// Adds middleware to every route of the controller.
    pub fn middleware(&mut self, middleware: impl Middleware) -> &mut Self {
        self.middleware.push(Arc::new(middleware));
        self
    }

    /// The declared routes, in declaration order.
    pub fn iter(&self) -> impl Iterator<Item = &ControllerRoute> {
        self.routes.iter()
    }

    /// Splits the declaration into controller middleware and routes.
    #[doc(hidden)]
    pub fn into_parts(self) -> (Vec<BoxMiddleware>, Vec<ControllerRoute>) {
        (self.middleware, self.routes)
    }
}

impl<C> fmt::Debug for ControllerRoutes<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ControllerRoutes")
            .field("routes", &self.routes)
            .field("middleware", &self.middleware.len())
            .finish()
    }
}

/// A route declared by a controller.
pub struct ControllerRoute {
    method: Method,
    path: String,
    handler: BoxedHandler,
    name: Option<String>,
    middleware: Vec<BoxMiddleware>,
    meta: Extensions,
}

impl ControllerRoute {
    /// Names the route for URL generation.
    pub fn name(&mut self, name: impl Into<String>) -> &mut Self {
        self.name = Some(name.into());
        self
    }

    /// Adds middleware that only runs for this route.
    pub fn middleware(&mut self, middleware: impl Middleware) -> &mut Self {
        self.middleware.push(Arc::new(middleware));
        self
    }

    /// Attaches data about the route for tooling, such as its documentation.
    pub fn meta<T: Clone + Send + Sync + 'static>(&mut self, value: T) -> &mut Self {
        self.meta.insert(value);
        self
    }

    /// Takes the data attached with [`ControllerRoute::meta`].
    #[doc(hidden)]
    pub fn take_meta(&mut self) -> Extensions {
        std::mem::take(&mut self.meta)
    }

    /// The route method.
    pub fn method(&self) -> &Method {
        &self.method
    }

    /// The route path, relative to the controller prefix.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The route name, if any.
    pub fn route_name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// Splits the route into its method, path, handler, name and middleware.
    #[doc(hidden)]
    pub fn into_parts(
        self,
    ) -> (
        Method,
        String,
        BoxedHandler,
        Option<String>,
        Vec<BoxMiddleware>,
    ) {
        (
            self.method,
            self.path,
            self.handler,
            self.name,
            self.middleware,
        )
    }
}

impl fmt::Debug for ControllerRoute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ControllerRoute")
            .field("method", &self.method)
            .field("path", &self.path)
            .field("name", &self.name)
            .field("middleware", &self.middleware.len())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forgeapi_core::{AppState, Body, Request};
    use forgeapi_di::{Container, Lifetime};
    use forgeapi_middleware::from_fn;

    struct Greeting(&'static str);

    struct HelloController {
        greeting: Arc<Greeting>,
    }

    impl Injectable for HelloController {
        type Dependencies = Arc<Greeting>;

        fn inject(greeting: Arc<Greeting>) -> Self {
            Self { greeting }
        }
    }

    impl Controller for HelloController {
        const PREFIX: &'static str = "/hello";

        fn routes(routes: &mut ControllerRoutes<Self>) {
            routes.middleware(from_fn(|ctx, next: forgeapi_middleware::Next| {
                next.run(ctx)
            }));
            routes.get("/", Self::index).name("hello.index");
            routes.post("/:name", Self::index);
        }
    }

    impl HelloController {
        async fn index(self: Arc<Self>) -> &'static str {
            self.greeting.0
        }
    }

    #[test]
    fn collects_routes() {
        let mut routes = ControllerRoutes::<HelloController>::new();
        HelloController::routes(&mut routes);
        let declared: Vec<_> = routes
            .iter()
            .map(|route| {
                (
                    route.method().clone(),
                    route.path().to_owned(),
                    route.route_name(),
                )
            })
            .collect();
        assert_eq!(
            declared,
            [
                (Method::GET, "/".to_owned(), Some("hello.index")),
                (Method::POST, "/:name".to_owned(), None),
            ]
        );
        let (middleware, routes) = routes.into_parts();
        assert_eq!((middleware.len(), routes.len()), (1, 2));
    }

    #[tokio::test]
    async fn handlers_receive_injected_controllers() {
        let mut builder = Container::builder();
        builder
            .instance(Greeting("hi"))
            .add::<HelloController>(Lifetime::Scoped);
        let mut state = AppState::new();
        state.insert(builder.build().unwrap());

        let mut routes = ControllerRoutes::<HelloController>::new();
        HelloController::routes(&mut routes);
        let (_, routes) = routes.into_parts();
        let (_, _, handler, _, _) = routes.into_iter().next().unwrap().into_parts();

        let ctx = RequestContext::new(Request::new(Body::empty()), Arc::new(state));
        let body = handler.call(ctx).await.into_body().collect().await.unwrap();
        assert_eq!(&body[..], b"hi");
    }
}
