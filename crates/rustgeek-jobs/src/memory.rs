use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use rustgeek_core::BoxFuture;

use crate::queue::QueueError;
use crate::store::{FailedJob, NewJob, QueueSize, QueueStore, ReservedJob, lease_deadline};

/// A queue inside the process. Jobs are lost when it stops.
#[derive(Debug, Default)]
pub struct MemoryQueue {
    queues: Mutex<HashMap<String, Vec<Record>>>,
}

#[derive(Debug)]
struct Record {
    job: NewJob,
    attempts: u32,
    reserved_until: u64,
    token: Option<String>,
    failed_at: Option<u64>,
    error: String,
    tokens_issued: u64,
}

impl Record {
    fn is_held_by(&self, id: &str, token: &str) -> bool {
        self.job.id == id && self.token.as_deref() == Some(token)
    }
}

impl MemoryQueue {
    /// An empty queue.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Vec<Record>>> {
        self.queues.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with<T>(&self, queue: &str, work: impl FnOnce(&mut Vec<Record>) -> T) -> T {
        work(self.lock().entry(queue.to_owned()).or_default())
    }
}

fn ready<'a, T: Send + 'a>(value: T) -> BoxFuture<'a, Result<T, QueueError>> {
    Box::pin(std::future::ready(Ok(value)))
}

impl QueueStore for MemoryQueue {
    fn push<'a>(&'a self, queue: &'a str, job: NewJob) -> BoxFuture<'a, Result<(), QueueError>> {
        self.with(queue, |records| {
            records.push(Record {
                job,
                attempts: 0,
                reserved_until: 0,
                token: None,
                failed_at: None,
                error: String::new(),
                tokens_issued: 0,
            });
        });
        ready(())
    }

    fn reserve<'a>(
        &'a self,
        queue: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<Option<ReservedJob>, QueueError>> {
        ready(self.with(queue, |records| {
            let record = records
                .iter_mut()
                .filter(|record| {
                    record.failed_at.is_none()
                        && record.job.available_at <= now
                        && record.reserved_until <= now
                })
                // Equal times keep the order of insertion.
                .min_by_key(|record| record.job.available_at)?;
            record.attempts += 1;
            record.tokens_issued += 1;
            record.reserved_until = lease_deadline(now, record.job.timeout);
            let token = format!("{}-{}", record.job.id, record.tokens_issued);
            record.token = Some(token.clone());
            Some(ReservedJob {
                id: record.job.id.clone(),
                name: record.job.name.clone(),
                payload: record.job.payload.clone(),
                attempts: record.attempts,
                max_attempts: record.job.max_attempts,
                timeout: record.job.timeout,
                token,
            })
        }))
    }

    fn complete<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        ready(self.with(queue, |records| {
            let before = records.len();
            records.retain(|record| !record.is_held_by(id, token));
            records.len() < before
        }))
    }

    fn release<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
        available_at: u64,
        error: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        ready(self.with(queue, |records| {
            let record = records
                .iter_mut()
                .find(|record| record.is_held_by(id, token));
            record.is_some_and(|record| {
                record.job.available_at = available_at;
                record.reserved_until = 0;
                record.token = None;
                record.error = error.to_owned();
                true
            })
        }))
    }

    fn postpone<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
        available_at: u64,
        error: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        ready(self.with(queue, |records| {
            let record = records
                .iter_mut()
                .find(|record| record.is_held_by(id, token));
            record.is_some_and(|record| {
                record.attempts = record.attempts.saturating_sub(1);
                record.job.available_at = available_at;
                record.reserved_until = 0;
                record.token = None;
                record.error = error.to_owned();
                true
            })
        }))
    }

    fn fail<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
        error: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        ready(self.with(queue, |records| {
            let record = records
                .iter_mut()
                .find(|record| record.is_held_by(id, token));
            record.is_some_and(|record| {
                record.failed_at = Some(now);
                record.reserved_until = 0;
                record.token = None;
                record.error = error.to_owned();
                true
            })
        }))
    }

    fn failed<'a>(
        &'a self,
        queue: &'a str,
        limit: usize,
    ) -> BoxFuture<'a, Result<Vec<FailedJob>, QueueError>> {
        ready(self.with(queue, |records| {
            let mut failed: Vec<FailedJob> = records
                .iter()
                .filter_map(|record| {
                    Some(FailedJob {
                        id: record.job.id.clone(),
                        name: record.job.name.clone(),
                        payload: record.job.payload.clone(),
                        attempts: record.attempts,
                        error: record.error.clone(),
                        failed_at: record.failed_at?,
                    })
                })
                .collect();
            failed.sort_by_key(|job| std::cmp::Reverse(job.failed_at));
            failed.truncate(limit);
            failed
        }))
    }

    fn retry<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        ready(self.with(queue, |records| {
            let record = records
                .iter_mut()
                .find(|record| record.job.id == id && record.failed_at.is_some());
            record.is_some_and(|record| {
                record.failed_at = None;
                record.attempts = 0;
                record.job.available_at = now;
                record.error.clear();
                true
            })
        }))
    }

    fn forget<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        ready(self.with(queue, |records| {
            let before = records.len();
            records.retain(|record| record.job.id != id || record.failed_at.is_none());
            records.len() < before
        }))
    }

    fn size<'a>(
        &'a self,
        queue: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<QueueSize, QueueError>> {
        ready(self.with(queue, |records| {
            let mut size = QueueSize::default();
            for record in records.iter() {
                if record.failed_at.is_some() {
                    size.failed += 1;
                } else if record.reserved_until > now {
                    size.reserved += 1;
                } else {
                    size.pending += 1;
                }
            }
            size
        }))
    }
}
