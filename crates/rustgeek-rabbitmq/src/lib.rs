//! RabbitMQ for RustGeek: declare a queue, publish, and consume with ack.
//!
//! ```no_run
//! use rustgeek_rabbitmq::{Outgoing, Rabbit};
//!
//! # async fn example() -> Result<(), rustgeek_rabbitmq::RabbitError> {
//! let rabbit = Rabbit::connect("amqp://guest:guest@127.0.0.1:5672/%2f").await?;
//! rabbit.declare_queue("events").await?;
//!
//! let publisher = rabbit.publisher().await?;
//! publisher.publish("events", Outgoing::new("hello")).await?;
//!
//! let mut consumer = rabbit.consumer("events").await?;
//! if let Some(delivery) = consumer.next().await? {
//!     println!("{}", delivery.body().len());
//!     delivery.ack().await?;
//! }
//! # Ok(())
//! # }
//! ```
//!
//! Publishing uses the default exchange and the queue name as the routing key.
//! Background jobs stay on the memory, database and Redis queues.

mod consumer;
mod error;
mod message;
mod publisher;

use std::fmt;
use std::sync::Arc;

use lapin::options::QueueDeclareOptions;
use lapin::{Channel, Connection, ConnectionProperties, types::FieldTable};

pub use consumer::Consumer;
pub use error::RabbitError;
pub use message::{Incoming, Outgoing};
pub use publisher::Publisher;

/// A connection to a RabbitMQ broker.
#[derive(Clone)]
pub struct Rabbit {
    connection: Arc<Connection>,
    url: String,
}

impl Rabbit {
    /// Connects to `url`, an AMQP URI such as
    /// `amqp://guest:guest@127.0.0.1:5672/%2f`.
    ///
    /// # Errors
    ///
    /// Returns [`RabbitError::Invalid`] when the URL is empty or is not an
    /// `amqp://` or `amqps://` URI, and [`RabbitError::Broker`] when the
    /// broker cannot be reached.
    pub async fn connect(url: &str) -> Result<Self, RabbitError> {
        let url = url.trim();
        if url.is_empty() {
            return Err(RabbitError::invalid("a broker URL is required"));
        }
        if !url.starts_with("amqp://") && !url.starts_with("amqps://") {
            return Err(RabbitError::invalid(
                "RabbitMQ URLs start with amqp:// or amqps://",
            ));
        }
        let connection = Connection::connect(url, ConnectionProperties::default())
            .await
            .map_err(RabbitError::broker)?;
        Ok(Self {
            connection: Arc::new(connection),
            url: redact(url),
        })
    }

    /// Declares a durable queue named `queue`.
    ///
    /// # Errors
    ///
    /// Returns [`RabbitError::Invalid`] when the name is empty, and
    /// [`RabbitError::Broker`] when the broker rejects the declaration.
    pub async fn declare_queue(&self, queue: &str) -> Result<(), RabbitError> {
        publisher::check_queue(queue)?;
        let channel = self.channel().await?;
        channel
            .queue_declare(
                queue.into(),
                QueueDeclareOptions {
                    durable: true,
                    ..QueueDeclareOptions::default()
                },
                FieldTable::default(),
            )
            .await
            .map_err(RabbitError::broker)?;
        Ok(())
    }

    /// Opens a publisher. Publishes wait for the broker's confirmation.
    ///
    /// # Errors
    ///
    /// Returns [`RabbitError::Broker`] when a channel cannot be opened.
    pub async fn publisher(&self) -> Result<Publisher, RabbitError> {
        Publisher::open(self.channel().await?).await
    }

    /// Opens a consumer for `queue`.
    ///
    /// # Errors
    ///
    /// Returns [`RabbitError::Invalid`] when the queue name is empty, and
    /// [`RabbitError::Broker`] when the consumer cannot be started.
    pub async fn consumer(&self, queue: &str) -> Result<Consumer, RabbitError> {
        Consumer::open(self.channel().await?, queue).await
    }

    async fn channel(&self) -> Result<Channel, RabbitError> {
        self.connection
            .create_channel()
            .await
            .map_err(RabbitError::broker)
    }
}

impl fmt::Debug for Rabbit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rabbit")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

/// Hides the password in an AMQP URI before it is stored for `Debug`.
fn redact(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    let Some((userinfo, host)) = rest.split_once('@') else {
        return url.to_owned();
    };
    let user = userinfo.split_once(':').map_or(userinfo, |(user, _)| user);
    format!("{scheme}://{user}:***@{host}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_a_bad_url() {
        let error = Rabbit::connect("").await.unwrap_err();
        assert!(matches!(error, RabbitError::Invalid(_)));
        let error = Rabbit::connect("http://localhost").await.unwrap_err();
        assert!(matches!(error, RabbitError::Invalid(_)));
    }

    #[test]
    fn hides_the_password() {
        assert_eq!(
            redact("amqp://guest:secret@127.0.0.1:5672/%2f"),
            "amqp://guest:***@127.0.0.1:5672/%2f"
        );
        assert_eq!(
            redact("amqp://127.0.0.1:5672/%2f"),
            "amqp://127.0.0.1:5672/%2f"
        );
    }

    #[test]
    fn json_messages_round_trip() {
        #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
        struct Event {
            id: u64,
        }

        let outgoing = Outgoing::json(&Event { id: 7 }).unwrap();
        let body: Event = serde_json::from_slice(outgoing.body()).unwrap();
        assert_eq!(body, Event { id: 7 });
    }
}
