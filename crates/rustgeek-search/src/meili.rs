//! Meilisearch client.

use std::fmt;

use serde::Serialize;
use serde_json::Value;

use crate::{SearchError, client, required};

/// A Meilisearch server.
#[derive(Clone)]
pub struct Meilisearch {
    http: reqwest::Client,
    url: String,
    key: String,
}

impl fmt::Debug for Meilisearch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Meilisearch")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

impl Meilisearch {
    /// Connects to `url` with an API key. The key may be empty for a local
    /// server that does not require one.
    pub fn new(url: &str, key: impl Into<String>) -> Result<Self, SearchError> {
        required("url", url)?;
        Ok(Self {
            http: client()?,
            url: url.trim().trim_end_matches('/').to_owned(),
            key: key.into(),
        })
    }

    /// Adds or replaces one document in `index`.
    pub async fn add(&self, index: &str, document: &impl Serialize) -> Result<(), SearchError> {
        required("index", index)?;
        let document = serde_json::to_value(document).map_err(SearchError::backend)?;
        self.send(
            self.http
                .post(format!("{}/indexes/{index}/documents", self.url))
                .json(&vec![document]),
        )
        .await?;
        Ok(())
    }

    /// Searches `index` and returns the `hits` array.
    pub async fn search(&self, index: &str, query: &str) -> Result<Vec<Value>, SearchError> {
        required("index", index)?;
        let body = self
            .send(
                self.http
                    .post(format!("{}/indexes/{index}/search", self.url))
                    .json(&serde_json::json!({ "q": query })),
            )
            .await?;
        Ok(body
            .get("hits")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }

    /// Removes the document whose primary key is `id`.
    pub async fn delete(&self, index: &str, id: &str) -> Result<(), SearchError> {
        required("index", index)?;
        required("id", id)?;
        self.send(
            self.http
                .delete(format!("{}/indexes/{index}/documents/{id}", self.url)),
        )
        .await?;
        Ok(())
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<Value, SearchError> {
        let request = if self.key.is_empty() {
            request
        } else {
            request.bearer_auth(&self.key)
        };
        let response = request.send().await.map_err(SearchError::backend)?;
        let status = response.status();
        let body = response.bytes().await.map_err(SearchError::backend)?;
        if !status.is_success() {
            return Err(SearchError::backend(format!(
                "Meilisearch returned {status}"
            )));
        }
        if body.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&body).map_err(SearchError::backend)
    }
}
