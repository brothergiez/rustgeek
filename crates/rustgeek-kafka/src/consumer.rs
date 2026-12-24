use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;

use rskafka::client::partition::{OffsetAt, PartitionClient};

use crate::{Incoming, KafkaError, Start};

/// Reads records from one topic partition.
///
/// The consumer remembers the next offset in memory. It does not join a
/// consumer group and does not write that offset back to Kafka. Call
/// [`offset`](Self::offset) to save it, and open a new consumer at
/// [`Start::Offset`] after a restart.
pub struct Consumer {
    client: Arc<PartitionClient>,
    next_offset: i64,
    buffered: VecDeque<Incoming>,
}

impl Consumer {
    pub(crate) async fn open(
        client: Arc<PartitionClient>,
        start: Start,
    ) -> Result<Self, KafkaError> {
        let next_offset = match start {
            Start::Earliest => client
                .get_offset(OffsetAt::Earliest)
                .await
                .map_err(KafkaError::broker)?,
            Start::Latest => client
                .get_offset(OffsetAt::Latest)
                .await
                .map_err(KafkaError::broker)?,
            Start::Offset(offset) if offset < 0 => {
                return Err(KafkaError::invalid("offset must not be negative"));
            }
            Start::Offset(offset) => offset,
        };
        Ok(Self {
            client,
            next_offset,
            buffered: VecDeque::new(),
        })
    }

    /// Topic this consumer reads.
    pub fn topic(&self) -> &str {
        self.client.topic()
    }

    /// Partition this consumer reads.
    pub fn partition(&self) -> i32 {
        self.client.partition()
    }

    /// Offset of the next record [`next`](Self::next) will return.
    ///
    /// Save this value after you have handled a record, and pass it to
    /// [`Start::Offset`] to continue after a restart.
    pub fn offset(&self) -> i64 {
        self.buffered
            .front()
            .map(Incoming::offset)
            .unwrap_or(self.next_offset)
    }

    /// Returns the next record, waiting up to one second for the broker.
    ///
    /// Returns `Ok(None)` when no record arrived in that time.
    ///
    /// # Errors
    ///
    /// Returns [`KafkaError::Broker`] when the fetch fails.
    pub async fn next(&mut self) -> Result<Option<Incoming>, KafkaError> {
        if let Some(record) = self.buffered.pop_front() {
            return Ok(Some(record));
        }
        self.fill().await?;
        Ok(self.buffered.pop_front())
    }

    async fn fill(&mut self) -> Result<(), KafkaError> {
        let (records, _) = self
            .client
            .fetch_records(self.next_offset, 1..1_000_000, 1_000)
            .await
            .map_err(KafkaError::broker)?;
        for record in records {
            self.next_offset = record.offset + 1;
            self.buffered.push_back(Incoming::new(
                record.offset,
                record.record.key,
                record.record.value,
                record.record.headers,
                record.record.timestamp.timestamp_millis(),
            ));
        }
        Ok(())
    }
}

impl fmt::Debug for Consumer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Consumer")
            .field("topic", &self.topic())
            .field("partition", &self.partition())
            .field("offset", &self.next_offset)
            .finish_non_exhaustive()
    }
}
