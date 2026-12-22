//! Trie-based HTTP routing engine for ForgeApi.
//!
//! # Route syntax
//!
//! | Segment | Example | Matches |
//! |---|---|---|
//! | Static | `/users` | exactly `users` |
//! | Parameter | `/users/:id` | any single segment |
//! | Constrained parameter | `/users/:id<int>` | a single segment satisfying the constraint |
//! | Wildcard | `/files/*path` | one or more remaining segments |
//!
//! Supported constraints: `int`, `uint`, `alpha`, `alnum`, `slug` and `uuid`.
//!
//! # Precedence
//!
//! At every segment the router tries static children first, then parameters
//! (constrained before unconstrained), then the wildcard. If a branch fails deeper in
//! the path, the router backtracks and tries the next candidate, so the most specific
//! route always wins.
//!
//! ```
//! use forgeapi_router::{Lookup, Router};
//! use forgeapi_core::Method;
//!
//! let mut router = Router::new();
//! router.insert(Method::GET, "/users/me", "current user").unwrap();
//! router.insert(Method::GET, "/users/:id<int>", "user by id").unwrap();
//!
//! match router.lookup(&Method::GET, "/users/42") {
//!     Lookup::Found(found) => {
//!         assert_eq!(*found.value, "user by id");
//!         assert_eq!(found.params.get("id"), Some("42"));
//!     }
//!     _ => unreachable!(),
//! }
//! assert!(matches!(router.lookup(&Method::GET, "/users/abc"), Lookup::NotFound));
//! ```

mod error;
mod pattern;

use std::collections::HashMap;
use std::sync::Arc;

use forgeapi_core::{Method, PathParams};
use percent_encoding::percent_decode_str;

pub use error::RouteError;
pub use pattern::Constraint;
use pattern::{Segment, parse_pattern};

/// Identifier of a registered route, returned by [`Router::insert`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RouteId(usize);

/// Metadata describing a registered route.
#[derive(Debug, Clone)]
pub struct RouteInfo {
    method: Method,
    pattern: Arc<str>,
    name: Option<Arc<str>>,
}

impl RouteInfo {
    /// The HTTP method of the route.
    pub fn method(&self) -> &Method {
        &self.method
    }

    /// The route pattern as registered, for example `/users/:id`.
    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    /// A shared handle to the route pattern, cheap to clone into request contexts.
    pub fn shared_pattern(&self) -> Arc<str> {
        self.pattern.clone()
    }

    /// The route name, if one was assigned.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

/// The outcome of [`Router::lookup`].
#[derive(Debug)]
pub enum Lookup<'a, T> {
    /// A route matched both the path and the method.
    Found(Match<'a, T>),
    /// The path matched, but not for the requested method.
    MethodNotAllowed {
        /// Methods accepted by the matching path.
        allowed: Vec<Method>,
    },
    /// No route matched the path.
    NotFound,
}

/// A successful route match.
#[derive(Debug)]
pub struct Match<'a, T> {
    /// The endpoint registered for the route.
    pub value: &'a T,
    /// Decoded path parameters.
    pub params: PathParams,
    /// Metadata of the matched route.
    pub route: &'a RouteInfo,
}

/// A generic HTTP router mapping `(method, path)` pairs to endpoints of type `T`.
#[derive(Debug)]
pub struct Router<T> {
    root: Node<T>,
    routes: Vec<RouteInfo>,
    names: HashMap<Arc<str>, RouteId>,
}

#[derive(Debug)]
struct Node<T> {
    statics: HashMap<Box<str>, Node<T>>,
    params: Vec<ParamChild<T>>,
    wildcard: Option<Box<WildcardChild<T>>>,
    endpoints: Endpoints<T>,
}

#[derive(Debug)]
struct ParamChild<T> {
    name: Arc<str>,
    constraint: Constraint,
    node: Node<T>,
}

#[derive(Debug)]
struct WildcardChild<T> {
    name: Arc<str>,
    endpoints: Endpoints<T>,
}

#[derive(Debug)]
struct Endpoints<T> {
    entries: Vec<(Method, RouteId, T)>,
}

impl<T> Default for Node<T> {
    fn default() -> Self {
        Self {
            statics: HashMap::new(),
            params: Vec::new(),
            wildcard: None,
            endpoints: Endpoints::default(),
        }
    }
}

