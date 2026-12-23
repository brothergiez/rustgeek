use rustgeek_context::RequestContext;
use rustgeek_core::{BoxFuture, Response};

use crate::{Middleware, Next};

/// Replaces the request body limit for the routes it is applied to, typically to
/// allow larger uploads than elsewhere.
///
/// ```
/// use rustgeek_middleware::BodyLimit;
///
/// let uploads = BodyLimit::new(20 * 1024 * 1024);
/// ```
#[derive(Debug, Clone, Copy)]
pub struct BodyLimit(usize);

impl BodyLimit {
    /// Allows bodies of up to `bytes`.
    pub fn new(bytes: usize) -> Self {
        Self(bytes)
    }
}

impl Middleware for BodyLimit {
    fn handle<'a>(&'a self, mut ctx: RequestContext, next: Next) -> BoxFuture<'a, Response> {
        ctx.set_body_limit(self.0);
        Box::pin(next.run(ctx))
    }
}
