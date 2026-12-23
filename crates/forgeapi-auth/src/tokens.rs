use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use forgeapi_core::{BoxFuture, HeaderMap};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::authenticate::bearer_token;
use crate::jwt::now;
use crate::random::random_token;
use crate::store::{MemoryTokenStore, StoredToken, TokenStore};
use crate::{AuthError, Authenticator, Claims, Identity, Jwt};

/// Default idle lifetime of a refresh token: 14 days.
const DEFAULT_REFRESH_TTL: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// Default maximum lifetime of a session: 90 days.
const DEFAULT_SESSION_TTL: Duration = Duration::from_secs(90 * 24 * 60 * 60);

/// An access token and the refresh token that renews it, shaped like an OAuth 2
/// token response.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct TokenPair {
    /// Short-lived token sent with each request.
    pub access_token: String,
    /// Always `Bearer`.
    pub token_type: String,
    /// Seconds until the access token expires.
    pub expires_in: u64,
    /// Single-use token that obtains the next pair.
    pub refresh_token: String,
    /// Seconds until the refresh token expires.
    pub refresh_expires_in: u64,
}

impl fmt::Debug for TokenPair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenPair")
            .field("expires_in", &self.expires_in)
            .field("refresh_expires_in", &self.refresh_expires_in)
            .finish_non_exhaustive()
    }
}

