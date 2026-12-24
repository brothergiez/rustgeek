//! Shared [`Storage`] implementation over an [`object_store::ObjectStore`].

use std::io;
use std::sync::Arc;

use futures_util::StreamExt;
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt};
use rustgeek_core::{Body, BoxFuture};
use rustgeek_storage::{Storage, StorageError, StoredFile, validate_key};

/// Files in one bucket or container.
#[derive(Clone)]
pub(crate) struct ObjectStorage {
    store: Arc<dyn ObjectStore>,
    label: &'static str,
}

impl ObjectStorage {
    pub(crate) fn new(store: Arc<dyn ObjectStore>, label: &'static str) -> Self {
        Self { store, label }
    }

    fn path(key: &str) -> Result<Path, StorageError> {
        validate_key(key)?;
        Ok(Path::from(key))
    }
}

impl std::fmt::Debug for ObjectStorage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObjectStorage")
            .field("backend", &self.label)
            .finish_non_exhaustive()
    }
}

impl Storage for ObjectStorage {
    fn put<'a>(&'a self, key: &'a str, content: Body) -> BoxFuture<'a, Result<u64, StorageError>> {
        Box::pin(async move {
            let path = Self::path(key)?;
            let bytes = content.collect().await.map_err(StorageError::Content)?;
            let size = bytes.len() as u64;
            self.store.put(&path, bytes.into()).await.map_err(backend)?;
            Ok(size)
        })
    }

    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<Option<StoredFile>, StorageError>> {
        Box::pin(async move {
            let path = Self::path(key)?;
            match self.store.get(&path).await {
                Ok(result) => {
                    let size = result.meta.size;
                    let stream = result
                        .into_stream()
                        .map(|chunk| chunk.map_err(|error| io::Error::other(error.to_string())));
                    Ok(Some(StoredFile::new(size, Body::from_stream(stream))))
                }
                Err(object_store::Error::NotFound { .. }) => Ok(None),
                Err(error) => Err(backend(error)),
            }
        })
    }

    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<bool, StorageError>> {
        Box::pin(async move {
            let path = Self::path(key)?;
            match self.store.head(&path).await {
                Ok(_) => {
                    self.store.delete(&path).await.map_err(backend)?;
                    Ok(true)
                }
                Err(object_store::Error::NotFound { .. }) => Ok(false),
                Err(error) => Err(backend(error)),
            }
        })
    }

    fn exists<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<bool, StorageError>> {
        Box::pin(async move {
            let path = Self::path(key)?;
            match self.store.head(&path).await {
                Ok(_) => Ok(true),
                Err(object_store::Error::NotFound { .. }) => Ok(false),
                Err(error) => Err(backend(error)),
            }
        })
    }
}

fn backend(error: object_store::Error) -> StorageError {
    StorageError::Io(io::Error::other(error.to_string()))
}

/// Rejects an empty setting without echoing a secret.
pub(crate) fn required(name: &str, value: &str) -> Result<(), StorageError> {
    if value.trim().is_empty() {
        Err(StorageError::Io(io::Error::other(format!(
            "{name} must not be empty"
        ))))
    } else {
        Ok(())
    }
}
