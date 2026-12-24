use std::collections::BTreeMap;

use rustgeek_core::Bytes;
use serde::Serialize;

use crate::KafkaError;

/// A record to write to Kafka.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
    pub(crate) key: Option<Vec<u8>>,
    pub(crate) value: Option<Vec<u8>>,
    pub(crate) headers: BTreeMap<String, Vec<u8>>,
}

impl Outgoing {
    /// A record whose value is `value`.
    pub fn new(value: impl Into<Vec<u8>>) -> Self {
        Self {
            key: None,
            value: Some(value.into()),
            headers: BTreeMap::new(),
        }
    }

    /// A record with no value.
    pub fn empty() -> Self {
        Self {
            key: None,
            value: None,
            headers: BTreeMap::new(),
        }
    }

    /// A record whose value is `value` serialized as JSON.
    ///
    /// # Errors
    ///
    /// Returns [`KafkaError::Serialization`] when `value` cannot be serialized.
    pub fn json(value: &impl Serialize) -> Result<Self, KafkaError> {
        Ok(Self::new(serde_json::to_vec(value)?))
    }

    /// Sets the record key. Records with the same key are not moved between
    /// partitions by this client: the partition is chosen when the producer is
    /// opened.
    #[must_use]
    pub fn key(mut self, key: impl Into<Vec<u8>>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Adds a header, replacing one with the same name.
    #[must_use]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<Vec<u8>>) -> Self {
        self.headers.insert(name.into(), value.into());
        self
    }
}

/// A record read from Kafka.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incoming {
    offset: i64,
    key: Option<Bytes>,
    value: Option<Bytes>,
    headers: BTreeMap<String, Bytes>,
    timestamp_ms: i64,
}

impl Incoming {
    pub(crate) fn new(
        offset: i64,
        key: Option<Vec<u8>>,
        value: Option<Vec<u8>>,
        headers: BTreeMap<String, Vec<u8>>,
        timestamp_ms: i64,
    ) -> Self {
        Self {
            offset,
            key: key.map(Bytes::from),
            value: value.map(Bytes::from),
            headers: headers
                .into_iter()
                .map(|(name, value)| (name, Bytes::from(value)))
                .collect(),
            timestamp_ms,
        }
    }

    /// Offset of this record in its partition.
    pub fn offset(&self) -> i64 {
        self.offset
    }

    /// Record key, if the producer set one.
    pub fn key(&self) -> Option<&[u8]> {
        self.key.as_deref()
    }

    /// Record value, if the producer set one.
    pub fn value(&self) -> Option<&[u8]> {
        self.value.as_deref()
    }

    /// Header value, if present. When a record repeats a header name, the last
    /// value is kept.
    pub fn header(&self, name: &str) -> Option<&[u8]> {
        self.headers.get(name).map(Bytes::as_ref)
    }

    /// Record timestamp, in milliseconds since the Unix epoch.
    pub fn timestamp_ms(&self) -> i64 {
        self.timestamp_ms
    }

    /// Deserializes the value as JSON.
    ///
    /// # Errors
    ///
    /// Returns [`KafkaError::Invalid`] when the record has no value, and
    /// [`KafkaError::Serialization`] when the value is not the expected JSON.
    pub fn json<T: serde::de::DeserializeOwned>(&self) -> Result<T, KafkaError> {
        let value = self
            .value
            .as_deref()
            .ok_or_else(|| KafkaError::invalid("record has no value"))?;
        Ok(serde_json::from_slice(value)?)
    }
}

/// Where a consumer starts reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// The oldest record the broker still has.
    Earliest,
    /// The next record written after the consumer starts.
    Latest,
    /// A specific offset, for example one saved by the application.
    Offset(i64),
}
