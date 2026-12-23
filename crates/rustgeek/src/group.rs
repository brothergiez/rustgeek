use std::sync::Arc;

use rustgeek_controller::{BoxedHandler, Handler};
use rustgeek_core::Method;
use rustgeek_middleware::{BoxMiddleware, Middleware};
use rustgeek_router::RouteError;

use crate::app::{ANY_METHODS, ForgeApp, RouteBuilder, method_routes};

/// A set of routes sharing a path prefix and middleware.
///
/// Created by [`ForgeApp::group`] or [`RouteGroup::group`]. Group middleware applies
/// to every route of the group, including routes of nested groups, regardless of
/// whether it was added before or after the routes. Middleware order is always:
/// global, outer group, inner group, route.
///
/// ```
/// use rustgeek::prelude::*;
///
/// let mut app = ForgeApp::new();
/// app.group("/api/v1", |api| {
///     api.get("/users", || async { "users" });
///     api.group("/admin", |admin| {
///         admin.delete("/users/:id", || async { "deleted" });
///     });
/// });
///
/// let routes: Vec<_> = app.routes().map(|r| r.pattern().to_owned()).collect();
/// assert_eq!(routes, ["/api/v1/users", "/api/v1/admin/users/:id"]);
/// ```
pub struct RouteGroup<'a> {
    app: &'a mut ForgeApp,
    prefix: String,
    middleware: Vec<BoxMiddleware>,
    endpoints: Vec<usize>,
}

impl<'a> RouteGroup<'a> {
    pub(crate) fn new(app: &'a mut ForgeApp, prefix: String) -> Self {
        Self {
            app,
            prefix,
            middleware: Vec::new(),
            endpoints: Vec::new(),
        }
    }

    /// Applies the group middleware to the group's routes and returns their
    /// endpoint indices so an enclosing group can apply its own middleware.
    pub(crate) fn finish(self) -> Vec<usize> {
        if !self.middleware.is_empty() {
            for &index in &self.endpoints {
                let endpoint = self.app.endpoint_mut(index);
                let route_middleware = std::mem::take(&mut endpoint.middleware);
                endpoint.middleware = self
                    .middleware
                    .iter()
                    .cloned()
                    .chain(route_middleware)
                    .collect();
            }
        }
        self.endpoints
    }

    /// The full path prefix of this group.
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    method_routes! {
        /// Registers a `GET` route under the group prefix.
        get => GET;
        /// Registers a `POST` route under the group prefix.
        post => POST;
        /// Registers a `PUT` route under the group prefix.
        put => PUT;
        /// Registers a `PATCH` route under the group prefix.
        patch => PATCH;
        /// Registers a `DELETE` route under the group prefix.
        delete => DELETE;
        /// Registers an `OPTIONS` route under the group prefix.
        options => OPTIONS;
        /// Registers a `HEAD` route under the group prefix.
        head => HEAD;
    }

    /// Registers a route for an arbitrary method under the group prefix.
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
            Err(err) => panic!("ForgeApi: {err}"),
        }
    }

    /// Registers a route under the group prefix, returning an error instead of
    /// panicking.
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
        let path = join_paths(&self.prefix, path);
        let index = self.app.endpoint_count();
        let builder = self.app.try_route_boxed(method, &path, handler)?;
        self.endpoints.push(index);
        Ok(builder)
    }

    /// Registers the same handler for `GET`, `POST`, `PUT`, `PATCH`, `DELETE` and
    /// `OPTIONS` under the group prefix.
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

    /// Adds middleware to every route of this group and its nested groups.
    pub fn middleware(&mut self, middleware: impl Middleware) -> &mut Self {
        self.middleware_boxed(Arc::new(middleware))
    }

    pub(crate) fn middleware_boxed(&mut self, middleware: BoxMiddleware) -> &mut Self {
        self.middleware.push(middleware);
        self
    }

    /// Creates a nested group whose prefix is appended to this group's prefix.
    pub fn group<F>(&mut self, prefix: &str, configure: F) -> &mut Self
    where
        F: FnOnce(&mut RouteGroup<'_>),
    {
        let mut nested = RouteGroup::new(self.app, join_paths(&self.prefix, prefix));
        configure(&mut nested);
        let endpoints = nested.finish();
        self.endpoints.extend(endpoints);
        self
    }
}

impl std::fmt::Debug for RouteGroup<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RouteGroup")
            .field("prefix", &self.prefix)
            .field("routes", &self.endpoints.len())
            .field("middleware", &self.middleware.len())
            .finish_non_exhaustive()
    }
}

/// Joins a group prefix and a route path, avoiding duplicate or trailing slashes.
pub(crate) fn join_paths(prefix: &str, path: &str) -> String {
    let prefix = prefix.trim_end_matches('/');
    let path = path.trim_start_matches('/');
    match (prefix.is_empty(), path.is_empty()) {
        (true, true) => "/".to_owned(),
        (true, false) => format!("/{path}"),
        (false, true) if prefix.starts_with('/') => prefix.to_owned(),
        (false, true) => format!("/{prefix}"),
        (false, false) if prefix.starts_with('/') => format!("{prefix}/{path}"),
        (false, false) => format!("/{prefix}/{path}"),
    }
}

#[cfg(test)]
mod tests {
    use super::join_paths;

    #[test]
    fn joins_paths() {
        assert_eq!(join_paths("/api", "/users"), "/api/users");
        assert_eq!(join_paths("/api/", "users"), "/api/users");
        assert_eq!(join_paths("api", "/users"), "/api/users");
        assert_eq!(join_paths("/api", "/"), "/api");
        assert_eq!(join_paths("/api", ""), "/api");
        assert_eq!(join_paths("", "/users"), "/users");
        assert_eq!(join_paths("/", "/"), "/");
    }
}
