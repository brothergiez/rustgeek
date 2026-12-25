//! Search clients for RustGeek.
//!
//! Enable `meilisearch` or `elasticsearch`. Both index JSON documents and
//! return the hits of a query.

use std::fmt;

use rustgeek_core::BoxError;
use rustgeek_error::GeekError;

#[cfg(feature = "elasticsearch")]
mod elastic;
#[cfg(feature = "meilisearch")]
mod meili;

#[cfg(feature = "elasticsearch")]
pub use elastic::Elasticsearch;
#[cfg(feature = "meilisearch")]
pub use meili::Meilisearch;

/// A search request failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum SearchError {
    /// The server could not be reached or rejected the request.
    Backend(BoxError),
    /// The URL, index or query is not usable.
    Invalid(String),
}

#[cfg(any(feature = "meilisearch", feature = "elasticsearch"))]
impl SearchError {
    pub(crate) fn backend(error: impl Into<BoxError>) -> Self {
        Self::Backend(error.into())
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }
}

impl fmt::Display for SearchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Backend(error) => write!(f, "search request failed: {error}"),
            Self::Invalid(message) => write!(f, "invalid search request: {message}"),
        }
    }
}

impl std::error::Error for SearchError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Backend(error) => Some(&**error),
            Self::Invalid(_) => None,
        }
    }
}

impl From<SearchError> for GeekError {
    fn from(error: SearchError) -> Self {
        match error {
            SearchError::Invalid(_) => GeekError::bad_request("Invalid search"),
            SearchError::Backend(error) => {
                GeekError::internal("search request failed").with_source(error)
            }
        }
    }
}

#[cfg(any(feature = "meilisearch", feature = "elasticsearch"))]
pub(crate) fn required(name: &str, value: &str) -> Result<(), SearchError> {
    if value.trim().is_empty() {
        Err(SearchError::invalid(format!("{name} must not be empty")))
    } else {
        Ok(())
    }
}

#[cfg(any(feature = "meilisearch", feature = "elasticsearch"))]
pub(crate) fn client() -> Result<reqwest::Client, SearchError> {
    reqwest::Client::builder()
        .build()
        .map_err(SearchError::backend)
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_an_empty_url() {
        #[cfg(feature = "meilisearch")]
        assert!(super::Meilisearch::new("", "key").is_err());
        #[cfg(feature = "elasticsearch")]
        assert!(super::Elasticsearch::new("", None).is_err());
    }
}
