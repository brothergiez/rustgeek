//! Google and GitHub login for RustGeek.
//!
//! [`OAuthClient::authorize_url`] starts the login. [`OAuthClient::login`]
//! exchanges the callback code and returns the provider profile.

use std::fmt;

use rustgeek_core::BoxError;
use rustgeek_error::GeekError;
use serde::Deserialize;

/// A signed-in user from Google or GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthUser {
    /// Stable subject from the provider.
    pub subject: String,
    /// Email address, when the provider returns one.
    pub email: Option<String>,
    /// Display name, when the provider returns one.
    pub name: Option<String>,
}

/// Why login failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum OAuthError {
    /// The provider could not be reached or rejected the code.
    Provider(BoxError),
    /// Client settings or the callback are not usable.
    Invalid(String),
}

impl OAuthError {
    fn provider(error: impl Into<BoxError>) -> Self {
        Self::Provider(error.into())
    }

    fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }
}

impl fmt::Display for OAuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Provider(error) => write!(f, "oauth login failed: {error}"),
            Self::Invalid(message) => write!(f, "invalid oauth request: {message}"),
        }
    }
}

impl std::error::Error for OAuthError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Provider(error) => Some(&**error),
            Self::Invalid(_) => None,
        }
    }
}

impl From<OAuthError> for GeekError {
    fn from(error: OAuthError) -> Self {
        match error {
            OAuthError::Invalid(_) => GeekError::bad_request("Invalid login"),
            OAuthError::Provider(error) => GeekError::internal("login failed").with_source(error),
        }
    }
}

/// Google or GitHub authorization-code client.
#[derive(Clone)]
pub struct OAuthClient {
    http: reqwest::Client,
    provider: Provider,
    client_id: String,
    client_secret: String,
    redirect_uri: String,
}

#[derive(Clone, Copy)]
enum Provider {
    Google,
    GitHub,
}

impl fmt::Debug for OAuthClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthClient")
            .field("client_id", &self.client_id)
            .field("redirect_uri", &self.redirect_uri)
            .finish_non_exhaustive()
    }
}

impl OAuthClient {
    /// Google OpenID login.
    pub fn google(
        client_id: impl Into<String>,
        client_secret: impl Into<String>,
        redirect_uri: impl Into<String>,
    ) -> Result<Self, OAuthError> {
        Self::new(Provider::Google, client_id, client_secret, redirect_uri)
    }

    /// GitHub login.
    pub fn github(
        client_id: impl Into<String>,
        client_secret: impl Into<String>,
        redirect_uri: impl Into<String>,
    ) -> Result<Self, OAuthError> {
        Self::new(Provider::GitHub, client_id, client_secret, redirect_uri)
    }

    fn new(
        provider: Provider,
        client_id: impl Into<String>,
        client_secret: impl Into<String>,
        redirect_uri: impl Into<String>,
    ) -> Result<Self, OAuthError> {
        let client_id = client_id.into();
        let client_secret = client_secret.into();
        let redirect_uri = redirect_uri.into();
        if client_id.trim().is_empty()
            || client_secret.trim().is_empty()
            || redirect_uri.trim().is_empty()
        {
            return Err(OAuthError::invalid(
                "client id, client secret and redirect URI are required",
            ));
        }
        let http = reqwest::Client::builder()
            .build()
            .map_err(OAuthError::provider)?;
        Ok(Self {
            http,
            provider,
            client_id,
            client_secret,
            redirect_uri,
        })
    }

    /// The URL that starts login. `state` must be unguessable and checked on
    /// the callback.
    pub fn authorize_url(&self, state: &str) -> String {
        let (endpoint, scope) = match self.provider {
            Provider::Google => (
                "https://accounts.google.com/o/oauth2/v2/auth",
                "openid email profile",
            ),
            Provider::GitHub => (
                "https://github.com/login/oauth/authorize",
                "read:user user:email",
            ),
        };
        format!(
            "{endpoint}?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}",
            enc(&self.client_id),
            enc(&self.redirect_uri),
            enc(scope),
            enc(state)
        )
    }

