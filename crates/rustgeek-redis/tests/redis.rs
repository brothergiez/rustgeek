//! Run against a real server when `RUSTGEEK_TEST_REDIS_URL` is set, for example
//! `redis://127.0.0.1:56380`.
#![allow(missing_docs)]

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustgeek_cache::CacheStore;
use rustgeek_core::Bytes;
use rustgeek_jobs::conformance;
use rustgeek_redis::Redis;

/// A connection whose keys no other test run uses.
async fn redis(test: &str) -> Option<Redis> {
    let Ok(url) = std::env::var("RUSTGEEK_TEST_REDIS_URL") else {
        eprintln!("RUSTGEEK_TEST_REDIS_URL is not set; skipping");
        return None;
    };
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let redis = Redis::connect(&url).await.unwrap();
    redis.ping().await.unwrap();
    Some(redis.prefix(format!("forge-test-{test}-{unique}")))
}

#[tokio::test]
async fn queue_conforms() {
    if let Some(redis) = redis("queue").await {
        conformance::check(&redis.queue_store(), "q").await;
    }
}

#[tokio::test]
async fn caches_values() {
    let Some(redis) = redis("cache").await else {
        return;
    };
    let cache = redis.cache_store();
    let value = Bytes::from_static(b"a\0b");

    assert_eq!(cache.get("a").await.unwrap(), None);
    cache.set("a", value.clone(), None).await.unwrap();
    assert_eq!(cache.get("a").await.unwrap(), Some(value.clone()));
    assert!(!cache.add("a", value.clone(), None).await.unwrap());
    assert!(cache.delete("a").await.unwrap());
    assert!(!cache.delete("a").await.unwrap());

    let short = Some(Duration::from_millis(50));
    assert!(cache.add("a", value.clone(), short).await.unwrap());
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(cache.get("a").await.unwrap(), None);
}

#[tokio::test]
async fn deletes_by_literal_prefix() {
    let Some(redis) = redis("prefix").await else {
        return;
    };
    let cache = redis.cache_store();
    let keys = ["u[1]:a", "u[1]:b", "u1:c", "u*:d", "ux:e"];
    for key in keys {
        cache.set(key, Bytes::from("x"), None).await.unwrap();
    }

    assert_eq!(cache.delete_prefix("u[1]:").await.unwrap(), 2);
    assert_eq!(cache.delete_prefix("u*").await.unwrap(), 1);
    assert_eq!(cache.delete_prefix("u").await.unwrap(), 2);
}

#[tokio::test]
async fn typed_cache_and_queue_work_together() {
    let Some(redis) = redis("typed").await else {
        return;
    };
    let users = redis.cache().namespaced("users");
    users.set("1", "Ana").await.unwrap();
    assert_eq!(users.get::<String>("1").await.unwrap().unwrap(), "Ana");
    assert_eq!(users.clear().await.unwrap(), 1);
    assert_eq!(redis.queue().size().await.unwrap(), Default::default());
}
