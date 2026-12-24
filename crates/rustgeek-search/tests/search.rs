//! Integration tests. They run when the matching URL is set.
#![allow(missing_docs)]

#[cfg(feature = "meilisearch")]
#[tokio::test]
async fn indexes_and_finds_a_meilisearch_document() {
    let Ok(url) = std::env::var("RUSTGEEK_TEST_MEILI_URL") else {
        eprintln!("RUSTGEEK_TEST_MEILI_URL is not set; skipping");
        return;
    };
    let key = std::env::var("RUSTGEEK_TEST_MEILI_KEY").unwrap_or_default();
    let search = rustgeek_search::Meilisearch::new(&url, key).unwrap();
    let id = format!("geek-{}", std::process::id());
    search
        .add(
            "geek_test",
            &serde_json::json!({ "id": id, "title": "blue shirt" }),
        )
        .await
        .unwrap();
    // Meilisearch indexes asynchronously.
    let mut hits = Vec::new();
    for _ in 0..20 {
        hits = search.search("geek_test", "blue").await.unwrap();
        if hits.iter().any(|hit| hit["id"] == id) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    assert!(hits.iter().any(|hit| hit["id"] == id), "{hits:?}");
    search.delete("geek_test", &id).await.unwrap();
}

#[cfg(feature = "elasticsearch")]
#[tokio::test]
async fn indexes_and_finds_an_elasticsearch_document() {
    let Ok(url) = std::env::var("RUSTGEEK_TEST_ELASTIC_URL") else {
        eprintln!("RUSTGEEK_TEST_ELASTIC_URL is not set; skipping");
        return;
    };
    let key = std::env::var("RUSTGEEK_TEST_ELASTIC_KEY").ok();
    let search = rustgeek_search::Elasticsearch::new(&url, key).unwrap();
    let id = format!("geek-{}", std::process::id());
    search
        .add(
            "geek-test",
            &id,
            &serde_json::json!({ "title": "blue shirt" }),
        )
        .await
        .unwrap();
    let hits = search.search("geek-test", "blue").await.unwrap();
    assert!(
        hits.iter().any(|hit| hit["title"] == "blue shirt"),
        "{hits:?}"
    );
    search.delete("geek-test", &id).await.unwrap();
}
