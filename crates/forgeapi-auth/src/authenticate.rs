use std::fmt;
use std::sync::Arc;

use forgeapi_context::RequestContext;
use forgeapi_core::{
    BoxFuture, Credentialed, ForgeError, HeaderMap, HeaderValue, IntoResponse, Response, header,
};
use forgeapi_middleware::{Middleware, Next};

use crate::{AuthError, Identity, Jwt, Rbac};

/// One way of proving who is calling, such as a bearer token or an API key.
///
/// Implement it to authenticate against your own credentials:
///
/// ```
/// use forgeapi_auth::{AuthError, Authenticator, Identity};
/// use forgeapi_core::{BoxFuture, HeaderMap};
///
/// struct InternalService;
///
/// impl Authenticator for InternalService {
///     fn authenticate<'a>(
///         &'a self,
///         headers: &'a HeaderMap,
///     ) -> BoxFuture<'a, Result<Option<Identity>, AuthError>> {
///         Box::pin(async move {
///             Ok(headers
///                 .get("x-internal-caller")
///                 .and_then(|caller| caller.to_str().ok())
///                 .map(|caller| Identity::new(caller).role("service")))
///         })
///     }
/// }
/// ```
///
/// Only trust a header like this when a proxy you control sets it and strips it
/// from outside requests.
pub trait Authenticator: Send + Sync + 'static {
    /// Identifies the caller. Returns `Ok(None)` when the request carries no
    /// credential of this kind, and an error when it carries an invalid one.
    fn authenticate<'a>(
        &'a self,
        headers: &'a HeaderMap,
    ) -> BoxFuture<'a, Result<Option<Identity>, AuthError>>;

    /// The `www-authenticate` scheme advertised when authentication fails.
    fn challenge(&self) -> Option<&'static str> {
        None
    }
}

/// The token of an `Authorization: Bearer <token>` header.
pub(crate) fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

impl Authenticator for Jwt {
    fn authenticate<'a>(
        &'a self,
        headers: &'a HeaderMap,
    ) -> BoxFuture<'a, Result<Option<Identity>, AuthError>> {
        Box::pin(async move {
            bearer_token(headers)
                .map(|token| self.verify(token).map(Identity::from))
                .transpose()
        })
    }

    fn challenge(&self) -> Option<&'static str> {
        Some("Bearer")
    }
}

/// Middleware that authenticates requests and attaches the caller's [`Identity`].
///
/// Requests without valid credentials receive `401 Unauthorized`.
///
/// ```
/// use forgeapi_auth::{Authenticate, Jwt};
///
/// let jwt = Jwt::hs256("a-secret-of-at-least-32-bytes-long!")?;
/// let required = Authenticate::new(jwt.clone());
/// // Lets anonymous requests through, but still rejects bad credentials.
/// let optional = Authenticate::new(jwt).optional();
/// # Ok::<(), forgeapi_auth::AuthError>(())
/// ```
#[derive(Clone)]
pub struct Authenticate {
    methods: Vec<Arc<dyn Authenticator>>,
    optional: bool,
    rbac: Option<Arc<Rbac>>,
}

impl Authenticate {
    /// Authenticates with `authenticator`.
    pub fn new(authenticator: impl Authenticator) -> Self {
        Self {
            methods: vec![Arc::new(authenticator)],
            optional: false,
            rbac: None,
        }
    }

    /// Also accepts another kind of credential. Methods are tried in order.
    #[must_use]
    pub fn or(mut self, authenticator: impl Authenticator) -> Self {
        self.methods.push(Arc::new(authenticator));
        self
    }

    /// Lets requests without credentials continue anonymously.
    #[must_use]
    pub fn optional(mut self) -> Self {
        self.optional = true;
        self
    }

    /// Grants each caller the permissions of their roles.
    #[must_use]
    pub fn rbac(mut self, rbac: Rbac) -> Self {
        self.rbac = Some(Arc::new(rbac));
        self
    }

    async fn identify(&self, headers: &HeaderMap) -> Result<Option<Identity>, AuthError> {
        for method in &self.methods {
            if let Some(identity) = method.authenticate(headers).await? {
                return Ok(Some(identity));
            }
        }
        if self.optional {
            Ok(None)
        } else {
            Err(AuthError::MissingCredentials)
        }
    }

    fn reject(&self, error: AuthError) -> Response {
        let missing = matches!(error, AuthError::MissingCredentials);
        if matches!(error, AuthError::Internal(_) | AuthError::Configuration(_)) {
            tracing::error!(%error, "authentication failed");
        }
        let mut response = ForgeError::from(error).into_response();
        if response.status() == forgeapi_core::StatusCode::UNAUTHORIZED
            && let Some(scheme) = self.methods.iter().find_map(|method| method.challenge())
        {
            let challenge = if missing {
                scheme.to_owned()
            } else {
                format!("{scheme} error=\"invalid_token\"")
            };
            if let Ok(value) = HeaderValue::from_str(&challenge) {
                response
                    .headers_mut()
                    .insert(header::WWW_AUTHENTICATE, value);
            }
        }
        response
    }
}

impl Middleware for Authenticate {
    fn requires_authentication(&self) -> bool {
        !self.optional
    }

    fn handle<'a>(&'a self, mut ctx: RequestContext, next: Next) -> BoxFuture<'a, Response> {
        Box::pin(async move {
            // The future must not borrow the context, whose body is not `Sync`.
            let headers = ctx.headers().clone();
            match self.identify(&headers).await {
                Ok(Some(mut identity)) => {
                    if let Some(rbac) = &self.rbac {
                        identity = rbac.expand(identity);
                    }
                    ctx.extensions_mut().insert(identity);
                    ctx.extensions_mut().insert(Credentialed);
                    // Keeps a cache in front of this from storing the answer.
                    let mut response = next.run(ctx).await;
                    response.extensions_mut().insert(Credentialed);
                    return response;
                }
                Ok(None) => {}
                Err(error) => return self.reject(error),
            }
            next.run(ctx).await
        })
    }
}

impl fmt::Debug for Authenticate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Authenticate")
            .field("methods", &self.methods.len())
            .field("optional", &self.optional)
            .finish()
    }
}
