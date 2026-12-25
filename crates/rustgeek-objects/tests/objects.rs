//! Integration tests against MinIO, Azurite and a GCS emulator.
//!
//! Each backend runs when its variables are set; otherwise that test is skipped.
#![allow(missing_docs)]

#[cfg(any(feature = "s3", feature = "azure", feature = "gcs"))]
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(any(feature = "s3", feature = "azure", feature = "gcs"))]
use rustgeek_core::Body;
#[cfg(any(feature = "s3", feature = "azure", feature = "gcs"))]
use rustgeek_storage::Storage;

#[cfg(any(feature = "s3", feature = "azure", feature = "gcs"))]
fn unique(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{prefix}/{nanos}.txt")
}

#[cfg(any(feature = "s3", feature = "azure", feature = "gcs"))]
async fn round_trip(storage: &dyn Storage) {
    let key = unique("geek");
    assert!(!storage.exists(&key).await.unwrap());
    assert!(storage.get(&key).await.unwrap().is_none());

    let size = storage.put(&key, Body::from("hello")).await.unwrap();
    assert_eq!(size, 5);
    assert!(storage.exists(&key).await.unwrap());
    let file = storage.get(&key).await.unwrap().unwrap();
    assert_eq!(file.size, 5);
    assert_eq!(file.body.collect().await.unwrap(), "hello");

    assert!(storage.delete(&key).await.unwrap());
    assert!(!storage.delete(&key).await.unwrap());
    assert!(!storage.exists(&key).await.unwrap());
}

#[cfg(feature = "s3")]
#[tokio::test]
async fn stores_objects_in_an_s3_compatible_bucket() {
    let (Ok(endpoint), Ok(bucket), Ok(access), Ok(secret)) = (
        std::env::var("RUSTGEEK_TEST_S3_ENDPOINT"),
        std::env::var("RUSTGEEK_TEST_S3_BUCKET"),
        std::env::var("RUSTGEEK_TEST_S3_ACCESS_KEY"),
        std::env::var("RUSTGEEK_TEST_S3_SECRET_KEY"),
    ) else {
        eprintln!("S3 test variables are not set; skipping");
        return;
    };
    let region = std::env::var("RUSTGEEK_TEST_S3_REGION").unwrap_or_else(|_| "us-east-1".into());
    let storage =
        rustgeek_objects::S3Storage::compatible(endpoint, bucket, region, access, secret).unwrap();
    round_trip(&storage).await;
}

#[cfg(feature = "azure")]
#[tokio::test]
async fn stores_objects_in_an_azure_container() {
    let (Ok(endpoint), Ok(account), Ok(key), Ok(container)) = (
        std::env::var("RUSTGEEK_TEST_AZURE_ENDPOINT"),
        std::env::var("RUSTGEEK_TEST_AZURE_ACCOUNT"),
        std::env::var("RUSTGEEK_TEST_AZURE_KEY"),
        std::env::var("RUSTGEEK_TEST_AZURE_CONTAINER"),
    ) else {
        eprintln!("Azure test variables are not set; skipping");
        return;
    };
    let storage =
        rustgeek_objects::AzureStorage::emulator(endpoint, account, key, container).unwrap();
    round_trip(&storage).await;
}

#[cfg(feature = "gcs")]
#[tokio::test]
async fn stores_objects_in_a_gcs_bucket() {
    let (Ok(url), Ok(bucket)) = (
        std::env::var("RUSTGEEK_TEST_GCS_URL"),
        std::env::var("RUSTGEEK_TEST_GCS_BUCKET"),
    ) else {
        eprintln!("GCS test variables are not set; skipping");
        return;
    };
    let storage = rustgeek_objects::GcsStorage::emulator(bucket, url).unwrap();
    round_trip(&storage).await;
}
