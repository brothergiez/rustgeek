use std::fmt;

use forgeapi_core::{BoxFuture, HeaderMap, HeaderName};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::random::random_token;
use crate::{AuthError, Authenticator, Identity};

/// Shortest accepted API key.
const MIN_KEY_BYTES: usize = 32;

/// Authenticates machine clients by the key in their `x-api-key` header.
///
/// ```
/// use forgeapi_auth::{ApiKeys, Authenticate, Identity};
///
/// let key = ApiKeys::generate()?; // hand this to the client once
/// let keys = ApiKeys::new().key(&key, Identity::new("billing").role("service"))?;
/// let authenticate = Authenticate::new(keys);
/// # Ok::<(), forgeapi_auth::AuthError>(())
/// ```
///
/// Only digests of the keys are kept in memory, and they are compared in
/// constant time. To look keys up in a database, implement
/// [`Authenticator`] yourself.
#[derive(Clone)]
pub struct ApiKeys {
    header: HeaderName,
    keys: Vec<([u8; 32], Identity)>,
}

impl Default for ApiKeys {
    fn default() -> Self {
        Self {
            header: HeaderName::from_static("x-api-key"),
            keys: Vec::new(),
        }
    }
}

impl ApiKeys {
    /// Creates an empty set of keys.
    pub fn new() -> Self {
        Self::default()
    }

    /// Generates a random 256-bit key.
    pub fn generate() -> Result<String, AuthError> {
        random_token(MIN_KEY_BYTES)
    }

    /// Reads keys from another header.
    #[must_use]
    pub fn header(mut self, header: HeaderName) -> Self {
        self.header = header;
        self
    }

    /// Accepts `key` as `identity`. Keys must be at least 32 characters long, so
    /// that they cannot be guessed.
    pub fn key(mut self, key: impl AsRef<str>, identity: Identity) -> Result<Self, AuthError> {
        let key = key.as_ref();
        if key.len() < MIN_KEY_BYTES {
            return Err(AuthError::Configuration(format!(
                "API keys must be at least {MIN_KEY_BYTES} characters long"
            )));
        }
        self.keys.push((digest(key.as_bytes()), identity));
        Ok(self)
    }

    fn identify(&self, key: &[u8]) -> Option<&Identity> {
        let digest = digest(key);
        // Every key is compared, so timing does not reveal which one matched.
        self.keys.iter().fold(None, |found, (candidate, identity)| {
            if bool::from(candidate.ct_eq(&digest)) {
                Some(identity)
            } else {
                found
            }
        })
    }
}

fn digest(key: &[u8]) -> [u8; 32] {
    Sha256::digest(key).into()
}

impl Authenticator for ApiKeys {
    fn authenticate<'a>(
        &'a self,
        headers: &'a HeaderMap,
    ) -> BoxFuture<'a, Result<Option<Identity>, AuthError>> {
        let result = match headers.get(&self.header) {
            Some(key) => self
                .identify(key.as_bytes())
                .cloned()
                .map(Some)
                .ok_or(AuthError::InvalidApiKey),
            None => Ok(None),
        };
        Box::pin(std::future::ready(result))
    }
}

impl fmt::Debug for ApiKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiKeys")
            .field("header", &self.header)
            .field("keys", &self.keys.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forgeapi_core::HeaderValue;

    fn headers(key: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert("x-api-key", HeaderValue::from_str(key).unwrap());
        headers
    }

    #[tokio::test]
    async fn identifies_clients_by_key() {
        let (first, second) = (ApiKeys::generate().unwrap(), ApiKeys::generate().unwrap());
        assert_eq!(first.len(), 43);
        let keys = ApiKeys::new()
            .key(&first, Identity::new("one"))
            .unwrap()
            .key(&second, Identity::new("two"))
            .unwrap();

        let identity = keys.authenticate(&headers(&second)).await.unwrap();
        assert_eq!(identity.unwrap().subject(), "two");
        assert!(
            keys.authenticate(&HeaderMap::new())
                .await
                .unwrap()
                .is_none()
        );
        assert!(matches!(
            keys.authenticate(&headers(&first[1..])).await,
            Err(AuthError::InvalidApiKey)
        ));
        assert!(!format!("{keys:?}").contains(&first));
    }

    #[test]
    fn rejects_short_keys() {
        assert!(ApiKeys::new().key("secret", Identity::new("x")).is_err());
    }
}