/// Login sessions made of short-lived access tokens and rotating refresh tokens.
///
/// - Every refresh replaces the refresh token. Presenting an old one means it was
///   copied, so the whole session is revoked.
/// - Refresh tokens are random, and only their SHA-256 digest is stored.
/// - Used as an [`Authenticator`], it rejects access tokens of revoked sessions,
///   so logging out takes effect immediately.
/// - A session ends after [`TokenService::refresh_ttl`] without a refresh, and in
///   any case after [`TokenService::session_ttl`].
///
/// Clients must not refresh the same token twice, for example from two tabs at
/// once, or the session is revoked.
///
/// ```
/// use forgeapi_auth::{Claims, Jwt, TokenService};
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> Result<(), forgeapi_auth::AuthError> {
/// let tokens = TokenService::new(Jwt::hs256("a-secret-of-at-least-32-bytes-long!")?);
///
/// let first = tokens.issue(Claims::new("user-42")).await?;
/// let second = tokens.refresh(&first.refresh_token).await?;
/// tokens.revoke(&second.refresh_token).await?; // log out
/// assert!(tokens.refresh(&second.refresh_token).await.is_err());
/// # Ok(())
/// # }
/// ```
///
/// Sessions are kept in memory unless you provide a [`TokenStore`].
#[derive(Clone)]
pub struct TokenService {
    jwt: Jwt,
    store: Arc<dyn TokenStore>,
    refresh_ttl: Duration,
    session_ttl: Duration,
}

impl TokenService {
    /// Signs access tokens with `jwt`, whose [`Jwt::ttl`] sets their lifetime.
    pub fn new(jwt: Jwt) -> Self {
        Self {
            jwt,
            store: Arc::new(MemoryTokenStore::new()),
            refresh_ttl: DEFAULT_REFRESH_TTL,
            session_ttl: DEFAULT_SESSION_TTL,
        }
    }

    /// Keeps sessions in `store`, so they survive restarts and are shared between
    /// instances.
    #[must_use]
    pub fn store(mut self, store: impl TokenStore) -> Self {
        self.store = Arc::new(store);
        self
    }

    /// How long a refresh token stays usable. Defaults to 14 days.
    #[must_use]
    pub fn refresh_ttl(mut self, ttl: Duration) -> Self {
        self.refresh_ttl = ttl;
        self
    }

    /// How long a session can be kept alive by refreshing. Defaults to 90 days.
    #[must_use]
    pub fn session_ttl(mut self, ttl: Duration) -> Self {
        self.session_ttl = ttl;
        self
    }

    /// Starts a session for an authenticated user.
    pub async fn issue(&self, claims: Claims) -> Result<TokenPair, AuthError> {
        let session_expires_at = now().saturating_add(self.session_ttl.as_secs());
        self.pair(claims, random_token(16)?, session_expires_at)
            .await
    }

    /// Exchanges a refresh token for a new pair carrying the same claims.
    pub async fn refresh(&self, refresh_token: &str) -> Result<TokenPair, AuthError> {
        self.refresh_with(refresh_token, |claims| async { Ok(claims) })
            .await
    }

    /// Like [`TokenService::refresh`], but lets `reload` update the claims, for
    /// example to pick up role changes or to refuse a disabled account. If it
    /// fails, the refresh token stays unused.
    pub async fn refresh_with<F, Fut>(
        &self,
        refresh_token: &str,
        reload: F,
    ) -> Result<TokenPair, AuthError>
    where
        F: FnOnce(Claims) -> Fut,
        Fut: Future<Output = Result<Claims, AuthError>>,
    {
        let hash = digest(refresh_token);
        let stored = self
            .store
            .find(&hash)
            .await?
            .ok_or(AuthError::InvalidToken)?;
        if stored.expires_at <= now() {
            return Err(AuthError::ExpiredToken);
        }
        if !self.store.is_active(&stored.session).await? {
            return Err(AuthError::RevokedToken);
        }
        let claims = reload(stored.claims).await?;
        if !self.store.consume(&hash).await? {
            tracing::warn!(
                subject = claims.sub,
                "refresh token reused; revoking the session"
            );
            self.store.revoke_session(&stored.session).await?;
            return Err(AuthError::RevokedToken);
        }
        self.pair(claims, stored.session, stored.session_expires_at)
            .await
    }

    /// Ends the session of a refresh token. Unknown tokens are ignored.
    pub async fn revoke(&self, refresh_token: &str) -> Result<(), AuthError> {
        match self.store.find(&digest(refresh_token)).await? {
            Some(stored) => self.store.revoke_session(&stored.session).await,
            None => Ok(()),
        }
    }

    /// Ends one session, identified by [`Identity::session_id`].
    pub async fn revoke_session(&self, session: &str) -> Result<(), AuthError> {
        self.store.revoke_session(session).await
    }

    /// Ends every session of a user, for example after a password change.
    pub async fn revoke_subject(&self, subject: &str) -> Result<(), AuthError> {
        self.store.revoke_subject(subject).await
    }

    /// Verifies an access token issued by this service and that its session is
    /// still active.
    pub async fn verify(&self, access_token: &str) -> Result<Claims, AuthError> {
        let claims = self.jwt.verify(access_token)?;
        let session = claims.sid.as_deref().ok_or(AuthError::InvalidToken)?;
        if self.store.is_active(session).await? {
            Ok(claims)
        } else {
            Err(AuthError::RevokedToken)
        }
    }

    async fn pair(
        &self,
        mut claims: Claims,
        session: String,
        session_expires_at: u64,
    ) -> Result<TokenPair, AuthError> {
        let now = now();
        let expires_at = now
            .saturating_add(self.refresh_ttl.as_secs())
            .min(session_expires_at);
        claims.sid = Some(session.clone());
        let access_token = self.jwt.sign(claims.clone())?;
        let refresh_token = random_token(32)?;
        self.store
            .save(StoredToken {
                hash: digest(&refresh_token),
                session,
                claims,
                expires_at,
                session_expires_at,
            })
            .await?;
        Ok(TokenPair {
            access_token,
            token_type: "Bearer".to_owned(),
            expires_in: self.jwt.token_ttl().as_secs(),
            refresh_token,
            refresh_expires_in: expires_at.saturating_sub(now),
        })
    }
}

/// Tokens are long and random, so a fast digest is enough to store them.
pub(crate) fn digest(token: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(token.as_bytes()))
}

impl Authenticator for TokenService {
    fn authenticate<'a>(
        &'a self,
        headers: &'a HeaderMap,
    ) -> BoxFuture<'a, Result<Option<Identity>, AuthError>> {
        Box::pin(async move {
            match bearer_token(headers) {
                Some(token) => self.verify(token).await.map(|claims| Some(claims.into())),
                None => Ok(None),
            }
        })
    }

    fn challenge(&self) -> Option<&'static str> {
        Some("Bearer")
    }
}

