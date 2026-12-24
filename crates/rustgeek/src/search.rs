//! Search.
//!
//! Enable `meilisearch` or `elasticsearch`. Both clients index JSON documents
//! and return the hits of a query. OpenSearch uses the Elasticsearch client.

#[cfg(feature = "elasticsearch")]
pub use rustgeek_search::Elasticsearch;
#[cfg(feature = "meilisearch")]
pub use rustgeek_search::Meilisearch;
pub use rustgeek_search::SearchError;
