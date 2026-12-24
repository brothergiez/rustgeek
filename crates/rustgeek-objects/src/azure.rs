//! Azure Blob Storage.

use std::fmt;
use std::sync::Arc;

use object_store::azure::MicrosoftAzureBuilder;
use rustgeek_core::{Body, BoxFuture};
use rustgeek_storage::{Storage, StorageError, StoredFile};

use crate::store::{ObjectStorage, required};

/// Connection settings for one Azure container.
#[derive(Clone)]
pub struct AzureConfig {
    /// Storage account name.
    pub account: String,
    /// Account key.
    pub access_key: String,
    /// Container name.
    pub container: String,
    /// Custom endpoint, for Azurite. `None` uses Azure.
    pub endpoint: Option<String>,
    /// Allow plain HTTP.
    pub allow_http: bool,
    /// Use the Azurite development account layout.
    pub emulator: bool,
}

impl fmt::Debug for AzureConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AzureConfig")
            .field("account", &self.account)
            .field("container", &self.container)
            .field("endpoint", &self.endpoint)
            .field("allow_http", &self.allow_http)
            .field("emulator", &self.emulator)
            .finish_non_exhaustive()
    }
}

/// Files in an Azure Blob container.
#[derive(Clone, Debug)]
pub struct AzureStorage {
    inner: ObjectStorage,
}

impl AzureStorage {
    /// Connects with `config`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError`] when a required field is empty or the client
    /// cannot be built.
    pub fn new(config: AzureConfig) -> Result<Self, StorageError> {
        required("account", &config.account)?;
        required("access_key", &config.access_key)?;
        required("container", &config.container)?;
        let mut builder = MicrosoftAzureBuilder::new()
            .with_account(&config.account)
            .with_access_key(&config.access_key)
            .with_container_name(&config.container)
            .with_allow_http(config.allow_http);
        // The emulator flag ignores a custom endpoint and always talks to
        // port 10000. A custom endpoint, including Azurite on another port,
        // is enough on its own.
        if config.emulator && config.endpoint.is_none() {
            builder = builder.with_use_emulator(true);
        }
        if let Some(endpoint) = &config.endpoint {
            required("endpoint", endpoint)?;
            builder = builder.with_endpoint(endpoint.clone());
        }
        let store = builder
            .build()
            .map_err(|error| StorageError::Io(std::io::Error::other(error.to_string())))?;
        Ok(Self {
            inner: ObjectStorage::new(Arc::new(store), "azure"),
        })
    }

    /// Connects to Azure Blob Storage.
    ///
    /// # Errors
    ///
    /// Same as [`new`](Self::new).
    pub fn azure(
        account: impl Into<String>,
        access_key: impl Into<String>,
        container: impl Into<String>,
    ) -> Result<Self, StorageError> {
        Self::new(AzureConfig {
            account: account.into(),
            access_key: access_key.into(),
            container: container.into(),
            endpoint: None,
            allow_http: false,
            emulator: false,
        })
    }

    /// Connects to Azurite at `endpoint`, such as `http://127.0.0.1:10000/devstoreaccount1`.
    ///
    /// # Errors
    ///
    /// Same as [`new`](Self::new).
    pub fn emulator(
        endpoint: impl Into<String>,
        account: impl Into<String>,
        access_key: impl Into<String>,
        container: impl Into<String>,
    ) -> Result<Self, StorageError> {
        let endpoint = endpoint.into();
        let allow_http = endpoint.starts_with("http://");
        Self::new(AzureConfig {
            account: account.into(),
            access_key: access_key.into(),
            container: container.into(),
            endpoint: Some(endpoint),
            allow_http,
            emulator: true,
        })
    }
}

impl Storage for AzureStorage {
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
