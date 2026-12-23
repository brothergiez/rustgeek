use std::fmt;
use std::sync::Arc;

use argon2::{
    Algorithm, Argon2, Params, PasswordHash, PasswordHasher as _, PasswordVerifier as _, Version,
    password_hash,
};
use tokio::sync::Semaphore;

use crate::AuthError;

/// Longest accepted password, in bytes. Longer input only wastes CPU time.
const MAX_PASSWORD_BYTES: usize = 4096;

/// Argon2id password hashing.
///
/// Hashes are [PHC strings] that record their parameters, so stored passwords
/// keep verifying after you change them; [`PasswordHasher::needs_rehash`] tells
/// you which ones to upgrade at the next login.
///
/// Hashing is deliberately slow and memory hungry, so it runs on Tokio's blocking
/// threads, and only as many hashes run at once as there are CPU cores.
///
/// ```
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> Result<(), forgeapi_auth::AuthError> {
/// use forgeapi_auth::PasswordHasher;
///
/// let passwords = PasswordHasher::new();
/// let hash = passwords.hash("correct horse battery staple").await?;
/// assert!(passwords.verify("correct horse battery staple", Some(&hash)).await?);
/// assert!(!passwords.verify("wrong", Some(&hash)).await?);
/// # Ok(())
/// # }
/// ```
///
/// [PHC strings]: https://github.com/P-H-C/phc-string-format
#[derive(Clone)]
pub struct PasswordHasher {
    params: Params,
    permits: Arc<Semaphore>,
}

impl Default for PasswordHasher {
    fn default() -> Self {
        Self::from_params(Params::default())
    }
}

impl PasswordHasher {
    /// Uses 19 MiB of memory, 2 iterations and 1 lane, the OWASP recommendation.
    pub fn new() -> Self {
        Self::default()
    }

    /// Uses custom Argon2id costs.
    pub fn with_params(
        memory_kib: u32,
        iterations: u32,
        parallelism: u32,
    ) -> Result<Self, AuthError> {
        Params::new(memory_kib, iterations, parallelism, None)
            .map(Self::from_params)
            .map_err(|error| AuthError::Configuration(format!("Argon2 parameters: {error}")))
    }

    fn from_params(params: Params) -> Self {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        Self {
            params,
            permits: Arc::new(Semaphore::new(cores)),
        }
    }

    /// Limits how many hashes are computed at once.
    #[must_use]
    pub fn max_concurrency(mut self, hashes: usize) -> Self {
        self.permits = Arc::new(Semaphore::new(hashes.max(1)));
        self
    }

    /// Hashes a password with a random salt.
    pub async fn hash(&self, password: impl Into<String>) -> Result<String, AuthError> {
        let password = password.into();
        if password.len() > MAX_PASSWORD_BYTES {
            return Err(AuthError::PasswordTooLong);
        }
        let argon2 = self.argon2();
        self.blocking(move || {
            argon2
                .hash_password(password.as_bytes())
                .map(|hash| hash.to_string())
                .map_err(|error| AuthError::internal(error.to_string()))
        })
        .await
    }

    /// Checks a password against a stored hash.
    ///
    /// Pass `None` when the account does not exist: the call still takes as long
    /// as a real check and returns `false`, so response times do not reveal which
    /// accounts exist. An error means the stored hash is unreadable.
    pub async fn verify(
        &self,
        password: impl Into<String>,
        hash: Option<&str>,
    ) -> Result<bool, AuthError> {
        let password = password.into();
        if password.len() > MAX_PASSWORD_BYTES {
            return Ok(false);
        }
        let argon2 = self.argon2();
        let hash = hash.map(str::to_owned);
        self.blocking(move || match hash {
            Some(hash) => match argon2.verify_password(password.as_bytes(), hash.as_str()) {
                Ok(()) => Ok(true),
                Err(password_hash::Error::PasswordInvalid) => Ok(false),
                Err(error) => Err(AuthError::internal(format!(
                    "stored password hash is unreadable: {error}"
                ))),
            },
            None => {
                // The result is discarded; only the time spent matters.
                let _ = argon2.hash_password_with_salt(password.as_bytes(), &[0; 16]);
                Ok(false)
            }
        })
        .await
    }

    /// Whether `hash` was made with weaker or different settings than this hasher
    /// uses.
    pub fn needs_rehash(&self, hash: &str) -> bool {
        let Ok(parsed) = PasswordHash::new(hash) else {
            return true;
        };
        let Ok(params) = Params::try_from(&parsed) else {
            return true;
        };
        parsed.algorithm != Algorithm::Argon2id.ident()
            || parsed.version != Some(Version::V0x13.into())
            || params.m_cost() != self.params.m_cost()
            || params.t_cost() != self.params.t_cost()
            || params.p_cost() != self.params.p_cost()
    }

    fn argon2(&self) -> Argon2<'static> {
        Argon2::new(Algorithm::Argon2id, Version::V0x13, self.params.clone())
    }

    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, AuthError> + Send + 'static,
    ) -> Result<T, AuthError> {
        let permit = Arc::clone(&self.permits)
            .acquire_owned()
            .await
            .map_err(AuthError::internal)?;
        tokio::task::spawn_blocking(move || {
            // Held until the work ends, even if the request is cancelled.
            let _permit = permit;
            work()
        })
        .await
        .map_err(AuthError::internal)?
    }
}

impl fmt::Debug for PasswordHasher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordHasher")
            .field("memory_kib", &self.params.m_cost())
            .field("iterations", &self.params.t_cost())
            .field("parallelism", &self.params.p_cost())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fast() -> PasswordHasher {
        PasswordHasher::with_params(64, 1, 1).unwrap()
    }

    #[tokio::test]
    async fn hashes_and_verifies_with_argon2id() {
        let passwords = fast();
        let hash = passwords.hash("s3cret-password").await.unwrap();
        assert!(hash.starts_with("$argon2id$v=19$m=64,t=1,p=1$"), "{hash}");
        assert_ne!(hash, passwords.hash("s3cret-password").await.unwrap());

        assert!(
            passwords
                .verify("s3cret-password", Some(&hash))
                .await
                .unwrap()
        );
        assert!(
            !passwords
                .verify("S3cret-password", Some(&hash))
                .await
                .unwrap()
        );
        assert!(!passwords.verify("s3cret-password", None).await.unwrap());
    }

    #[tokio::test]
    async fn rejects_oversized_passwords_and_broken_hashes() {
        let passwords = fast();
        let long = "a".repeat(MAX_PASSWORD_BYTES + 1);
        assert!(matches!(
            passwords.hash(long.clone()).await,
            Err(AuthError::PasswordTooLong)
        ));
        assert!(!passwords.verify(long, None).await.unwrap());
        assert!(passwords.verify("x", Some("not a hash")).await.is_err());
    }

    #[tokio::test]
    async fn detects_outdated_hashes() {
        let old = fast().hash("password").await.unwrap();
        assert!(!fast().needs_rehash(&old));
        assert!(PasswordHasher::new().needs_rehash(&old));
        assert!(fast().needs_rehash("$1$legacy"));

        // A hasher with new settings still verifies old hashes.
        assert!(
            PasswordHasher::with_params(128, 1, 1)
                .unwrap()
                .verify("password", Some(&old))
                .await
                .unwrap()
        );
    }
}
