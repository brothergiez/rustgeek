//! Google Cloud Storage.

use std::fmt;
use std::sync::Arc;

use object_store::gcp::GoogleCloudStorageBuilder;
use rustgeek_core::{Body, BoxFuture};
use rustgeek_storage::{Storage, StorageError, StoredFile};

use crate::store::{ObjectStorage, required};

/// Connection settings for one GCS bucket.
#[derive(Clone, Default)]
pub struct GcsConfig {
    /// Bucket name.
    pub bucket: String,
    /// Service account JSON key. Empty uses application default credentials.
    pub service_account_key: Option<String>,
    /// Custom base URL, for an emulator.
    pub base_url: Option<String>,
    /// Skip request signing. Use only with a local emulator.
    pub skip_signature: bool,
}

impl fmt::Debug for GcsConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GcsConfig")
            .field("bucket", &self.bucket)
            .field("base_url", &self.base_url)
            .field("skip_signature", &self.skip_signature)
            .finish_non_exhaustive()
    }
}

/// Files in a Google Cloud Storage bucket.
#[derive(Clone, Debug)]
pub struct GcsStorage {
    inner: ObjectStorage,
}

impl GcsStorage {
    /// Connects with `config`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError`] when the bucket is empty or the client cannot
    /// be built.
    pub fn new(config: GcsConfig) -> Result<Self, StorageError> {
        required("bucket", &config.bucket)?;
        let mut builder = GoogleCloudStorageBuilder::new().with_bucket_name(&config.bucket);
        if let Some(key) = &config.service_account_key {
            required("service_account_key", key)?;
            builder = builder.with_service_account_key(key);
        } else if !config.skip_signature {
            builder = GoogleCloudStorageBuilder::from_env().with_bucket_name(&config.bucket);
        }
        if let Some(base_url) = &config.base_url {
            required("base_url", base_url)?;
            builder = builder.with_base_url(base_url);
        }
        if config.skip_signature {
            builder = builder.with_skip_signature(true);
        }
        let store = builder
            .build()
            .map_err(|error| StorageError::Io(std::io::Error::other(error.to_string())))?;
        Ok(Self {
            inner: ObjectStorage::new(Arc::new(store), "gcs"),
        })
    }

    /// Connects with application default credentials.
    ///
    /// # Errors
    ///
    /// Same as [`new`](Self::new).
    pub fn gcs(bucket: impl Into<String>) -> Result<Self, StorageError> {
        Self::new(GcsConfig {
            bucket: bucket.into(),
            ..GcsConfig::default()
        })
    }

    /// Connects to a local emulator that accepts unsigned requests.
    ///
    /// The client sends an empty token. `object_store` still looks up
    /// credentials on upload unless OAuth is disabled.
    ///
    /// # Errors
    ///
    /// Same as [`new`](Self::new).
    pub fn emulator(
        bucket: impl Into<String>,
        base_url: impl Into<String>,
    ) -> Result<Self, StorageError> {
        Self::new(GcsConfig {
            bucket: bucket.into(),
            base_url: Some(base_url.into()),
            skip_signature: true,
            // object_store 0.14 still fetches a token on PUT unless the
            // service account disables OAuth.
            service_account_key: Some(
                r#"{"private_key":"emulator","private_key_id":"emulator","client_email":"emulator@localhost","disable_oauth":true}"#
                    .into(),
            ),
        })
    }
}

impl Storage for GcsStorage {
    fn put<'a>(&'a self, key: &'a str, content: Body) -> BoxFuture<'a, Result<u64, StorageError>> {
        self.inner.put(key, content)
    }

    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<Option<StoredFile>, StorageError>> {
        self.inner.get(key)
    }

    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<bool, StorageError>> {
        self.inner.delete(key)
    }

    fn exists<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<bool, StorageError>> {
        self.inner.exists(key)
    }
}
