#![allow(missing_docs)]

use futures_util::stream;
use rustgeek_core::{Body, ForgeError, IntoResponse, StatusCode};
use rustgeek_storage::{LocalStorage, MemoryStorage, Storage, StorageError, unique_key};

async fn check(storage: &dyn Storage) {
    let content: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();

    assert!(storage.get("a/b.bin").await.unwrap().is_none());
    assert!(!storage.exists("a/b.bin").await.unwrap());
    assert!(!storage.delete("a/b.bin").await.unwrap());

    let size = storage
        .put("a/b.bin", Body::from(content.clone()))
        .await
        .unwrap();
    assert_eq!(size, 200_000);
    assert!(storage.exists("a/b.bin").await.unwrap());
    let file = storage.get("a/b.bin").await.unwrap().unwrap();
    assert_eq!(file.size, 200_000);
    assert_eq!(file.body.collect().await.unwrap(), content);

    // Replacing.
    storage.put("a/b.bin", Body::from("new")).await.unwrap();
    let response = storage
        .get("a/b.bin")
        .await
        .unwrap()
        .unwrap()
        .into_response();
    assert_eq!(response.headers()["content-length"], "3");
    assert_eq!(response.headers()["content-disposition"], "attachment");

    // A failed upload changes nothing and keeps the error.
    let failing = Body::from_stream(stream::iter([
        Ok("partial"),
        Err(ForgeError::payload_too_large("too big")),
    ]));
    let error = storage.put("a/b.bin", failing).await.unwrap_err();
    assert_eq!(
        ForgeError::from(error).status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
    let file = storage.get("a/b.bin").await.unwrap().unwrap();
    assert_eq!(file.body.collect().await.unwrap(), "new");

    // Keys cannot leave the storage.
    for key in ["../x", "/etc/passwd", "a/../../x"] {
        let error = storage.put(key, Body::from("x")).await.unwrap_err();
        assert!(matches!(error, StorageError::InvalidKey(_)), "{key}");
        assert!(storage.get(key).await.is_err());
        assert!(storage.delete(key).await.is_err());
    }

    assert!(storage.delete("a/b.bin").await.unwrap());
    assert!(!storage.exists("a/b.bin").await.unwrap());
}

#[tokio::test]
async fn memory() {
    check(&MemoryStorage::new()).await;
}

#[tokio::test]
async fn local() {
    let root = std::env::temp_dir().join(unique_key("forge-storage-test"));
    let storage = LocalStorage::new(&root);
    check(&storage).await;

    // Nothing unfinished is left behind.
    let left: Vec<_> = std::fs::read_dir(root.join("a"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(left.is_empty(), "{left:?}");

    // A directory, and a path below a file, are not files.
    assert!(storage.get("a").await.unwrap().is_none());
    assert!(!storage.delete("a").await.unwrap());
    storage.put("plain", Body::from("x")).await.unwrap();
    assert!(!storage.exists("plain/below").await.unwrap());

    std::fs::remove_dir_all(root).unwrap();
}
