use std::fmt;

use lapin::options::{BasicPublishOptions, ConfirmSelectOptions};
use lapin::{BasicProperties, Channel, Confirmation};

use crate::{Outgoing, RabbitError};

/// Publishes messages to a queue through the default exchange.
pub struct Publisher {
    channel: Channel,
}

impl Publisher {
    pub(crate) async fn open(channel: Channel) -> Result<Self, RabbitError> {
        channel
            .confirm_select(ConfirmSelectOptions::default())
            .await
            .map_err(RabbitError::broker)?;
        Ok(Self { channel })
    }

    /// Publishes `message` to `queue` and waits until the broker confirms it.
    ///
    /// The routing key is the queue name, which is how the default exchange
    /// delivers a message to that queue.
    ///
    /// # Errors
    ///
    /// Returns [`RabbitError::Invalid`] when the queue name is empty, and
    /// [`RabbitError::Broker`] when the broker rejects the publish or does
    /// not confirm it.
    pub async fn publish(&self, queue: &str, message: Outgoing) -> Result<(), RabbitError> {
        check_queue(queue)?;
        let confirm = self
            .channel
            .basic_publish(
                "".into(),
                queue.into(),
                BasicPublishOptions::default(),
                message.body(),
                BasicProperties::default(),
            )
            .await
            .map_err(RabbitError::broker)?
            .await
            .map_err(RabbitError::broker)?;
        match confirm {
            Confirmation::Ack(_) | Confirmation::NotRequested => Ok(()),
            Confirmation::Nack(_) => Err(RabbitError::invalid(
                "the broker did not accept the message",
            )),
        }
    }
}

impl fmt::Debug for Publisher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Publisher").finish_non_exhaustive()
    }
}

pub(crate) fn check_queue(queue: &str) -> Result<(), RabbitError> {
    if queue.trim().is_empty() {
        Err(RabbitError::invalid("queue must not be empty"))
    } else {
        Ok(())
    }
}
