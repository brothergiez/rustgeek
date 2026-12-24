//! Session persistence.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustgeek_core::BoxFuture;
use serde::{Deserialize, Serialize};

use crate::SessionError;

/// Values kept for one session.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionRecord {
    /// Session values.
    pub data: BTreeMap<String, serde_json::Value>,
    /// Unix timestamp when the session expires.
    pub expires_at: u64,
}

impl SessionRecord {
    /// An empty record that expires after `ttl`.
    pub fn fresh(ttl: Duration) -> Self {
        Self {
            data: BTreeMap::new(),
            expires_at: now() + ttl.as_secs().max(1),
        }
    }

    /// Whether the record is still usable.
    pub fn alive(&self) -> bool {
        self.expires_at > now()
    }
}

/// Where server-side sessions are kept.
pub trait SessionStore: Send + Sync + 'static {
    /// Loads a session, or `None` when it is missing or expired.
    fn load<'a>(
        &'a self,
        id: &'a str,
    ) -> BoxFuture<'a, Result<Option<SessionRecord>, SessionError>>;

    /// Stores `record` under `id` until it expires.
    fn save<'a>(
        &'a self,
        id: &'a str,
        record: &'a SessionRecord,
    ) -> BoxFuture<'a, Result<(), SessionError>>;

    /// Removes a session.
    fn destroy<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), SessionError>>;
}

/// Keeps sessions in process memory.
#[derive(Clone, Default)]
pub struct MemorySessions {
    inner: Arc<Mutex<BTreeMap<String, SessionRecord>>>,
}

impl fmt::Debug for MemorySessions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemorySessions").finish_non_exhaustive()
    }
}

impl MemorySessions {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }
}

impl SessionStore for MemorySessions {
    fn load<'a>(
        &'a self,
        id: &'a str,
    ) -> BoxFuture<'a, Result<Option<SessionRecord>, SessionError>> {
        let record = self
            .inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(id)
            .cloned()
            .filter(SessionRecord::alive);
        Box::pin(async move { Ok(record) })
    }

    fn save<'a>(
        &'a self,
        id: &'a str,
        record: &'a SessionRecord,
    ) -> BoxFuture<'a, Result<(), SessionError>> {
        self.inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(id.to_owned(), record.clone());
        Box::pin(async { Ok(()) })
    }

    fn destroy<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), SessionError>> {
        self.inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(id);
        Box::pin(async { Ok(()) })
    }
}

/// Keeps each session in a file under one directory.
#[derive(Debug, Clone)]
pub struct FileSessions {
    dir: PathBuf,
}

impl FileSessions {
    /// Stores session files in `dir`, creating the directory when needed.
    pub fn new(dir: impl Into<PathBuf>) -> Result<Self, SessionError> {
        let dir = dir.into();
        if dir.as_os_str().is_empty() {
            return Err(SessionError::invalid("session directory must not be empty"));
        }
        std::fs::create_dir_all(&dir).map_err(SessionError::store)?;
        Ok(Self { dir })
    }

    fn path(&self, id: &str) -> Result<PathBuf, SessionError> {
        check_id(id)?;
        Ok(self.dir.join(format!("{id}.json")))
    }
}

impl SessionStore for FileSessions {
    fn load<'a>(
        &'a self,
        id: &'a str,
    ) -> BoxFuture<'a, Result<Option<SessionRecord>, SessionError>> {
        Box::pin(async move {
            let path = self.path(id)?;
            let bytes = match tokio::fs::read(&path).await {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(SessionError::store(error)),
            };
            let record: SessionRecord =
                serde_json::from_slice(&bytes).map_err(SessionError::store)?;
            if record.alive() {
                Ok(Some(record))
            } else {
                let _ = tokio::fs::remove_file(path).await;
                Ok(None)
            }
        })
    }

    fn save<'a>(
        &'a self,
        id: &'a str,
        record: &'a SessionRecord,
    ) -> BoxFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            let path = self.path(id)?;
            let bytes = serde_json::to_vec(record).map_err(SessionError::store)?;
            let tmp = path.with_extension("tmp");
            tokio::fs::write(&tmp, bytes)
                .await
                .map_err(SessionError::store)?;
            tokio::fs::rename(&tmp, &path)
                .await
                .map_err(SessionError::store)?;
            Ok(())
        })
    }

    fn destroy<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            let path = self.path(id)?;
            match tokio::fs::remove_file(path).await {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(SessionError::store(error)),
            }
        })
    }
}

pub(crate) fn check_id(id: &str) -> Result<(), SessionError> {
    let valid = !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    if valid {
        Ok(())
    } else {
        Err(SessionError::invalid("session id is not usable"))
    }
}

pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

pub(crate) fn random_id() -> Result<String, SessionError> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(SessionError::store)?;
    Ok(base64::Engine::encode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        bytes,
    ))
}

/// Rejects a path that would escape the session directory. Used by tests.
#[allow(dead_code)]
pub(crate) fn is_inside(dir: &Path, path: &Path) -> bool {
    path.starts_with(dir)
}
