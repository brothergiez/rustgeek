use std::fmt;

use futures_util::StreamExt;
use lapin::options::BasicConsumeOptions;
use lapin::{Channel, types::FieldTable};

use crate::RabbitError;
use crate::message::Incoming;
use crate::publisher::check_queue;

/// Reads messages from one queue.
///
/// Each delivery must be acknowledged with [`Incoming::ack`] after it is
/// handled. An unacked message is redelivered when the consumer's channel
/// closes.
pub struct Consumer {
    inner: lapin::Consumer,
    _channel: Channel,
    queue: String,
}

impl Consumer {
    pub(crate) async fn open(channel: Channel, queue: &str) -> Result<Self, RabbitError> {
        check_queue(queue)?;
        let inner = channel
            .basic_consume(
                queue.into(),
                "".into(),
                BasicConsumeOptions::default(),
                FieldTable::default(),
            )
            .await
            .map_err(RabbitError::broker)?;
        Ok(Self {
            inner,
            _channel: channel,
            queue: queue.to_owned(),
        })
    }

    /// The queue this consumer reads.
    pub fn queue(&self) -> &str {
        &self.queue
    }

    /// Waits for the next message.
    ///
    /// Returns `Ok(None)` when the consumer is cancelled.
    ///
    /// # Errors
    ///
    /// Returns [`RabbitError::Broker`] when the broker reports an error.
    pub async fn next(&mut self) -> Result<Option<Incoming>, RabbitError> {
        match self.inner.next().await {
            Some(Ok(delivery)) => Ok(Some(Incoming::new(delivery))),
            Some(Err(error)) => Err(RabbitError::broker(error)),
            None => Ok(None),
        }
    }
}

impl fmt::Debug for Consumer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Consumer")
            .field("queue", &self.queue)
            .finish_non_exhaustive()
    }
}
