//! File storage.
//!
//! [`LocalStorage`] keeps files on disk and [`MemoryStorage`] keeps them in
//! tests. The `s3`, `azure` and `gcs` features add object stores that
//! implement the same [`Storage`] trait.

pub use rustgeek_storage::{
    LocalStorage, MemoryStorage, Storage, StorageError, StoredFile, unique_key, validate_key,
};

#[cfg(feature = "azure")]
pub use rustgeek_objects::{AzureConfig, AzureStorage};
#[cfg(feature = "gcs")]
pub use rustgeek_objects::{GcsConfig, GcsStorage};
#[cfg(feature = "s3")]
pub use rustgeek_objects::{S3Config, S3Storage};
