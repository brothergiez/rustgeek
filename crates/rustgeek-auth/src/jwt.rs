use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jsonwebtoken::errors::ErrorKind;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::AuthError;
use crate::random::random_token;

/// Shortest accepted HMAC secret, matching the output size of SHA-256.
const MIN_SECRET_BYTES: usize = 32;

/// Default lifetime of an issued token: 15 minutes.
const DEFAULT_TTL: Duration = Duration::from_secs(15 * 60);

/// The claims of a ForgeApi access token.
///
/// ```
/// use rustgeek_auth::Claims;
///
/// let claims = Claims::new("user-42")
///     .role("admin")
///     .permission("reports:read")
///     .claim("tenant", "acme");
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Claims {
    /// Who the token is about.
    pub sub: String,
    /// Roles granted to the subject.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<String>,
    /// Permissions granted to the subject directly.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<String>,
    /// Expiry, in seconds since the Unix epoch. Set when the token is issued.
    #[serde(default)]
    pub exp: u64,
    /// Time of issue, in seconds since the Unix epoch.
    #[serde(default)]
    pub iat: u64,
    /// The token is not valid before this time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nbf: Option<u64>,
    /// Issuer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iss: Option<String>,
    /// Audience: a string or a list of strings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aud: Option<Value>,
    /// Unique id of this token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jti: Option<String>,
    /// Session the token belongs to, used to revoke it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sid: Option<String>,
    /// Any other claims.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Claims {
    /// Claims about `subject`.
    pub fn new(subject: impl Into<String>) -> Self {
        Self {
            sub: subject.into(),
            roles: Vec::new(),
            permissions: Vec::new(),
            exp: 0,
            iat: 0,
            nbf: None,
            iss: None,
            aud: None,
            jti: None,
            sid: None,
            extra: Map::new(),
        }
    }

    /// Adds a role.
    #[must_use]
    pub fn role(mut self, role: impl Into<String>) -> Self {
        self.roles.push(role.into());
        self
    }

    /// Adds several roles.
    #[must_use]
    pub fn roles<R: Into<String>>(mut self, roles: impl IntoIterator<Item = R>) -> Self {
        self.roles.extend(roles.into_iter().map(Into::into));
        self
    }

    /// Adds a permission.
    #[must_use]
    pub fn permission(mut self, permission: impl Into<String>) -> Self {
        self.permissions.push(permission.into());
        self
    }

    /// Adds a custom claim. Registered claim names such as `exp` or `sub` are
    /// ignored; set those through their fields.
    #[must_use]
    pub fn claim(mut self, name: impl Into<String>, value: impl Into<Value>) -> Self {
        let name = name.into();
        let reserved = [
            "sub",
            "roles",
            "permissions",
            "exp",
            "iat",
            "nbf",
            "iss",
            "aud",
            "jti",
            "sid",
        ];
        if !reserved.contains(&name.as_str()) {
            self.extra.insert(name, value.into());
        }
        self
    }
}

/// Signs and verifies JSON Web Tokens.
///
/// A `Jwt` accepts exactly one algorithm, the one its key was made for, so a
/// token cannot choose how it is verified. Issued tokens always expire.
///
/// ```
/// use rustgeek_auth::{Claims, Jwt};
///
/// let jwt = Jwt::hs256("a-secret-of-at-least-32-bytes-long!")?
///     .issuer("https://api.example.com");
///
/// let token = jwt.sign(Claims::new("user-42").role("admin"))?;
/// assert_eq!(jwt.verify(&token)?.sub, "user-42");
/// # Ok::<(), rustgeek_auth::AuthError>(())
/// ```
#[derive(Clone)]
pub struct Jwt {
    keys: Arc<Keys>,
    algorithm: Algorithm,
    issuer: Option<String>,
    audience: Option<String>,
    ttl: Duration,
    leeway: Duration,
}

struct Keys {
    /// `None` when tokens can only be verified.
    signing: Option<EncodingKey>,
    verifying: DecodingKey,
}

impl Jwt {
    fn from_keys(
        algorithm: Algorithm,
        signing: Option<EncodingKey>,
        verifying: DecodingKey,
    ) -> Self {
        Self {
            keys: Arc::new(Keys { signing, verifying }),
            algorithm,
            issuer: None,
            audience: None,
            ttl: DEFAULT_TTL,
            leeway: Duration::ZERO,
        }
    }

