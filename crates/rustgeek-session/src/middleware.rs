//! Session middleware and extractor.

use std::sync::Arc;
use std::time::Duration;

use rustgeek_context::RequestContext;
use rustgeek_controller::FromContext;
use rustgeek_core::{BoxFuture, GeekError, GeekResult, HeaderValue, IntoResponse, Response};
use rustgeek_middleware::{Middleware, Next};

use crate::SessionError;
use crate::cookie::{CookieSessions, CookieSigner, cookie_value};
use crate::session::Session;
use crate::store::{SessionRecord, SessionStore, random_id};

const DEFAULT_COOKIE: &str = "geek_session";
const DEFAULT_TTL: Duration = Duration::from_secs(2 * 60 * 60);

enum Backend {
    Server {
        store: Arc<dyn SessionStore>,
        signer: CookieSigner,
    },
    Cookie(CookieSessions),
}

/// Loads and saves the session of each request.
#[derive(Clone)]
pub struct Sessions {
    backend: Arc<Backend>,
    cookie: String,
    ttl: Duration,
    secure: bool,
}

impl Sessions {
    /// Server-side sessions. The cookie holds a signed id.
    pub fn new(store: impl SessionStore, secret: impl AsRef<[u8]>) -> Result<Self, SessionError> {
        Ok(Self {
            backend: Arc::new(Backend::Server {
                store: Arc::new(store),
                signer: CookieSigner::new(secret)?,
            }),
            cookie: DEFAULT_COOKIE.to_owned(),
            ttl: DEFAULT_TTL,
            secure: false,
        })
    }

    /// Sessions whose payload lives in the signed cookie.
    pub fn cookie(secret: impl AsRef<[u8]>) -> Result<Self, SessionError> {
        Ok(Self {
            backend: Arc::new(Backend::Cookie(CookieSessions::new(secret)?)),
            cookie: DEFAULT_COOKIE.to_owned(),
            ttl: DEFAULT_TTL,
            secure: false,
        })
    }

    /// Cookie name. Defaults to `geek_session`.
    #[must_use]
    pub fn cookie_name(mut self, name: impl Into<String>) -> Self {
        self.cookie = name.into();
        self
    }

    /// Idle lifetime. Defaults to two hours.
    #[must_use]
    pub fn ttl(mut self, ttl: Duration) -> Self {
        self.ttl = ttl;
        self
    }

    /// Adds the `Secure` cookie flag. Enable it behind HTTPS.
    #[must_use]
    pub fn secure(mut self, secure: bool) -> Self {
        self.secure = secure;
        self
    }

    async fn open(&self, ctx: &RequestContext) -> Result<Session, SessionError> {
        let header = ctx.header("cookie").unwrap_or("");
        let raw = cookie_value(header, &self.cookie);
        match self.backend.as_ref() {
            Backend::Cookie(store) => {
                let record = raw
                    .and_then(|cookie| store.decode(cookie).ok())
                    .unwrap_or_else(|| SessionRecord::fresh(self.ttl));
                Ok(Session::new(None, record))
            }
            Backend::Server { store, signer } => {
                if let Some(raw) = raw
                    && let Ok(id) = signer.verify(raw)
                    && let Some(record) = store.load(id).await?
                {
                    return Ok(Session::new(Some(id.to_owned()), record));
                }
                Ok(Session::new(None, SessionRecord::fresh(self.ttl)))
            }
        }
    }

    async fn close(&self, session: &Session) -> Result<Option<String>, SessionError> {
        let (destroyed, dirty, regenerate, id, mut record) = {
            let inner = session.inner();
            (
                inner.destroyed,
                inner.dirty,
                inner.regenerate,
                inner.id.clone(),
                inner.record.clone(),
            )
        };
        if destroyed {
            if let (Backend::Server { store, .. }, Some(id)) = (self.backend.as_ref(), id) {
                store.destroy(&id).await?;
            }
            return Ok(Some(clear_cookie(&self.cookie, self.secure)));
        }
        if !dirty {
            return Ok(None);
        }
        record.expires_at = crate::store::now() + self.ttl.as_secs().max(1);
        match self.backend.as_ref() {
            Backend::Cookie(store) => {
                let cookie = store.encode(&record)?;
                Ok(Some(set_cookie(
                    &self.cookie,
                    &cookie,
                    self.ttl,
                    self.secure,
                )))
            }
            Backend::Server { store, signer } => {
                if regenerate && let Some(old) = id.as_deref() {
                    store.destroy(old).await?;
                }
                let id = if regenerate {
                    random_id()?
                } else {
                    match id {
                        Some(id) => id,
                        None => random_id()?,
                    }
                };
                store.save(&id, &record).await?;
                session.inner().id = Some(id.clone());
                let cookie = signer.sign(&id)?;
                Ok(Some(set_cookie(
                    &self.cookie,
                    &cookie,
                    self.ttl,
                    self.secure,
                )))
            }
        }
    }
}

impl Middleware for Sessions {
    fn handle<'a>(&'a self, mut ctx: RequestContext, next: Next) -> BoxFuture<'a, Response> {
        Box::pin(async move {
            let session = match self.open(&ctx).await {
                Ok(session) => session,
                Err(error) => return GeekError::from(error).into_response(),
            };
            ctx.extensions_mut().insert(session.clone());
            let mut response = next.run(ctx).await;
            match self.close(&session).await {
                Ok(Some(cookie)) => {
                    if let Ok(value) = HeaderValue::from_str(&cookie) {
                        response.headers_mut().append("set-cookie", value);
                    }
                    response
                }
                Ok(None) => response,
                Err(error) => GeekError::from(error).into_response(),
            }
        })
    }
}

impl FromContext for Session {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        ctx.extensions()
            .get::<Session>()
            .cloned()
            .ok_or_else(|| GeekError::internal("session middleware is missing"))
    }
}

fn set_cookie(name: &str, value: &str, ttl: Duration, secure: bool) -> String {
    let mut cookie = format!(
        "{name}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}",
        ttl.as_secs().max(1)
    );
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
}

fn clear_cookie(name: &str, secure: bool) -> String {
    let mut cookie = format!("{name}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0");
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
}
