//! Elasticsearch and OpenSearch client.

use std::fmt;

use serde::Serialize;
use serde_json::Value;

use crate::{SearchError, client, required};

/// An Elasticsearch or OpenSearch server.
#[derive(Clone)]
pub struct Elasticsearch {
    http: reqwest::Client,
    url: String,
    api_key: Option<String>,
}

impl fmt::Debug for Elasticsearch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Elasticsearch")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

impl Elasticsearch {
    /// Connects to `url`. `api_key` is sent as `Authorization: ApiKey …` when
    /// present.
    pub fn new(url: &str, api_key: Option<String>) -> Result<Self, SearchError> {
        required("url", url)?;
        Ok(Self {
            http: client()?,
            url: url.trim().trim_end_matches('/').to_owned(),
            api_key,
        })
    }

    /// Indexes `document` under `id`.
    pub async fn add(
        &self,
        index: &str,
        id: &str,
        document: &impl Serialize,
    ) -> Result<(), SearchError> {
        required("index", index)?;
        required("id", id)?;
        self.send(
            self.http
                .put(format!("{}/{index}/_doc/{id}", self.url))
                .json(document),
        )
        .await?;
        Ok(())
    }

    /// Searches `index` with a `query_string` query and returns `_source` hits.
    pub async fn search(&self, index: &str, query: &str) -> Result<Vec<Value>, SearchError> {
        required("index", index)?;
        let body = self
            .send(
                self.http
                    .post(format!("{}/{index}/_search", self.url))
                    .json(&serde_json::json!({
                        "query": { "query_string": { "query": query } }
                    })),
            )
            .await?;
        let hits = body
            .pointer("/hits/hits")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(hits
            .into_iter()
            .filter_map(|hit| hit.get("_source").cloned())
            .collect())
    }

    /// Deletes the document `id`.
    pub async fn delete(&self, index: &str, id: &str) -> Result<(), SearchError> {
        required("index", index)?;
        required("id", id)?;
        self.send(self.http.delete(format!("{}/{index}/_doc/{id}", self.url)))
            .await?;
        Ok(())
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<Value, SearchError> {
        let request = match &self.api_key {
            Some(key) if !key.is_empty() => {
                request.header("Authorization", format!("ApiKey {key}"))
            }
            _ => request,
        };
        let response = request.send().await.map_err(SearchError::backend)?;
        let status = response.status();
        let body = response.bytes().await.map_err(SearchError::backend)?;
        if !status.is_success() {
            return Err(SearchError::backend(format!(
                "Elasticsearch returned {status}"
            )));
        }
        if body.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&body).map_err(SearchError::backend)
    }
}
