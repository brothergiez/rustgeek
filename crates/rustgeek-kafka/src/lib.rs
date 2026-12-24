//! Kafka for RustGeek: produce and consume records on one topic partition.
//!
//! ```no_run
//! use rustgeek_kafka::{Kafka, Outgoing, Start};
//!
//! # async fn example() -> Result<(), rustgeek_kafka::KafkaError> {
//! let kafka = Kafka::connect(["127.0.0.1:9092"]).await?;
//! let producer = kafka.producer("events", 0).await?;
//! producer.send(Outgoing::new("hello")).await?;
//!
//! let mut consumer = kafka.consumer("events", 0, Start::Earliest).await?;
//! if let Some(record) = consumer.next().await? {
//!     println!("{} {}", record.offset(), record.value().unwrap_or_default().len());
//! }
//! # Ok(())
//! # }
//! ```
//!
//! The client does not join consumer groups and does not commit offsets to
//! Kafka. See [`Consumer`] and [`Start`].

mod consumer;
mod error;
mod message;
mod producer;

use std::fmt;
use std::sync::Arc;

use rskafka::client::partition::UnknownTopicHandling;
use rskafka::client::{Client, ClientBuilder};

pub use consumer::Consumer;
pub use error::KafkaError;
pub use message::{Incoming, Outgoing, Start};
pub use producer::Producer;

/// A connection to a Kafka cluster.
#[derive(Clone)]
pub struct Kafka {
    client: Arc<Client>,
    brokers: Vec<String>,
}

impl Kafka {
    /// Connects to `brokers`, each written as `host:port`.
    ///
    /// # Errors
    ///
    /// Returns [`KafkaError::Invalid`] when `brokers` is empty or contains an
    /// empty address, and [`KafkaError::Broker`] when the cluster cannot be
    /// reached.
    pub async fn connect<I, S>(brokers: I) -> Result<Self, KafkaError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let brokers: Vec<String> = brokers.into_iter().map(Into::into).collect();
        if brokers.is_empty() || brokers.iter().any(|broker| broker.trim().is_empty()) {
            return Err(KafkaError::invalid(
                "at least one broker address is required",
            ));
        }
        let client = ClientBuilder::new(brokers.clone())
            .build()
            .await
            .map_err(KafkaError::broker)?;
        Ok(Self {
            client: Arc::new(client),
            brokers,
        })
    }

    /// Connects to brokers listed in one string, separated by commas.
    ///
    /// # Errors
    ///
    /// Same as [`connect`](Self::connect).
    pub async fn connect_csv(brokers: &str) -> Result<Self, KafkaError> {
        Self::connect(brokers.split(',').map(str::trim)).await
    }

    /// Creates `topic` with `partitions` partitions and replication factor 1.
    ///
    /// Replication factor 1 is for a single-broker cluster. A production
    /// cluster usually requires a higher factor; create those topics with the
    /// broker's own tools.
    ///
    /// # Errors
    ///
    /// Returns [`KafkaError::Invalid`] when the name is empty or `partitions`
    /// is not positive, and [`KafkaError::Broker`] when the cluster rejects the
    /// request.
    pub async fn create_topic(&self, topic: &str, partitions: i32) -> Result<(), KafkaError> {
        check_topic(topic)?;
        if partitions < 1 {
            return Err(KafkaError::invalid("a topic needs at least one partition"));
        }
        self.client
            .controller_client()
            .map_err(KafkaError::broker)?
            .create_topic(topic, partitions, 1, 5_000)
            .await
            .map_err(KafkaError::broker)
    }

    /// Opens a producer for `partition` of `topic`.
    ///
    /// # Errors
    ///
    /// Returns [`KafkaError::Invalid`] when the topic or partition is not
    /// usable, and [`KafkaError::Broker`] when the partition cannot be opened.
    pub async fn producer(&self, topic: &str, partition: i32) -> Result<Producer, KafkaError> {
        let client = self.partition(topic, partition).await?;
        Ok(Producer::new(client))
    }

    /// Opens a consumer for `partition` of `topic`, starting at `start`.
    ///
    /// # Errors
    ///
    /// Returns [`KafkaError::Invalid`] when the topic, partition or offset is
    /// not usable, and [`KafkaError::Broker`] when the partition cannot be
    /// opened or its offsets cannot be read.
    pub async fn consumer(
        &self,
        topic: &str,
        partition: i32,
        start: Start,
    ) -> Result<Consumer, KafkaError> {
        let client = self.partition(topic, partition).await?;
        Consumer::open(client, start).await
    }

    async fn partition(
        &self,
        topic: &str,
        partition: i32,
    ) -> Result<Arc<rskafka::client::partition::PartitionClient>, KafkaError> {
        check_topic(topic)?;
        if partition < 0 {
            return Err(KafkaError::invalid("partition must not be negative"));
        }
        let client = self
            .client
            .partition_client(topic, partition, UnknownTopicHandling::Retry)
            .await
            .map_err(KafkaError::broker)?;
        Ok(Arc::new(client))
    }
}

impl fmt::Debug for Kafka {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Kafka")
            .field("brokers", &self.brokers)
            .finish_non_exhaustive()
    }
}

fn check_topic(topic: &str) -> Result<(), KafkaError> {
    if topic.trim().is_empty() {
        Err(KafkaError::invalid("topic must not be empty"))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_an_empty_broker_list() {
        let error = Kafka::connect(Vec::<String>::new()).await.unwrap_err();
        assert!(matches!(error, KafkaError::Invalid(_)));
        let error = Kafka::connect_csv(" , ").await.unwrap_err();
        assert!(matches!(error, KafkaError::Invalid(_)));
    }

    #[test]
    fn rejects_an_empty_topic() {
        assert!(check_topic("").is_err());
        assert!(check_topic("events").is_ok());
    }

    #[test]
    fn json_records_round_trip() {
        #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
        struct Event {
            id: u64,
        }

        let outgoing = Outgoing::json(&Event { id: 7 }).unwrap().key("user-7");
        let incoming = Incoming::new(3, outgoing.key, outgoing.value, Default::default(), 0);
        assert_eq!(incoming.offset(), 3);
        assert_eq!(incoming.key(), Some(b"user-7".as_slice()));
        assert_eq!(incoming.json::<Event>().unwrap(), Event { id: 7 });
    }
}
