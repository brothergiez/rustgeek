//! Typed configuration sections, registered as injectable singletons.

use std::sync::Arc;

use rustgeek::config::ConfigError;
use rustgeek::prelude::*;
use rustgeek::serde::de::DeserializeOwned;

/// The `[catalog]` section.
#[derive(Debug, Deserialize)]
pub struct CatalogSettings {
    pub default_page_size: usize,
    pub max_page_size: usize,
}

/// The `[api]` section.
#[derive(Debug, Deserialize)]
pub struct ApiSettings {
    pub key: Secret<String>,
}

/// A service factory that reads the configuration section `key` as `T`.
pub fn section<T>(key: &'static str) -> impl Fn(Arc<Config>) -> Result<Arc<T>, ConfigError>
where
    T: DeserializeOwned + Send + Sync + 'static,
{
    move |config| config.get(key).map(Arc::new)
}
