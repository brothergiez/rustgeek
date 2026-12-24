//! File storage for RustGeek.
//!
//! [`Storage`] is where an application keeps files: [`LocalStorage`] on disk,
//! [`MemoryStorage`] in tests. Object stores such as S3 live in
//! `rustgeek-objects`.
//! Content is streamed in both directions.
//!
//! ```
//! use rustgeek_storage::{MemoryStorage, Storage, StorageError, unique_key};
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> Result<(), StorageError> {
//! let storage = MemoryStorage::new();
//! // Never use a client's file name as the key: it may collide.
//! let key = format!("avatars/{}", unique_key("me.png"));
//! storage.put(&key, "image bytes".into()).await?;
//!
//! let file = storage.get(&key).await?.unwrap();
//! assert_eq!(file.size, 11);
//! # Ok(())
//! # }
//! ```

mod local;
mod memory;

use std::fmt;
use std::io;

use rustgeek_core::{
    Body, BoxError, BoxFuture, GeekError, HeaderValue, IntoResponse, Response, header,
};

pub use local::LocalStorage;
pub use memory::MemoryStorage;

/// A stored file.
#[derive(Debug)]
#[non_exhaustive]
pub struct StoredFile {
    /// Its length in bytes.
    pub size: u64,
    /// Its content.
    pub body: Body,
}

impl StoredFile {
    /// Describes a file of `size` bytes, as a [`Storage`] implementation returns.
    pub fn new(size: u64, body: Body) -> Self {
        Self { size, body }
    }
}

/// Sends the file as a download of unknown type, which a browser will not run.
/// Set `content-type` on the response when you know what it is.
impl IntoResponse for StoredFile {
    fn into_response(self) -> Response {
        let mut response = self.body.into_response();
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(self.size));
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        );
        headers.insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_static("attachment"),
        );
        headers.insert(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        );
        response
    }
}

/// Why a storage operation failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum StorageError {
    /// The key is not acceptable; see [`validate_key`].
    InvalidKey(String),
    /// Reading the content to store failed.
    Content(BoxError),
    /// The storage itself failed.
    Io(io::Error),
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidKey(key) => write!(f, "invalid storage key {key:?}"),
            Self::Content(error) => write!(f, "cannot read the content to store: {error}"),
            Self::Io(error) => write!(f, "storage failed: {error}"),
        }
    }
}

impl std::error::Error for StorageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidKey(_) => None,
            Self::Content(error) => Some(&**error),
            Self::Io(error) => Some(error),
        }
    }
}

impl From<io::Error> for StorageError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// An invalid key is `400`, an error of the request body keeps its own status,
/// such as `413`, and anything else is `500`.
impl From<StorageError> for GeekError {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::InvalidKey(_) => Self::bad_request("Invalid file name"),
            StorageError::Content(error) => match error.downcast::<Self>() {
                Ok(error) => *error,
                Err(error) => Self::internal(format!("cannot read the content to store: {error}")),
            },
            StorageError::Io(error) => Self::internal(format!("storage failed: {error}")),
        }
    }
}

impl IntoResponse for StorageError {
    fn into_response(self) -> Response {
        GeekError::from(self).into_response()
    }
}

/// Somewhere to keep files, addressed by keys such as `avatars/42.png`.
///
/// Implementations must check keys with [`validate_key`], and must not leave a
/// partial file behind when storing fails.
pub trait Storage: Send + Sync + 'static {
    /// Stores `content`, replacing any file of the same key, and returns its
    /// size.
    fn put<'a>(&'a self, key: &'a str, content: Body) -> BoxFuture<'a, Result<u64, StorageError>>;

    /// The file of `key`, or `None`.
    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<Option<StoredFile>, StorageError>>;

    /// Removes a file, returning whether there was one.
    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<bool, StorageError>>;

    /// Whether there is a file of `key`.
    fn exists<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<bool, StorageError>>;
}

/// Checks that a key is a relative path that stays where it is put.
///
/// Keys are segments separated by `/`, at most 1024 bytes in all. A segment is
/// 1 to 255 bytes, does not start with `.`, and has no `\`, `:` or control
/// characters.
pub fn validate_key(key: &str) -> Result<(), StorageError> {
    let segment_is_valid = |segment: &str| {
        !segment.is_empty()
            && segment.len() <= 255
            && !segment.starts_with('.')
            && !segment.contains(|c: char| c == '\\' || c == ':' || c.is_control())
    };
    if key.len() <= 1024 && key.split('/').all(segment_is_valid) {
        Ok(())
    } else {
        Err(StorageError::InvalidKey(key.to_owned()))
    }
}

/// Sixteen random bytes in hexadecimal.
fn random_name() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the operating system provides no randomness");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A new random key, keeping the extension of `file_name` when it is a short
/// alphanumeric one.
pub fn unique_key(file_name: &str) -> String {
    let extension = file_name.rsplit_once('.').map(|(_, extension)| extension);
    match extension {
        Some(extension)
            if (1..=10).contains(&extension.len())
                && extension.bytes().all(|byte| byte.is_ascii_alphanumeric()) =>
        {
            format!("{}.{}", random_name(), extension.to_ascii_lowercase())
        }
        _ => random_name(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_keys() {
        for key in ["a", "avatars/42.png", "a/b/c d é"] {
            assert!(validate_key(key).is_ok(), "{key:?}");
        }
        let long = "a".repeat(256);
        for key in [
            "", "/a", "a/", "a//b", "..", "../a", "a/../b", ".hidden", "a\\b", "c:x", "a\0",
            "a\nb", &long,
        ] {
            assert!(validate_key(key).is_err(), "{key:?}");
        }
    }

    #[test]
    fn unique_keys_keep_safe_extensions() {
        assert!(unique_key("Photo.JPG").ends_with(".jpg"));
        assert_eq!(unique_key("a.tar/../x").len(), 32);
        assert_eq!(unique_key("noext").len(), 32);
        assert_ne!(unique_key("a"), unique_key("a"));
    }
}
