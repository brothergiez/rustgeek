//! Amazon S3 and S3-compatible object stores.

use std::fmt;
use std::sync::Arc;

use object_store::aws::AmazonS3Builder;
use rustgeek_core::{Body, BoxFuture};
use rustgeek_storage::{Storage, StorageError, StoredFile};

use crate::store::{ObjectStorage, required};

/// Connection settings for S3 or an S3-compatible store.
#[derive(Clone)]
pub struct S3Config {
    /// Bucket name.
    pub bucket: String,
    /// Region, such as `us-east-1` or `sgp1`.
    pub region: String,
    /// Access key. Empty uses the AWS credential chain.
    pub access_key_id: String,
    /// Secret key. Empty uses the AWS credential chain.
    pub secret_access_key: String,
    /// Custom endpoint. `None` talks to Amazon S3.
    pub endpoint: Option<String>,
    /// Allow plain HTTP. Needed for a local MinIO.
    pub allow_http: bool,
    /// Virtual-hosted-style URLs. Custom endpoints usually need path style.
    pub virtual_hosted: bool,
}

impl fmt::Debug for S3Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("S3Config")
            .field("bucket", &self.bucket)
            .field("region", &self.region)
            .field("endpoint", &self.endpoint)
            .field("allow_http", &self.allow_http)
            .field("virtual_hosted", &self.virtual_hosted)
            .finish_non_exhaustive()
    }
}

/// Files in an S3 bucket.
///
/// The same client talks to MinIO, DigitalOcean Spaces and Aliyun OSS when
/// [`S3Storage::compatible`] is used.
#[derive(Clone, Debug)]
pub struct S3Storage {
    inner: ObjectStorage,
}

impl S3Storage {
    /// Connects with `config`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError`] when the bucket is empty or the client cannot
    /// be built.
    pub fn new(config: S3Config) -> Result<Self, StorageError> {
        required("bucket", &config.bucket)?;
        required("region", &config.region)?;
        let mut builder = AmazonS3Builder::new()
            .with_bucket_name(&config.bucket)
            .with_region(&config.region)
            .with_allow_http(config.allow_http)
            .with_virtual_hosted_style_request(config.virtual_hosted);
        if !config.access_key_id.is_empty() {
            builder = builder.with_access_key_id(&config.access_key_id);
        }
        if !config.secret_access_key.is_empty() {
            builder = builder.with_secret_access_key(&config.secret_access_key);
        }
        if let Some(endpoint) = &config.endpoint {
            required("endpoint", endpoint)?;
            builder = builder.with_endpoint(endpoint);
        }
        let store = builder.build().map_err(build_error)?;
        Ok(Self {
            inner: ObjectStorage::new(Arc::new(store), "s3"),
        })
    }

    /// Connects to Amazon S3 with the default credential chain.
    ///
    /// # Errors
    ///
    /// Same as [`new`](Self::new).
    pub fn aws(bucket: impl Into<String>, region: impl Into<String>) -> Result<Self, StorageError> {
        Self::new(S3Config {
            bucket: bucket.into(),
            region: region.into(),
            access_key_id: String::new(),
            secret_access_key: String::new(),
            endpoint: None,
            allow_http: false,
            virtual_hosted: true,
        })
    }

    /// Connects to an S3-compatible endpoint with path-style requests.
    ///
    /// Use this for MinIO, DigitalOcean Spaces and Aliyun OSS. Pass the
    /// service endpoint, not a bucket hostname: MinIO
    /// `http://127.0.0.1:9000`, Spaces `https://sgp1.digitaloceanspaces.com`,
    /// OSS `https://s3.oss-ap-southeast-5.aliyuncs.com`. An `http://`
    /// endpoint enables plain HTTP. A store that requires virtual-hosted
    /// URLs can set [`S3Config::virtual_hosted`].
    ///
    /// # Errors
    ///
    /// Same as [`new`](Self::new).
    pub fn compatible(
        endpoint: impl Into<String>,
        bucket: impl Into<String>,
        region: impl Into<String>,
        access_key_id: impl Into<String>,
        secret_access_key: impl Into<String>,
    ) -> Result<Self, StorageError> {
        let endpoint = endpoint.into();
        let allow_http = endpoint.starts_with("http://");
        Self::new(S3Config {
            bucket: bucket.into(),
            region: region.into(),
            access_key_id: access_key_id.into(),
            secret_access_key: secret_access_key.into(),
            endpoint: Some(endpoint),
            allow_http,
            virtual_hosted: false,
        })
    }
}

impl Storage for S3Storage {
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

fn build_error(error: object_store::Error) -> StorageError {
    StorageError::Io(std::io::Error::other(error.to_string()))
}
