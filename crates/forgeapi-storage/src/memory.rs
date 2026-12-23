use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};

use forgeapi_core::{Body, BoxFuture, Bytes};
use http_body_util::BodyExt;

use crate::{Storage, StorageError, StoredFile, validate_key};

/// Files kept in memory, for tests and development. Clones share them.
#[derive(Debug, Clone, Default)]
pub struct MemoryStorage {
    files: Arc<RwLock<HashMap<String, Bytes>>>,
}

impl MemoryStorage {
    /// An empty storage.
    pub fn new() -> Self {
        Self::default()
    }

    fn file(&self, key: &str) -> Option<Bytes> {
        let files = self.files.read().unwrap_or_else(PoisonError::into_inner);
        files.get(key).cloned()
    }
}

impl Storage for MemoryStorage {
    fn put<'a>(&'a self, key: &'a str, content: Body) -> BoxFuture<'a, Result<u64, StorageError>> {
        Box::pin(async move {
            validate_key(key)?;
            let content = BodyExt::collect(content)
                .await
                .map_err(StorageError::Content)?
                .to_bytes();
            let size = content.len() as u64;
            let mut files = self.files.write().unwrap_or_else(PoisonError::into_inner);
            files.insert(key.to_owned(), content);
            Ok(size)
        })
    }

    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<Option<StoredFile>, StorageError>> {
        Box::pin(async move {
            validate_key(key)?;
            Ok(self.file(key).map(|content| StoredFile {
                size: content.len() as u64,
                body: Body::from(content),
            }))
        })
    }

    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<bool, StorageError>> {
        Box::pin(async move {
            validate_key(key)?;
            let mut files = self.files.write().unwrap_or_else(PoisonError::into_inner);
            Ok(files.remove(key).is_some())
        })
    }

    fn exists<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<bool, StorageError>> {
        Box::pin(async move {
            validate_key(key)?;
            Ok(self.file(key).is_some())
        })
    }
}
