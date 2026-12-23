//! Authentication and authorization, from `forgeapi-auth`.
//!
//! Enable it with the `auth` feature. [`AuthSettings`] reads the `[auth]`
//! configuration section:
//!
//! ```toml
//! [auth]
//! secret = "${JWT_SECRET}"   # at least 32 bytes
//! issuer = "my-api"
//! access_ttl = 900           # seconds
//! refresh_ttl = 1209600
//! session_ttl = 7776000
//! ```
//!
//! ```no_run
//! use forgeapi::auth::{AuthSettings, Authenticate, Identity, Require};
//! use forgeapi::prelude::*;
//!
//! async fn me(user: Identity) -> String {
//!     user.subject().to_owned()
//! }
//!
//! # fn main() -> ForgeResult<()> {
//! let config = Config::load()?;
//! let settings: AuthSettings = config.get_or_default("auth")?;
//! let tokens = settings.token_service()?;
//!
//! let mut app = ForgeApp::from_config(config)?;
//! app.group("/api", |api| {
//!     api.middleware(Authenticate::new(tokens.clone()));
//!     api.get("/me", me);
//!     api.get("/admin", || async { "secrets" })
//!         .middleware(Require::role("admin"));
//! });
//! # Ok(())
//! # }
//! ```

use std::time::Duration;

pub use forgeapi_auth::*;
use forgeapi_config::Secret;
use serde::Deserialize;

/// The `[auth]` configuration section.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct AuthSettings {
    /// HMAC secret of at least 32 bytes that signs access tokens.
    pub secret: Secret<String>,
    /// Token issuer, checked when set.
    pub issuer: Option<String>,
    /// Token audience, checked when set.
    pub audience: Option<String>,
    /// Lifetime of access tokens in seconds. Defaults to 15 minutes.
    pub access_ttl: u64,
    /// Idle lifetime of refresh tokens in seconds. Defaults to 14 days.
    pub refresh_ttl: u64,
    /// Maximum lifetime of a session in seconds. Defaults to 90 days.
    pub session_ttl: u64,
}

impl Default for AuthSettings {
    fn default() -> Self {
        Self {
            secret: Secret::default(),
            issuer: None,
            audience: None,
            access_ttl: 15 * 60,
            refresh_ttl: 14 * 24 * 60 * 60,
            session_ttl: 90 * 24 * 60 * 60,
        }
    }
}

impl AuthSettings {
    /// Default settings with `secret`.
    pub fn new(secret: impl Into<String>) -> Self {
        Self {
            secret: Secret::new(secret.into()),
            ..Self::default()
        }
    }

    /// An HS256 [`Jwt`] described by these settings.
    pub fn jwt(&self) -> Result<Jwt, AuthError> {
        if self.secret.expose().is_empty() {
            return Err(AuthError::Configuration(
                "auth.secret is not set".to_owned(),
            ));
        }
        let mut jwt = Jwt::hs256(self.secret.expose())?.ttl(Duration::from_secs(self.access_ttl));
        if let Some(issuer) = &self.issuer {
            jwt = jwt.issuer(issuer);
        }
        if let Some(audience) = &self.audience {
            jwt = jwt.audience(audience);
        }
        Ok(jwt)
    }

    /// A [`TokenService`] described by these settings, keeping sessions in memory.
    pub fn token_service(&self) -> Result<TokenService, AuthError> {
        Ok(TokenService::new(self.jwt()?)
            .refresh_ttl(Duration::from_secs(self.refresh_ttl))
            .session_ttl(Duration::from_secs(self.session_ttl)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, Format};

    #[test]
    fn reads_the_auth_section() {
        let config = Config::builder()
            .source(
                Format::Toml,
                "[auth]\nsecret = \"0123456789abcdef0123456789abcdef\"\naccess_ttl = 60",
            )
            .build()
            .unwrap();
        let settings: AuthSettings = config.get_or_default("auth").unwrap();
        assert_eq!(settings.jwt().unwrap().token_ttl(), Duration::from_secs(60));
        assert_eq!(settings.session_ttl, 7_776_000);
        assert!(!format!("{settings:?}").contains("0123456789"));
    }

    #[test]
    fn requires_a_secret() {
        let error = AuthSettings::default().jwt().unwrap_err();
        assert!(error.to_string().contains("auth.secret is not set"));
    }
}