    /// HMAC with SHA-256 and a shared secret of at least 32 bytes.
    pub fn hs256(secret: impl AsRef<[u8]>) -> Result<Self, AuthError> {
        let secret = secret.as_ref();
        if secret.len() < MIN_SECRET_BYTES {
            return Err(AuthError::Configuration(format!(
                "the JWT secret must be at least {MIN_SECRET_BYTES} bytes long"
            )));
        }
        Ok(Self::from_keys(
            Algorithm::HS256,
            Some(EncodingKey::from_secret(secret).map_err(key_error)?),
            DecodingKey::from_secret(secret).map_err(key_error)?,
        ))
    }

    /// RSA with SHA-256, from PEM encoded keys.
    pub fn rs256(private_pem: &[u8], public_pem: &[u8]) -> Result<Self, AuthError> {
        Ok(Self::from_keys(
            Algorithm::RS256,
            Some(EncodingKey::from_rsa_pem(private_pem).map_err(key_error)?),
            DecodingKey::from_rsa_pem(public_pem).map_err(key_error)?,
        ))
    }

    /// Verifies RS256 tokens issued elsewhere.
    pub fn rs256_verifier(public_pem: &[u8]) -> Result<Self, AuthError> {
        Ok(Self::from_keys(
            Algorithm::RS256,
            None,
            DecodingKey::from_rsa_pem(public_pem).map_err(key_error)?,
        ))
    }

    /// Ed25519, from PEM encoded keys.
    pub fn eddsa(private_pem: &[u8], public_pem: &[u8]) -> Result<Self, AuthError> {
        Ok(Self::from_keys(
            Algorithm::EdDSA,
            Some(EncodingKey::from_ed_pem(private_pem).map_err(key_error)?),
            DecodingKey::from_ed_pem(public_pem).map_err(key_error)?,
        ))
    }

    /// Verifies EdDSA tokens issued elsewhere.
    pub fn eddsa_verifier(public_pem: &[u8]) -> Result<Self, AuthError> {
        Ok(Self::from_keys(
            Algorithm::EdDSA,
            None,
            DecodingKey::from_ed_pem(public_pem).map_err(key_error)?,
        ))
    }

    /// Stamps issued tokens with this issuer and rejects other issuers.
    #[must_use]
    pub fn issuer(mut self, issuer: impl Into<String>) -> Self {
        self.issuer = Some(issuer.into());
        self
    }

    /// Stamps issued tokens with this audience and rejects tokens for others.
    #[must_use]
    pub fn audience(mut self, audience: impl Into<String>) -> Self {
        self.audience = Some(audience.into());
        self
    }

    /// Lifetime of issued tokens. Defaults to 15 minutes.
    #[must_use]
    pub fn ttl(mut self, ttl: Duration) -> Self {
        self.ttl = ttl;
        self
    }

    /// Clock difference tolerated when checking `exp` and `nbf`. Defaults to none.
    #[must_use]
    pub fn leeway(mut self, leeway: Duration) -> Self {
        self.leeway = leeway;
        self
    }

    /// Lifetime of issued tokens.
    pub fn token_ttl(&self) -> Duration {
        self.ttl
    }

    /// Signs `claims`, filling in the issue time, expiry, token id, issuer and
    /// audience.
    pub fn sign(&self, mut claims: Claims) -> Result<String, AuthError> {
        let Some(key) = &self.keys.signing else {
            return Err(AuthError::Configuration(
                "this Jwt can only verify tokens".to_owned(),
            ));
        };
        let now = now();
        claims.iat = now;
        claims.exp = now.saturating_add(self.ttl.as_secs());
        claims.jti = Some(random_token(16)?);
        if let Some(issuer) = &self.issuer {
            claims.iss = Some(issuer.clone());
        }
        if let Some(audience) = &self.audience {
            claims.aud = Some(Value::String(audience.clone()));
        }
        jsonwebtoken::encode(&Header::new(self.algorithm), &claims, key)
            .map_err(AuthError::internal)
    }

