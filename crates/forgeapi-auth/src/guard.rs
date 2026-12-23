use std::fmt;
use std::sync::Arc;

use forgeapi_context::RequestContext;
use forgeapi_core::{BoxFuture, ForgeError, IntoResponse, Response};
use forgeapi_middleware::{Middleware, Next};

use crate::{AuthError, Identity};

type Policy = Arc<dyn Fn(&Identity, &RequestContext) -> bool + Send + Sync>;

/// A route guard: middleware that checks the authenticated caller.
///
/// Register it after [`Authenticate`](crate::Authenticate). Without an identity
/// it answers `401`; when the check fails, `403`.
///
/// ```
/// use forgeapi_auth::Require;
///
/// let admins = Require::role("admin");
/// let writers = Require::permission("posts:write");
/// let owners = Require::policy(|user, request| request.param("id") == Some(user.subject()));
/// ```
///
/// Checks that need data, such as who owns a record, belong in the handler or
/// service: see [`Identity::require_permission`].
#[derive(Clone)]
pub struct Require {
    policy: Policy,
}

impl Require {
    /// Any authenticated caller.
    pub fn authenticated() -> Self {
        Self::policy(|_, _| true)
    }

    /// Callers with `role`.
    pub fn role(role: impl Into<String>) -> Self {
        Self::any_role([role.into()])
    }

    /// Callers with at least one of `roles`.
    pub fn any_role<R: Into<String>>(roles: impl IntoIterator<Item = R>) -> Self {
        let roles: Vec<String> = roles.into_iter().map(Into::into).collect();
        Self::policy(move |identity, _| roles.iter().any(|role| identity.has_role(role)))
    }

    /// Callers with `permission`.
    pub fn permission(permission: impl Into<String>) -> Self {
        Self::all_permissions([permission.into()])
    }

    /// Callers with every one of `permissions`.
    pub fn all_permissions<P: Into<String>>(permissions: impl IntoIterator<Item = P>) -> Self {
        let permissions: Vec<String> = permissions.into_iter().map(Into::into).collect();
        Self::policy(move |identity, _| {
            permissions
                .iter()
                .all(|permission| identity.has_permission(permission))
        })
    }

    /// Callers for which `policy` returns `true`.
    pub fn policy(
        policy: impl Fn(&Identity, &RequestContext) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            policy: Arc::new(policy),
        }
    }

    fn check(&self, ctx: &RequestContext) -> Result<(), AuthError> {
        let identity = ctx
            .extensions()
            .get::<Identity>()
            .ok_or(AuthError::MissingCredentials)?;
        if (self.policy)(identity, ctx) {
            Ok(())
        } else {
            Err(AuthError::Forbidden)
        }
    }
}

impl Middleware for Require {
    fn requires_authentication(&self) -> bool {
        true
    }

    fn handle<'a>(&'a self, ctx: RequestContext, next: Next) -> BoxFuture<'a, Response> {
        match self.check(&ctx) {
            Ok(()) => Box::pin(next.run(ctx)),
            Err(error) => {
                let response = ForgeError::from(error).into_response();
                Box::pin(std::future::ready(response))
            }
        }
    }
}

impl fmt::Debug for Require {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Require")
    }
}
