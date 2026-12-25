//! Object storage for RustGeek.
//!
//! Enable a backend with the `s3`, `azure` or `gcs` feature. Each type
//! implements [`rustgeek_storage::Storage`], so handlers can keep using
//! `put`, `get`, `delete` and `exists`.
//!
//! [`S3Storage`] also talks to MinIO, DigitalOcean Spaces, Aliyun OSS and
//! other services that speak the S3 API. Use [`S3Storage::compatible`] for
//! those.
//!
//! An upload is buffered before it is sent. Downloads stream.

#[cfg(any(feature = "s3", feature = "azure", feature = "gcs"))]
mod store;

#[cfg(feature = "azure")]
mod azure;
#[cfg(feature = "gcs")]
mod gcs;
#[cfg(feature = "s3")]
mod s3;

#[cfg(feature = "azure")]
pub use azure::{AzureConfig, AzureStorage};
#[cfg(feature = "gcs")]
pub use gcs::{GcsConfig, GcsStorage};
#[cfg(feature = "s3")]
pub use s3::{S3Config, S3Storage};

#[cfg(test)]
mod tests {
    #[cfg(any(feature = "s3", feature = "azure", feature = "gcs"))]
    use rustgeek_storage::StorageError;

    #[cfg(feature = "s3")]
    #[test]
    fn rejects_an_empty_bucket() {
        let error =
            super::S3Storage::compatible("http://127.0.0.1:9000", "", "us-east-1", "key", "secret")
                .unwrap_err();
        assert!(matches!(error, StorageError::Io(_)));
    }

    #[cfg(feature = "s3")]
    #[test]
    fn hides_s3_secrets_in_debug() {
        let config = super::S3Config {
            bucket: "uploads".into(),
            region: "us-east-1".into(),
            access_key_id: "AKIAEXAMPLE".into(),
            secret_access_key: "super-secret".into(),
            endpoint: None,
            allow_http: false,
            virtual_hosted: true,
        };
        let debug = format!("{config:?}");
        assert!(!debug.contains("super-secret"), "{debug}");
        assert!(!debug.contains("AKIAEXAMPLE"), "{debug}");
    }

    #[cfg(feature = "azure")]
    #[test]
    fn rejects_an_empty_container() {
        let error = super::AzureStorage::azure("account", "key", "").unwrap_err();
        assert!(matches!(error, StorageError::Io(_)));
    }

    #[cfg(feature = "azure")]
    #[test]
    fn hides_the_azure_key_in_debug() {
        let config = super::AzureConfig {
            account: "account".into(),
            access_key: "azure-secret".into(),
            container: "uploads".into(),
            endpoint: None,
            allow_http: false,
            emulator: false,
        };
        let debug = format!("{config:?}");
        assert!(!debug.contains("azure-secret"), "{debug}");
    }

    #[cfg(feature = "gcs")]
    #[test]
    fn rejects_an_empty_gcs_bucket() {
        let error = super::GcsStorage::gcs("").unwrap_err();
        assert!(matches!(error, StorageError::Io(_)));
    }

    #[cfg(feature = "gcs")]
    #[test]
    fn hides_the_gcs_key_in_debug() {
        let config = super::GcsConfig {
            bucket: "uploads".into(),
            service_account_key: Some("gcs-secret".into()),
            base_url: None,
            skip_signature: false,
        };
        let debug = format!("{config:?}");
        assert!(!debug.contains("gcs-secret"), "{debug}");
    }
}
