use serde::Serialize;

use crate::RabbitError;

/// A message to publish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
    body: Vec<u8>,
}

impl Outgoing {
    /// A message whose body is `body`.
    pub fn new(body: impl Into<Vec<u8>>) -> Self {
        Self { body: body.into() }
    }

    /// A message whose body is `value` serialized as JSON.
    ///
    /// # Errors
    ///
    /// Returns [`RabbitError::Serialization`] when `value` cannot be serialized.
    pub fn json(value: &impl Serialize) -> Result<Self, RabbitError> {
        Ok(Self::new(serde_json::to_vec(value)?))
    }

    /// The bytes that will be published.
    pub fn body(&self) -> &[u8] {
        &self.body
    }
}

/// A message read from a queue.
///
/// The delivery stays unacknowledged until [`ack`](Self::ack) or
/// [`nack`](Self::nack). Dropping it without either leaves the message
/// unacked, and the broker redelivers it when the channel closes.
pub struct Incoming {
    delivery: lapin::message::Delivery,
}

impl Incoming {
    pub(crate) fn new(delivery: lapin::message::Delivery) -> Self {
        Self { delivery }
    }

    /// The message body.
    pub fn body(&self) -> &[u8] {
        &self.delivery.data
    }

    /// Whether the broker marked this delivery as a redelivery.
    pub fn redelivered(&self) -> bool {
        self.delivery.redelivered
    }

    /// Reads the body as JSON.
    ///
    /// # Errors
    ///
    /// Returns [`RabbitError::Serialization`] when the body is not the
    /// requested type.
    pub fn json<T: serde::de::DeserializeOwned>(&self) -> Result<T, RabbitError> {
        Ok(serde_json::from_slice(self.body())?)
    }

    /// Acknowledges the message. The broker removes it from the queue.
    ///
    /// # Errors
    ///
    /// Returns [`RabbitError::Broker`] when the acknowledgement cannot be sent.
    pub async fn ack(&self) -> Result<(), RabbitError> {
        self.delivery
            .ack(lapin::options::BasicAckOptions::default())
            .await
            .map_err(RabbitError::broker)?;
        Ok(())
    }

    /// Rejects the message. `requeue` puts it back on the queue.
    ///
    /// # Errors
    ///
    /// Returns [`RabbitError::Broker`] when the rejection cannot be sent.
    pub async fn nack(&self, requeue: bool) -> Result<(), RabbitError> {
        self.delivery
            .nack(lapin::options::BasicNackOptions {
                requeue,
                ..lapin::options::BasicNackOptions::default()
            })
            .await
            .map_err(RabbitError::broker)?;
        Ok(())
    }
}

impl std::fmt::Debug for Incoming {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Incoming")
            .field("body", &self.delivery.data)
            .field("redelivered", &self.delivery.redelivered)
            .finish()
    }
}
