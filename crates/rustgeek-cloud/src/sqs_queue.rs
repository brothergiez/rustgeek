//! SQS as a background job queue.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustgeek_jobs::{
    BoxFuture, FailedJob, NewJob, QueueError, QueueSize, QueueStore, ReservedJob, lease_deadline,
};
use serde::{Deserialize, Serialize};

use crate::CloudError;
use crate::sqs::Sqs;

/// Longest SQS delay, in seconds.
const MAX_DELAY: u64 = 900;

/// A job queue on one SQS queue.
///
/// Failed jobs are kept in this process. Use [`Queue`](rustgeek_jobs::Queue)
/// from the facade when they must survive a restart.
pub struct SqsQueue {
    sqs: Sqs,
    held: Mutex<HashMap<String, Held>>,
    failed: Mutex<Vec<(String, FailedJob)>>,
    limits: Mutex<HashMap<String, (u32, u64)>>,
}

#[derive(Clone)]
struct Held {
    queue: String,
    envelope: Envelope,
    attempts: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Envelope {
    id: String,
    queue: String,
    name: String,
    payload: String,
    attempts: u32,
    max_attempts: u32,
    timeout_ms: u64,
    available_at: u64,
}

impl SqsQueue {
    /// Jobs on `sqs`.
    pub fn new(sqs: Sqs) -> Self {
        Self {
            sqs,
            held: Mutex::new(HashMap::new()),
            failed: Mutex::new(Vec::new()),
            limits: Mutex::new(HashMap::new()),
        }
    }

    fn held(&self) -> MutexGuard<'_, HashMap<String, Held>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn failed(&self) -> MutexGuard<'_, Vec<(String, FailedJob)>> {
        self.failed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn send(&self, envelope: &Envelope, now: u64) -> Result<(), QueueError> {
        let delay = envelope.available_at.saturating_sub(now) / 1_000;
        let body = serde_json::to_string(envelope).map_err(QueueError::store)?;
        self.sqs
            .send_later(&body, delay.min(MAX_DELAY) as u32)
            .await
            .map_err(store)
    }

    async fn finish(&self, queue: &str, id: &str, token: &str) -> Result<Option<Held>, QueueError> {
        let Some(held) = self.held().get(token).cloned() else {
            return Ok(None);
        };
        if held.queue != queue || held.envelope.id != id {
            return Ok(None);
        }
        self.sqs.delete(token).await.map_err(store)?;
        self.held().remove(token);
        Ok(Some(held))
    }
}

impl QueueStore for SqsQueue {
    fn push<'a>(&'a self, queue: &'a str, job: NewJob) -> BoxFuture<'a, Result<(), QueueError>> {
        Box::pin(async move {
            let envelope = Envelope {
                id: job.id,
                queue: queue.to_owned(),
                name: job.name,
                payload: job.payload,
                attempts: 0,
                max_attempts: job.max_attempts,
                timeout_ms: u64::try_from(job.timeout.as_millis()).unwrap_or(u64::MAX),
                available_at: job.available_at,
            };
            self.send(&envelope, now()).await
        })
    }

    fn reserve<'a>(
        &'a self,
        queue: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<Option<ReservedJob>, QueueError>> {
        Box::pin(async move {
            let Some(message) = self.sqs.receive_job(60).await.map_err(store)? else {
                return Ok(None);
            };
            let envelope: Envelope = match serde_json::from_str(&message.body) {
                Ok(envelope) => envelope,
                Err(error) => {
                    self.sqs.delete(&message.receipt).await.map_err(store)?;
                    return Err(QueueError::store(error));
                }
            };
            if envelope.queue != queue || envelope.available_at > now {
                let wait = envelope.available_at.saturating_sub(now) / 1_000;
                let seconds = if envelope.queue != queue {
                    0
                } else {
                    wait.clamp(1, MAX_DELAY) as u32
                };
                self.sqs
                    .change_visibility(&message.receipt, seconds)
                    .await
                    .map_err(store)?;
                return Ok(None);
            }
            let timeout = Duration::from_millis(envelope.timeout_ms);
            let visible = lease_deadline(now, timeout).saturating_sub(now) / 1_000;
            self.sqs
                .change_visibility(&message.receipt, visible.max(1) as u32)
                .await
                .map_err(store)?;
            let attempts = envelope.attempts.saturating_add(message.receives.max(1));
            let reserved = ReservedJob::new(
                envelope.id.clone(),
                envelope.name.clone(),
                envelope.payload.clone(),
                attempts,
                envelope.max_attempts,
                timeout,
                message.receipt.clone(),
            );
            self.held().insert(
                message.receipt,
                Held {
                    queue: queue.to_owned(),
                    envelope,
                    attempts,
                },
            );
            Ok(Some(reserved))
        })
    }