    /// Exchanges `code` and loads the user profile.
    pub async fn login(&self, code: &str) -> Result<OAuthUser, OAuthError> {
        if code.trim().is_empty() {
            return Err(OAuthError::invalid("code must not be empty"));
        }
        let token = self.exchange(code).await?;
        match self.provider {
            Provider::Google => self.google_user(&token).await,
            Provider::GitHub => self.github_user(&token).await,
        }
    }

    async fn exchange(&self, code: &str) -> Result<String, OAuthError> {
        let endpoint = match self.provider {
            Provider::Google => "https://oauth2.googleapis.com/token",
            Provider::GitHub => "https://github.com/login/oauth/access_token",
        };
        let response = self
            .http
            .post(endpoint)
            .header("Accept", "application/json")
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("client_id", self.client_id.as_str()),
                ("client_secret", self.client_secret.as_str()),
                ("redirect_uri", self.redirect_uri.as_str()),
            ])
            .send()
            .await
            .map_err(OAuthError::provider)?;
        if !response.status().is_success() {
            return Err(OAuthError::provider(format!(
                "token endpoint returned {}",
                response.status()
            )));
        }
        let body: TokenResponse = response.json().await.map_err(OAuthError::provider)?;
        body.access_token
            .filter(|token| !token.is_empty())
            .ok_or_else(|| OAuthError::provider("token response had no access token"))
    }

    async fn google_user(&self, token: &str) -> Result<OAuthUser, OAuthError> {
        let profile: GoogleProfile = self
            .http
            .get("https://openidconnect.googleapis.com/v1/userinfo")
            .bearer_auth(token)
            .send()
            .await
            .map_err(OAuthError::provider)?
            .error_for_status()
            .map_err(OAuthError::provider)?
            .json()
            .await
            .map_err(OAuthError::provider)?;
        Ok(OAuthUser {
            subject: profile.sub,
            email: profile.email,
            name: profile.name,
        })
    }

    async fn github_user(&self, token: &str) -> Result<OAuthUser, OAuthError> {
        let profile: GitHubProfile = self
            .github_get("https://api.github.com/user", token)
            .await?;
        let email = match profile.email {
            Some(email) => Some(email),
            None => self.github_email(token).await?,
        };
        Ok(OAuthUser {
            subject: profile.id.to_string(),
            email,
            name: profile.name.or(profile.login),
        })
    }

    async fn github_email(&self, token: &str) -> Result<Option<String>, OAuthError> {
        let emails: Vec<GitHubEmail> = self
            .github_get("https://api.github.com/user/emails", token)
            .await?;
        Ok(emails
            .into_iter()
            .find(|email| email.primary && email.verified)
            .map(|email| email.email))
    }

    async fn github_get<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        token: &str,
    ) -> Result<T, OAuthError> {
        self.http
            .get(url)
            .bearer_auth(token)
            .header("User-Agent", "rustgeek")
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .map_err(OAuthError::provider)?
            .error_for_status()
            .map_err(OAuthError::provider)?
            .json()
            .await
            .map_err(OAuthError::provider)
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
}

#[derive(Deserialize)]
struct GoogleProfile {
    sub: String,
    email: Option<String>,
    name: Option<String>,
}

#[derive(Deserialize)]
struct GitHubProfile {
    id: u64,
    login: Option<String>,
    name: Option<String>,
    email: Option<String>,
}

#[derive(Deserialize)]
struct GitHubEmail {
    email: String,
    primary: bool,
    verified: bool,
}

fn enc(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_authorize_urls_and_hides_the_secret() {
        let client =
            OAuthClient::google("client", "super-secret", "https://app.example/callback").unwrap();
        let url = client.authorize_url("abc");
        assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
        assert!(url.contains("state=abc"));
        assert!(!format!("{client:?}").contains("super-secret"));

        let github =
            OAuthClient::github("client", "super-secret", "https://app.example/callback").unwrap();
        assert!(
            github
                .authorize_url("xyz")
                .starts_with("https://github.com/login/oauth/authorize?")
        );
    }

    #[test]
    fn rejects_empty_settings() {
        assert!(OAuthClient::google("", "secret", "https://app.example/cb").is_err());
    }
}
