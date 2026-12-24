use std::fmt;
use std::sync::Arc;

use chrono::Utc;
use rskafka::client::partition::{Compression, PartitionClient};
use rskafka::record::Record;

use crate::{KafkaError, Outgoing};

/// Writes records to one topic partition.
#[derive(Clone)]
pub struct Producer {
    client: Arc<PartitionClient>,
}

impl Producer {
    pub(crate) fn new(client: Arc<PartitionClient>) -> Self {
        Self { client }
    }

    /// Topic this producer writes to.
    pub fn topic(&self) -> &str {
        self.client.topic()
    }

    /// Partition this producer writes to.
    pub fn partition(&self) -> i32 {
        self.client.partition()
    }

    /// Writes `record` and returns the offset the broker assigned.
    ///
    /// # Errors
    ///
    /// Returns [`KafkaError::Broker`] when the broker rejects the write.
    pub async fn send(&self, record: Outgoing) -> Result<i64, KafkaError> {
        let offsets = self
            .client
            .produce(
                vec![Record {
                    key: record.key,
                    value: record.value,
                    headers: record.headers,
                    timestamp: Utc::now(),
                }],
                Compression::NoCompression,
            )
            .await
            .map_err(KafkaError::broker)?;
        offsets
            .into_iter()
            .next()
            .ok_or_else(|| KafkaError::invalid("the broker returned no offset"))
    }
}

impl fmt::Debug for Producer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Producer")
            .field("topic", &self.topic())
            .field("partition", &self.partition())
            .finish_non_exhaustive()
    }
}
