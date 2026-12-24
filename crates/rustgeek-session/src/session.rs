//! The session of one request.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::SessionError;
use crate::store::SessionRecord;

/// The session attached to the current request.
///
/// Clones share the same data. Changes are written when the response is sent.
#[derive(Clone)]
pub struct Session {
    inner: Arc<Mutex<Inner>>,
}

pub(crate) struct Inner {
    pub id: Option<String>,
    pub record: SessionRecord,
    pub dirty: bool,
    pub destroyed: bool,
    pub regenerate: bool,
}

impl Session {
    pub(crate) fn new(id: Option<String>, record: SessionRecord) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                id,
                record,
                dirty: false,
                destroyed: false,
                regenerate: false,
            })),
        }
    }

    pub(crate) fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Session id, once the session has been stored.
    pub fn id(&self) -> Option<String> {
        self.inner().id.clone()
    }

    /// Reads a value.
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, SessionError> {
        let inner = self.inner();
        match inner.record.data.get(key) {
            Some(value) => serde_json::from_value(value.clone())
                .map(Some)
                .map_err(SessionError::store),
            None => Ok(None),
        }
    }

    /// Stores a value.
    pub fn set<T: Serialize>(&self, key: impl Into<String>, value: &T) -> Result<(), SessionError> {
        let value = serde_json::to_value(value).map_err(SessionError::store)?;
        let mut inner = self.inner();
        inner.record.data.insert(key.into(), value);
        inner.dirty = true;
        inner.destroyed = false;
        Ok(())
    }

    /// Removes a value.
    pub fn remove(&self, key: &str) {
        let mut inner = self.inner();
        if inner.record.data.remove(key).is_some() {
            inner.dirty = true;
        }
    }

    /// Issues a new id and keeps the current values.
    pub fn regenerate(&self) {
        let mut inner = self.inner();
        inner.regenerate = true;
        inner.dirty = true;
        inner.destroyed = false;
    }

    /// Deletes the session and its cookie.
    pub fn destroy(&self) {
        let mut inner = self.inner();
        inner.record.data.clear();
        inner.destroyed = true;
        inner.dirty = true;
    }
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("id", &self.id())
            .finish_non_exhaustive()
    }
}