impl fmt::Debug for TokenService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenService")
            .field("jwt", &self.jwt)
            .field("refresh_ttl", &self.refresh_ttl)
            .field("session_ttl", &self.session_ttl)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jwt() -> Jwt {
        Jwt::hs256("0123456789abcdef0123456789abcdef").unwrap()
    }

    fn assert_revoked<T: fmt::Debug>(result: Result<T, AuthError>) {
        assert!(matches!(result, Err(AuthError::RevokedToken)), "{result:?}");
    }

    #[tokio::test]
    async fn rotates_refresh_tokens() {
        let tokens = TokenService::new(jwt());
        let first = tokens.issue(Claims::new("1").role("user")).await.unwrap();
        assert_eq!(first.token_type, "Bearer");
        assert_eq!(first.expires_in, 900);
        assert_eq!(first.refresh_expires_in, DEFAULT_REFRESH_TTL.as_secs());

        let second = tokens.refresh(&first.refresh_token).await.unwrap();
        assert_ne!(first.refresh_token, second.refresh_token);
        let before = tokens.verify(&first.access_token).await.unwrap();
        let after = tokens.verify(&second.access_token).await.unwrap();
        assert_eq!(after.roles, ["user"]);
        assert_eq!(before.sid, after.sid);
    }

    #[tokio::test]
    async fn reusing_a_refresh_token_revokes_the_session() {
        let tokens = TokenService::new(jwt());
        let other = tokens.issue(Claims::new("1")).await.unwrap();
        let first = tokens.issue(Claims::new("1")).await.unwrap();
        let second = tokens.refresh(&first.refresh_token).await.unwrap();

        assert_revoked(tokens.refresh(&first.refresh_token).await);
        assert_revoked(tokens.refresh(&second.refresh_token).await);
        assert_revoked(tokens.verify(&second.access_token).await);
        assert!(tokens.verify(&other.access_token).await.is_ok());
    }

    #[tokio::test]
    async fn revokes_sessions_and_subjects() {
        let tokens = TokenService::new(jwt());
        let phone = tokens.issue(Claims::new("1")).await.unwrap();
        let laptop = tokens.issue(Claims::new("1")).await.unwrap();
        let someone = tokens.issue(Claims::new("2")).await.unwrap();

        tokens.revoke(&phone.refresh_token).await.unwrap();
        tokens.revoke("unknown").await.unwrap();
        assert_revoked(tokens.verify(&phone.access_token).await);
        assert!(tokens.verify(&laptop.access_token).await.is_ok());

        tokens.revoke_subject("1").await.unwrap();
        assert_revoked(tokens.verify(&laptop.access_token).await);
        assert!(tokens.verify(&someone.access_token).await.is_ok());
    }

    #[tokio::test]
    async fn expires_idle_and_old_sessions() {
        let idle = TokenService::new(jwt()).refresh_ttl(Duration::ZERO);
        let pair = idle.issue(Claims::new("1")).await.unwrap();
        assert!(matches!(
            idle.refresh(&pair.refresh_token).await,
            Err(AuthError::ExpiredToken)
        ));

        let short = TokenService::new(jwt()).session_ttl(Duration::from_secs(60));
        let pair = short.issue(Claims::new("1")).await.unwrap();
        assert!(pair.refresh_expires_in <= 60);
        let next = short.refresh(&pair.refresh_token).await.unwrap();
        assert!(next.refresh_expires_in <= 60);
    }

    #[tokio::test]
    async fn reload_updates_claims_or_keeps_the_token() {
        let tokens = TokenService::new(jwt());
        let pair = tokens.issue(Claims::new("1")).await.unwrap();

        let refused = tokens
            .refresh_with(&pair.refresh_token, |_| async { Err(AuthError::Forbidden) })
            .await;
        assert!(matches!(refused, Err(AuthError::Forbidden)));

        let next = tokens
            .refresh_with(&pair.refresh_token, |claims| async {
                Ok(claims.role("admin"))
            })
            .await
            .unwrap();
        let claims = tokens.verify(&next.access_token).await.unwrap();
        assert_eq!(claims.roles, ["admin"]);
    }

    #[tokio::test]
    async fn rejects_tokens_without_a_session() {
        let tokens = TokenService::new(jwt());
        let token = jwt().sign(Claims::new("1")).unwrap();
        assert!(matches!(
            tokens.verify(&token).await,
            Err(AuthError::InvalidToken)
        ));
    }
}
