use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use crate::AuthError;

/// A URL-safe token made of `bytes` bytes from the operating system's CSPRNG.
pub(crate) fn random_token(bytes: usize) -> Result<String, AuthError> {
    let mut buffer = vec![0; bytes];
    getrandom::fill(&mut buffer).map_err(|error| AuthError::internal(error.to_string()))?;
    Ok(URL_SAFE_NO_PAD.encode(buffer))
}