    /// Checks the signature, expiry, issuer and audience of a token and returns
    /// its claims.
    pub fn verify(&self, token: &str) -> Result<Claims, AuthError> {
        let mut validation = Validation::new(self.algorithm);
        validation.leeway = self.leeway.as_secs();
        validation.validate_nbf = true;
        let mut required = vec!["exp", "sub"];
        if let Some(issuer) = &self.issuer {
            validation.set_issuer(&[issuer]);
            required.push("iss");
        }
        match &self.audience {
            Some(audience) => {
                validation.set_audience(&[audience]);
                required.push("aud");
            }
            // A token meant for a specific audience is not meant for us.
            None => validation.validate_aud = true,
        }
        validation.set_required_spec_claims(&required);

        jsonwebtoken::decode::<Claims>(token, &self.keys.verifying, &validation)
            .map(|data| data.claims)
            .map_err(|error| match error.kind() {
                ErrorKind::ExpiredSignature => AuthError::ExpiredToken,
                _ => AuthError::InvalidToken,
            })
    }
}

fn key_error(error: jsonwebtoken::errors::Error) -> AuthError {
    AuthError::Configuration(format!("invalid JWT key: {error}"))
}

/// Seconds since the Unix epoch.
pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

impl fmt::Debug for Jwt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Jwt")
            .field("algorithm", &self.algorithm)
            .field("issuer", &self.issuer)
            .field("audience", &self.audience)
            .field("ttl", &self.ttl)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "0123456789abcdef0123456789abcdef";

    fn jwt() -> Jwt {
        Jwt::hs256(SECRET).unwrap()
    }

    #[test]
    fn round_trips_claims() {
        let jwt = jwt().issuer("forge").audience("web");
        let token = jwt
            .sign(
                Claims::new("42")
                    .role("admin")
                    .permission("a:b")
                    .claim("tenant", "acme")
                    .claim("exp", 1),
            )
            .unwrap();

        let claims = jwt.verify(&token).unwrap();
        assert_eq!(claims.sub, "42");
        assert_eq!(claims.roles, ["admin"]);
        assert_eq!(claims.permissions, ["a:b"]);
        assert_eq!(claims.extra["tenant"], "acme");
        assert_eq!(claims.exp - claims.iat, 900);
        assert_eq!(claims.iss.as_deref(), Some("forge"));
        assert!(claims.jti.is_some());
        assert_ne!(token, jwt.sign(Claims::new("42")).unwrap());
    }

    #[test]
    fn rejects_tampering_other_keys_and_other_audiences() {
        let token = jwt().sign(Claims::new("42")).unwrap();

        let mut tampered = token.clone();
        tampered.insert(token.len() - 5, 'x');
        let other = Jwt::hs256("another-secret-another-secret-123").unwrap();
        for result in [
            jwt().verify(&tampered),
            other.verify(&token),
            jwt().issuer("forge").verify(&token),
            jwt().audience("web").verify(&token),
            jwt().verify(&jwt().audience("web").sign(Claims::new("42")).unwrap()),
            jwt().verify("not.a.token"),
        ] {
            assert!(matches!(result, Err(AuthError::InvalidToken)), "{result:?}");
        }
    }

    #[test]
    fn rejects_expired_and_unsigned_tokens() {
        let expired = jsonwebtoken::encode(
            &Header::new(Algorithm::HS256),
            &serde_json::json!({ "sub": "42", "exp": now() - 10 }),
            &EncodingKey::from_secret(SECRET.as_bytes()).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            jwt().verify(&expired),
            Err(AuthError::ExpiredToken)
        ));
        assert!(
            jwt()
                .leeway(Duration::from_secs(60))
                .verify(&expired)
                .is_ok()
        );

        // {"alg":"none"}.{"sub":"42","exp":9999999999}.
        let unsigned = "eyJhbGciOiJub25lIn0.eyJzdWIiOiI0MiIsImV4cCI6OTk5OTk5OTk5OX0.";
        assert!(matches!(
            jwt().verify(unsigned),
            Err(AuthError::InvalidToken)
        ));
    }

    #[test]
    fn requires_long_secrets() {
        assert!(matches!(
            Jwt::hs256("short"),
            Err(AuthError::Configuration(_))
        ));
    }
}
