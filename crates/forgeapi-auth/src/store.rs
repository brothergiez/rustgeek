use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use forgeapi_core::BoxFuture;

use crate::jwt::now;
use crate::{AuthError, Claims};

/// A refresh token as kept by a [`TokenStore`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct StoredToken {
    /// Digest of the token. The token itself is never stored.
    pub hash: String,
    /// The session the token belongs to.
    pub session: String,
    /// Claims of the session; `sub` is the user.
    pub claims: Claims,
    /// When the token expires, in seconds since the Unix epoch.
    pub expires_at: u64,
    /// When the session expires, however often it is refreshed.
    pub session_expires_at: u64,
}

impl StoredToken {
    /// Creates a token record, as a [`TokenStore`] does when loading one.
    pub fn new(
        hash: impl Into<String>,
        session: impl Into<String>,
        claims: Claims,
        expires_at: u64,
        session_expires_at: u64,
    ) -> Self {
        Self {
            hash: hash.into(),
            session: session.into(),
            claims,
            expires_at,
            session_expires_at,
        }
    }
}

/// Persistence for refresh tokens and sessions.
///
/// [`TokenService`](crate::TokenService) uses [`MemoryTokenStore`] by default.
/// Implement this trait to keep sessions in a database. A session exists from the
/// first [`TokenStore::save`] until it is revoked or expires.
pub trait TokenStore: Send + Sync + 'static {
    /// Stores a new token, creating its session if needed. Must fail with
    /// [`AuthError::RevokedToken`] when the session was revoked.
    fn save<'a>(&'a self, token: StoredToken) -> BoxFuture<'a, Result<(), AuthError>>;

    /// Looks up a token by digest, whether or not it has been used.
    fn find<'a>(&'a self, hash: &'a str) -> BoxFuture<'a, Result<Option<StoredToken>, AuthError>>;

    /// Marks a token as used. Returns `false` if it already was. This must be
    /// atomic: of two concurrent calls, only one may return `true`.
    fn consume<'a>(&'a self, hash: &'a str) -> BoxFuture<'a, Result<bool, AuthError>>;

    /// Revokes a session.
    fn revoke_session<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Result<(), AuthError>>;

    /// Revokes every session of a user.
    fn revoke_subject<'a>(&'a self, subject: &'a str) -> BoxFuture<'a, Result<(), AuthError>>;

    /// Whether a session exists, has not expired and was not revoked.
    fn is_active<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Result<bool, AuthError>>;
}

/// Keeps sessions in process memory: they are lost on restart and not shared
/// between instances. Suited to development, tests and single-instance services.
///
/// Clones share their contents.
#[derive(Clone, Default)]
pub struct MemoryTokenStore {
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    /// Token and whether it has been used, by digest.
    tokens: HashMap<String, (StoredToken, bool)>,
    sessions: HashMap<String, Session>,
    /// Size at which expired entries are next purged.
    purge_at: usize,
}

struct Session {
    subject: String,
    expires_at: u64,
    revoked: bool,
}

impl MemoryTokenStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn insert(&self, token: StoredToken) -> Result<(), AuthError> {
        let mut state = self.lock();
        if state.tokens.len() >= state.purge_at {
            state.purge(now());
        }
        let session = state
            .sessions
            .entry(token.session.clone())
            .or_insert_with(|| Session {
                subject: token.claims.sub.clone(),
                expires_at: token.expires_at,
                revoked: false,
            });
        if session.revoked {
            return Err(AuthError::RevokedToken);
        }
        session.expires_at = token.expires_at;
        state.tokens.insert(token.hash.clone(), (token, false));
        Ok(())
    }
}

impl State {
    /// Drops expired entries. Used and revoked ones are kept until then, to
    /// recognize reuse.
    fn purge(&mut self, now: u64) {
        self.tokens.retain(|_, (token, _)| token.expires_at > now);
        self.sessions.retain(|_, session| session.expires_at > now);
        self.purge_at = (self.tokens.len() * 2).max(1024);
    }
}

fn ready<'a, T: Send + 'a>(value: T) -> BoxFuture<'a, T> {
    Box::pin(std::future::ready(value))
}

impl TokenStore for MemoryTokenStore {
    fn save<'a>(&'a self, token: StoredToken) -> BoxFuture<'a, Result<(), AuthError>> {
        ready(self.insert(token))
    }

    fn find<'a>(&'a self, hash: &'a str) -> BoxFuture<'a, Result<Option<StoredToken>, AuthError>> {
        let token = self.lock().tokens.get(hash).map(|(token, _)| token.clone());
        ready(Ok(token))
    }

    fn consume<'a>(&'a self, hash: &'a str) -> BoxFuture<'a, Result<bool, AuthError>> {
        let first_use = self
            .lock()
            .tokens
            .get_mut(hash)
            .is_some_and(|(_, used)| !std::mem::replace(used, true));
        ready(Ok(first_use))
    }

    fn revoke_session<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Result<(), AuthError>> {
        if let Some(session) = self.lock().sessions.get_mut(session) {
            session.revoked = true;
        }
        ready(Ok(()))
    }

    fn revoke_subject<'a>(&'a self, subject: &'a str) -> BoxFuture<'a, Result<(), AuthError>> {
        for session in self.lock().sessions.values_mut() {
            if session.subject == subject {
                session.revoked = true;
            }
        }
        ready(Ok(()))
    }

    fn is_active<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Result<bool, AuthError>> {
        let active = self
            .lock()
            .sessions
            .get(session)
            .is_some_and(|session| !session.revoked && session.expires_at > now());
        ready(Ok(active))
    }
}

impl fmt::Debug for MemoryTokenStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryTokenStore")
            .field("sessions", &self.lock().sessions.len())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(hash: &str, session: &str, expires_at: u64) -> StoredToken {
        StoredToken {
            hash: hash.to_owned(),
            session: session.to_owned(),
            claims: Claims::new("1"),
            expires_at,
            session_expires_at: expires_at,
        }
    }

    #[tokio::test]
    async fn consumes_once_and_refuses_revoked_sessions() {
        let store = MemoryTokenStore::new();
        store.save(token("a", "s", now() + 60)).await.unwrap();
        assert!(store.consume("a").await.unwrap());
        assert!(!store.consume("a").await.unwrap());
        assert!(!store.consume("missing").await.unwrap());

        store.revoke_session("s").await.unwrap();
        assert!(matches!(
            store.save(token("b", "s", now() + 60)).await,
            Err(AuthError::RevokedToken)
        ));
        assert!(!store.is_active("s").await.unwrap());
    }

    #[tokio::test]
    async fn purges_expired_entries() {
        let store = MemoryTokenStore::new();
        store.save(token("live", "live", now() + 60)).await.unwrap();
        for id in 0..2000 {
            let id = id.to_string();
            store.save(token(&id, &id, 1)).await.unwrap();
        }
        let state = store.lock();
        assert!(state.tokens.len() <= 1024, "{}", state.tokens.len());
        assert!(state.tokens.contains_key("live"));
    }
}
