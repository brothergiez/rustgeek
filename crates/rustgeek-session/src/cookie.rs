//! Signed cookies.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::SessionError;
use crate::store::SessionRecord;

type HmacSha256 = Hmac<Sha256>;

/// Signs server session ids and cookie session payloads.
#[derive(Clone)]
pub struct CookieSigner {
    secret: Vec<u8>,
}

impl std::fmt::Debug for CookieSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CookieSigner").finish_non_exhaustive()
    }
}

impl CookieSigner {
    /// Uses `secret`. It must be at least 32 bytes.
    pub fn new(secret: impl AsRef<[u8]>) -> Result<Self, SessionError> {
        let secret = secret.as_ref();
        if secret.len() < 32 {
            return Err(SessionError::invalid(
                "session secret must be at least 32 bytes",
            ));
        }
        Ok(Self {
            secret: secret.to_vec(),
        })
    }

    /// `value.signature`
    pub fn sign(&self, value: &str) -> Result<String, SessionError> {
        Ok(format!("{value}.{}", self.mac(value)?))
    }

    /// Returns `value` when the signature matches.
    pub fn verify<'a>(&self, signed: &'a str) -> Result<&'a str, SessionError> {
        let (value, signature) = signed
            .rsplit_once('.')
            .ok_or_else(|| SessionError::invalid("session cookie is not signed"))?;
        let expected = self.mac(value)?;
        if signature.as_bytes().ct_eq(expected.as_bytes()).into() {
            Ok(value)
        } else {
            Err(SessionError::invalid(
                "session cookie signature does not match",
            ))
        }
    }

    fn mac(&self, value: &str) -> Result<String, SessionError> {
        let mut mac = HmacSha256::new_from_slice(&self.secret).map_err(SessionError::store)?;
        mac.update(value.as_bytes());
        Ok(URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes()))
    }
}

/// Keeps the session payload in the cookie itself.
#[derive(Debug, Clone)]
pub struct CookieSessions {
    signer: CookieSigner,
}

impl CookieSessions {
    /// Signs cookie payloads with `secret`.
    pub fn new(secret: impl AsRef<[u8]>) -> Result<Self, SessionError> {
        Ok(Self {
            signer: CookieSigner::new(secret)?,
        })
    }

    /// Reads a signed cookie.
    pub fn decode(&self, cookie: &str) -> Result<SessionRecord, SessionError> {
        let payload = self.signer.verify(cookie)?;
        let bytes = URL_SAFE_NO_PAD
            .decode(payload)
            .map_err(SessionError::store)?;
        let record: SessionRecord = serde_json::from_slice(&bytes).map_err(SessionError::store)?;
        if record.alive() {
            Ok(record)
        } else {
            Err(SessionError::invalid("session cookie expired"))
        }
    }

    /// Writes a signed cookie. The value must stay within a browser cookie.
    pub fn encode(&self, record: &SessionRecord) -> Result<String, SessionError> {
        let bytes = serde_json::to_vec(record).map_err(SessionError::store)?;
        let payload = URL_SAFE_NO_PAD.encode(bytes);
        let cookie = self.signer.sign(&payload)?;
        if cookie.len() > 3500 {
            return Err(SessionError::invalid("session cookie is too large"));
        }
        Ok(cookie)
    }
}

/// Reads one cookie from a `Cookie` header.
pub fn cookie_value<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header.split(';').find_map(|part| {
        let (key, value) = part.trim().split_once('=')?;
        (key == name).then_some(value)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn signs_and_rejects_a_changed_cookie() {
        let signer = CookieSigner::new("0123456789abcdef0123456789abcdef").unwrap();
        let signed = signer.sign("abc").unwrap();
        assert_eq!(signer.verify(&signed).unwrap(), "abc");
        assert!(signer.verify("abc.nope").is_err());
    }

    #[test]
    fn round_trips_a_cookie_session() {
        let store = CookieSessions::new("0123456789abcdef0123456789abcdef").unwrap();
        let mut record = SessionRecord::fresh(Duration::from_secs(60));
        record.data.insert("user".into(), serde_json::json!("ana"));
        let cookie = store.encode(&record).unwrap();
        assert_eq!(store.decode(&cookie).unwrap(), record);
    }
}
