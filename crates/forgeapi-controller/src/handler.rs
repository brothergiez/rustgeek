use std::fmt;
use std::future::Future;
use std::marker::PhantomData;
use std::sync::Arc;

use forgeapi_context::RequestContext;
use forgeapi_core::{BoxFuture, IntoResponse, Response};

use crate::FromContext;

/// An async function that can handle requests.
///
/// `Handler` is implemented for every `Fn` taking up to twelve arguments that
/// implement [`FromContext`] and returning a future whose output implements
/// [`IntoResponse`]. The `Args` type parameter only exists to keep these
/// implementations coherent; it never needs to be named explicitly.
///
/// The trait is sealed: functions and closures are the only handlers.
pub trait Handler<Args>: private::Sealed<Args> + Clone + Send + Sync + 'static {
    /// Runs the handler for one request.
    fn call(&self, ctx: RequestContext) -> BoxFuture<'static, Response>;
}

mod private {
    pub trait Sealed<Args> {}
}

macro_rules! impl_handler {
    ($($arg:ident),*) => {
        #[allow(non_snake_case, unused_mut, unused_variables)]
        impl<F, Fut, R, $($arg,)*> private::Sealed<($($arg,)*)> for F
        where
            F: Fn($($arg),*) -> Fut + Clone + Send + Sync + 'static,
            Fut: Future<Output = R> + Send + 'static,
            R: IntoResponse,
            $($arg: FromContext + Send + 'static,)*
        {}

        #[allow(non_snake_case, unused_mut, unused_variables)]
        impl<F, Fut, R, $($arg,)*> Handler<($($arg,)*)> for F
        where
            F: Fn($($arg),*) -> Fut + Clone + Send + Sync + 'static,
            Fut: Future<Output = R> + Send + 'static,
            R: IntoResponse,
            $($arg: FromContext + Send + 'static,)*
        {
            fn call(&self, ctx: RequestContext) -> BoxFuture<'static, Response> {
                let handler = self.clone();
                Box::pin(async move {
                    let mut ctx = ctx;
                    $(
                        let $arg = match $arg::from_context(&mut ctx).await {
                            Ok(value) => value,
                            Err(err) => return err.into_response(),
                        };
                    )*
                    handler($($arg),*).await.into_response()
                })
            }
        }
    };
}

impl_handler!();
impl_handler!(T1);
impl_handler!(T1, T2);
impl_handler!(T1, T2, T3);
impl_handler!(T1, T2, T3, T4);
impl_handler!(T1, T2, T3, T4, T5);
impl_handler!(T1, T2, T3, T4, T5, T6);
impl_handler!(T1, T2, T3, T4, T5, T6, T7);
impl_handler!(T1, T2, T3, T4, T5, T6, T7, T8);
impl_handler!(T1, T2, T3, T4, T5, T6, T7, T8, T9);
impl_handler!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10);
impl_handler!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11);
impl_handler!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12);

trait ErasedHandler: Send + Sync + 'static {
    fn call(&self, ctx: RequestContext) -> BoxFuture<'static, Response>;
}

struct TypedHandler<H, Args> {
    handler: H,
    _args: PhantomData<fn() -> Args>,
}

impl<H, Args> ErasedHandler for TypedHandler<H, Args>
where
    H: Handler<Args>,
    Args: 'static,
{
    fn call(&self, ctx: RequestContext) -> BoxFuture<'static, Response> {
        self.handler.call(ctx)
    }
}

/// A type-erased, cheaply clonable handler.
///
/// The router stores handlers of different types behind this single type.
#[derive(Clone)]
pub struct BoxedHandler(Arc<dyn ErasedHandler>);

impl BoxedHandler {
    /// Erases the type of `handler`.
    pub fn new<H, Args>(handler: H) -> Self
    where
        H: Handler<Args>,
        Args: 'static,
    {
        Self(Arc::new(TypedHandler {
            handler,
            _args: PhantomData,
        }))
    }

    /// Runs the handler for one request.
    pub fn call(&self, ctx: RequestContext) -> BoxFuture<'static, Response> {
        self.0.call(ctx)
    }
}

impl fmt::Debug for BoxedHandler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BoxedHandler")
    }
}