    fn complete<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move { Ok(self.finish(queue, id, token).await?.is_some()) })
    }

    fn release<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
        available_at: u64,
        _error: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let Some(mut held) = self.finish(queue, id, token).await? else {
                return Ok(false);
            };
            held.envelope.attempts = held.attempts;
            held.envelope.available_at = available_at;
            self.send(&held.envelope, now()).await?;
            Ok(true)
        })
    }

    fn postpone<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
        available_at: u64,
        _error: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let Some(mut held) = self.finish(queue, id, token).await? else {
                return Ok(false);
            };
            held.envelope.available_at = available_at;
            self.send(&held.envelope, now()).await?;
            Ok(true)
        })
    }

    fn fail<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
        error: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let Some(held) = self.finish(queue, id, token).await? else {
                return Ok(false);
            };
            self.limits
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(
                    held.envelope.id.clone(),
                    (held.envelope.max_attempts, held.envelope.timeout_ms),
                );
            self.failed().push((
                queue.to_owned(),
                FailedJob::new(
                    held.envelope.id,
                    held.envelope.name,
                    held.envelope.payload,
                    held.attempts,
                    error,
                    now,
                ),
            ));
            Ok(true)
        })
    }

    fn failed<'a>(
        &'a self,
        queue: &'a str,
        limit: usize,
    ) -> BoxFuture<'a, Result<Vec<FailedJob>, QueueError>> {
        Box::pin(async move {
            let mut jobs: Vec<FailedJob> = self
                .failed()
                .iter()
                .filter(|(name, _)| name == queue)
                .map(|(_, job)| job.clone())
                .collect();
            jobs.reverse();
            jobs.truncate(limit);
            Ok(jobs)
        })
    }

    fn retry<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let job = {
                let mut failed = self.failed();
                let Some(index) = failed
                    .iter()
                    .position(|(name, job)| name == queue && job.id == id)
                else {
                    return Ok(false);
                };
                failed.remove(index).1
            };
            let (max_attempts, timeout_ms) = self
                .limits
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&job.id)
                .unwrap_or((3, 60_000));
            let envelope = Envelope {
                id: job.id,
                queue: queue.to_owned(),
                name: job.name,
                payload: job.payload,
                attempts: 0,
                max_attempts,
                timeout_ms,
                available_at: now,
            };
            self.send(&envelope, now).await?;
            Ok(true)
        })
    }

    fn forget<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let mut failed = self.failed();
            let before = failed.len();
            failed.retain(|(name, job)| !(name == queue && job.id == id));
            Ok(failed.len() != before)
        })
    }

    fn size<'a>(
        &'a self,
        queue: &'a str,
        _now: u64,
    ) -> BoxFuture<'a, Result<QueueSize, QueueError>> {
        Box::pin(async move {
            let (pending, reserved) = self.sqs.approximate_counts().await.map_err(store)?;
            let failed = self
                .failed()
                .iter()
                .filter(|(name, _)| name == queue)
                .count() as u64;
            Ok(QueueSize::new(pending, reserved, failed))
        })
    }
}

fn store(error: CloudError) -> QueueError {
    QueueError::store(error)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}