impl<T> Default for Endpoints<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<T> Endpoints<T> {
    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn contains(&self, method: &Method) -> bool {
        self.entries.iter().any(|(m, _, _)| m == method)
    }

    fn get(&self, method: &Method) -> Option<(RouteId, &T)> {
        let find = |wanted: &Method| {
            self.entries
                .iter()
                .find(|(m, _, _)| m == wanted)
                .map(|(_, id, value)| (*id, value))
        };
        find(method).or_else(|| {
            if method == Method::HEAD {
                find(&Method::GET)
            } else {
                None
            }
        })
    }

    fn allowed(&self) -> Vec<Method> {
        let mut allowed: Vec<Method> = self.entries.iter().map(|(m, _, _)| m.clone()).collect();
        if allowed.contains(&Method::GET) && !allowed.contains(&Method::HEAD) {
            allowed.push(Method::HEAD);
        }
        allowed
    }
}

impl<T> Default for Router<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Router<T> {
    /// Creates an empty router.
    pub fn new() -> Self {
        Self {
            root: Node::default(),
            routes: Vec::new(),
            names: HashMap::new(),
        }
    }

    /// Registers `value` for `method` and `pattern`.
    ///
    /// Returns an error when the pattern is malformed, when the same method and
    /// pattern are already registered, or when the pattern uses a different
    /// parameter name than an existing route at the same position with the same
    /// constraint (for example `/users/:id` and `/users/:user_id/posts`).
    pub fn insert(
        &mut self,
        method: Method,
        pattern: &str,
        value: T,
    ) -> Result<RouteId, RouteError> {
        let segments = parse_pattern(pattern)?;
        let id = RouteId(self.routes.len());

        let mut node = &mut self.root;
        for segment in segments {
            match segment {
                Segment::Static(literal) => {
                    node = node.statics.entry(literal.into_boxed_str()).or_default();
                }
                Segment::Param { name, constraint } => {
                    let position = node.params.iter().position(|p| p.constraint == constraint);
                    let index = match position {
                        Some(index) => {
                            let existing = &node.params[index].name;
                            if **existing != *name {
                                return Err(RouteError::ConflictingParameter {
                                    pattern: pattern.to_owned(),
                                    existing: existing.to_string(),
                                    new: name,
                                });
                            }
                            index
                        }
                        None => {
                            node.params.push(ParamChild {
                                name: name.into(),
                                constraint,
                                node: Node::default(),
                            });
                            // Constrained parameters are more specific and are tried first.
                            node.params.sort_by_key(|p| p.constraint == Constraint::Any);
                            node.params
                                .iter()
                                .position(|p| p.constraint == constraint)
                                .unwrap_or_default()
                        }
                    };
                    node = &mut node.params[index].node;
                }
                Segment::Wildcard(name) => {
                    let wildcard = node.wildcard.get_or_insert_with(|| {
                        Box::new(WildcardChild {
                            name: Arc::from(name.as_str()),
                            endpoints: Endpoints::default(),
                        })
                    });
                    if *wildcard.name != *name {
                        return Err(RouteError::ConflictingParameter {
                            pattern: pattern.to_owned(),
                            existing: wildcard.name.to_string(),
                            new: name,
                        });
                    }
                    return push_endpoint(
                        &mut wildcard.endpoints,
                        &mut self.routes,
                        method,
                        pattern,
                        id,
                        value,
                    );
                }
            }
        }

        push_endpoint(
            &mut node.endpoints,
            &mut self.routes,
            method,
            pattern,
            id,
            value,
        )
    }

    /// Assigns a unique name to a route, enabling [`Router::url_for`].
    pub fn set_name(&mut self, id: RouteId, name: impl Into<String>) -> Result<(), RouteError> {
        let name: Arc<str> = name.into().into();
        if let Some(existing) = self.names.get(&name) {
            if *existing != id {
                return Err(RouteError::DuplicateName(name.to_string()));
            }
        }
        let route = self.routes.get_mut(id.0).ok_or(RouteError::UnknownRoute)?;
        if let Some(previous) = route.name.replace(name.clone()) {
            self.names.remove(&previous);
        }
        self.names.insert(name, id);
        Ok(())
    }

    /// Returns metadata for a registered route.
    pub fn route(&self, id: RouteId) -> Option<&RouteInfo> {
        self.routes.get(id.0)
    }

