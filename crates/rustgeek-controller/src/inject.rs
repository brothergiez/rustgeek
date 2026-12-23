use std::any::type_name;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use rustgeek_context::RequestContext;
use rustgeek_core::{ForgeError, ForgeResult};
use rustgeek_di::{Container, Scope};

use crate::FromContext;

/// Returns the dependency injection scope of the current request, creating it on
/// first use from the [`Container`] registered as application state.
///
/// Every service resolved through the scope during one request shares the same
/// request-scoped instances, which are dropped with the request.
pub fn request_scope(ctx: &mut RequestContext) -> ForgeResult<Scope> {
    if let Some(scope) = ctx.extensions().get::<Scope>() {
        return Ok(scope.clone());
    }
    let container = ctx.state::<Container>().ok_or_else(|| {
        ForgeError::internal("no dependency injection container is registered")
            .with_code("DEPENDENCY_ERROR")
    })?;
    let scope = container.scope();
    ctx.extensions_mut().insert(scope.clone());
    Ok(scope)
}

/// Resolves a service from the dependency injection container.
///
/// Singleton, transient and request-scoped services can all be injected; a
/// missing registration produces `500 Internal Server Error`.
///
/// ```
/// use rustgeek_controller::Inject;
///
/// struct Greeter;
///
/// impl Greeter {
///     fn greet(&self) -> &'static str {
///         "hello"
///     }
/// }
///
/// async fn greet(Inject(greeter): Inject<Greeter>) -> &'static str {
///     greeter.greet()
/// }
/// ```
pub struct Inject<T: ?Sized>(pub Arc<T>);

impl<T: ?Sized> Inject<T> {
    /// Unwraps the shared service.
    pub fn into_inner(self) -> Arc<T> {
        self.0
    }
}

impl<T: ?Sized> Clone for Inject<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T: ?Sized> Deref for Inject<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: ?Sized> fmt::Debug for Inject<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Inject<{}>", type_name::<T>())
    }
}

impl<T: ?Sized + Send + Sync + 'static> FromContext for Inject<T> {
    async fn from_context(ctx: &mut RequestContext) -> ForgeResult<Self> {
        let scope = request_scope(ctx)?;
        scope.resolve::<T>().map(Inject).map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustgeek_core::{AppState, Body, Request, StatusCode};

    struct Counter;
    struct PerRequest;

    fn context(container: Option<Container>) -> RequestContext {
        let mut state = AppState::new();
        if let Some(container) = container {
            state.insert(container);
        }
        RequestContext::new(Request::new(Body::empty()), Arc::new(state))
    }

    #[tokio::test]
    async fn injects_services_sharing_one_scope_per_request() {
        let mut builder = Container::builder();
        builder
            .instance(Counter)
            .scoped(|_: Arc<Counter>| Arc::new(PerRequest));
        let container = builder.build().unwrap();

        let mut ctx = context(Some(container.clone()));
        let Inject(first) = Inject::<PerRequest>::from_context(&mut ctx).await.unwrap();
        let Inject(second) = Inject::<PerRequest>::from_context(&mut ctx).await.unwrap();
        assert!(Arc::ptr_eq(&first, &second));

        let mut other = context(Some(container));
        let Inject(third) = Inject::<PerRequest>::from_context(&mut other)
            .await
            .unwrap();
        assert!(!Arc::ptr_eq(&first, &third));
        assert!(Inject::<Counter>::from_context(&mut other).await.is_ok());
    }

    #[tokio::test]
    async fn fails_without_container_or_registration() {
        let mut ctx = context(None);
        let error = Inject::<Counter>::from_context(&mut ctx).await.unwrap_err();
        assert_eq!(error.status(), StatusCode::INTERNAL_SERVER_ERROR);

        let mut ctx = context(Some(Container::builder().build().unwrap()));
        let error = Inject::<Counter>::from_context(&mut ctx).await.unwrap_err();
        assert_eq!(error.code(), "DEPENDENCY_ERROR");
    }
}