    /// Iterates over all registered routes in registration order.
    pub fn routes(&self) -> impl ExactSizeIterator<Item = &RouteInfo> {
        self.routes.iter()
    }

    /// Number of registered routes.
    pub fn len(&self) -> usize {
        self.routes.len()
    }

    /// Returns `true` when no route is registered.
    pub fn is_empty(&self) -> bool {
        self.routes.is_empty()
    }

    /// Builds a URL path for the route called `name`, substituting `params`.
    ///
    /// ```
    /// use forgeapi_router::Router;
    /// use forgeapi_core::Method;
    ///
    /// let mut router = Router::new();
    /// let id = router.insert(Method::GET, "/users/:id/posts/*rest", ()).unwrap();
    /// router.set_name(id, "user.posts").unwrap();
    ///
    /// let url = router.url_for("user.posts", &[("id", "7"), ("rest", "2024/01")]).unwrap();
    /// assert_eq!(url, "/users/7/posts/2024/01");
    /// ```
    pub fn url_for(&self, name: &str, params: &[(&str, &str)]) -> Result<String, RouteError> {
        let id = self
            .names
            .get(name)
            .ok_or_else(|| RouteError::UnknownName(name.to_owned()))?;
        let pattern = &self.routes[id.0].pattern;
        pattern::build_url(pattern, params)
    }

    /// Resolves `method` and `path` to an endpoint.
    ///
    /// `path` must not contain the query string. Empty segments and trailing slashes
    /// are ignored, so `/users/` and `/users` resolve to the same route.
    pub fn lookup<'a>(&'a self, method: &Method, path: &str) -> Lookup<'a, T> {
        let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let mut search = Search {
            method,
            segments: &segments,
            params: PathParams::new(),
            allowed: None,
        };

        match search.find(&self.root, 0) {
            Some((id, value)) => Lookup::Found(Match {
                value,
                params: search.params,
                route: &self.routes[id.0],
            }),
            None => match search.allowed {
                Some(allowed) => Lookup::MethodNotAllowed { allowed },
                None => Lookup::NotFound,
            },
        }
    }
}

fn push_endpoint<T>(
    endpoints: &mut Endpoints<T>,
    routes: &mut Vec<RouteInfo>,
    method: Method,
    pattern: &str,
    id: RouteId,
    value: T,
) -> Result<RouteId, RouteError> {
    if endpoints.contains(&method) {
        return Err(RouteError::Conflict {
            method,
            pattern: pattern.to_owned(),
        });
    }
    routes.push(RouteInfo {
        method: method.clone(),
        pattern: pattern.into(),
        name: None,
    });
    endpoints.entries.push((method, id, value));
    Ok(id)
}

struct Search<'s> {
    method: &'s Method,
    segments: &'s [&'s str],
    params: PathParams,
    allowed: Option<Vec<Method>>,
}

impl Search<'_> {
    fn find<'t, T>(&mut self, node: &'t Node<T>, index: usize) -> Option<(RouteId, &'t T)> {
        let Some(segment) = self.segments.get(index).copied() else {
            return self.resolve(&node.endpoints);
        };

        if let Some(child) = node.statics.get(segment) {
            if let Some(found) = self.find(child, index + 1) {
                return Some(found);
            }
        }

        if !node.params.is_empty() {
            let decoded = decode(segment);
            for param in &node.params {
                if !param.constraint.matches(&decoded) {
                    continue;
                }
                self.params.push(param.name.clone(), decoded.clone());
                if let Some(found) = self.find(&param.node, index + 1) {
                    return Some(found);
                }
                self.params.pop();
            }
        }

        if let Some(wildcard) = &node.wildcard {
            if let Some(found) = self.resolve(&wildcard.endpoints) {
                let rest = self.segments[index..].join("/");
                self.params.push(wildcard.name.clone(), decode(&rest));
                return Some(found);
            }
        }

        None
    }

    fn resolve<'t, T>(&mut self, endpoints: &'t Endpoints<T>) -> Option<(RouteId, &'t T)> {
        if endpoints.is_empty() {
            return None;
        }
        let found = endpoints.get(self.method);
        if found.is_none() && self.allowed.is_none() {
            self.allowed = Some(endpoints.allowed());
        }
        found
    }
}

fn decode(segment: &str) -> String {
    percent_decode_str(segment).decode_utf8_lossy().into_owned()
}

#[cfg(test)]
mod tests;
