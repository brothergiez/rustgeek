use std::time::Duration;

use forgeapi_core::BoxFuture;

use crate::queue::QueueError;

/// Extra time a worker holds a job beyond its timeout, to report the result.
const LEASE_MARGIN: Duration = Duration::from_secs(30);

/// When a job reserved at `now` with this timeout becomes available again if the
/// worker does not report, in milliseconds since the Unix epoch.
pub fn lease_deadline(now: u64, timeout: Duration) -> u64 {
    let lease = timeout.saturating_add(LEASE_MARGIN).as_millis();
    now.saturating_add(u64::try_from(lease).unwrap_or(u64::MAX))
}

/// A job to be added to a queue. Times are milliseconds since the Unix epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct NewJob {
    /// A unique identifier.
    pub id: String,
    /// The [`Job::NAME`](crate::Job::NAME).
    pub name: String,
    /// The job as JSON.
    pub payload: String,
    /// How often it may be tried.
    pub max_attempts: u32,
    /// How long one attempt may take.
    pub timeout: Duration,
    /// When it may first run.
    pub available_at: u64,
}

impl NewJob {
    /// Describes a job to add.
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        payload: impl Into<String>,
        max_attempts: u32,
        timeout: Duration,
        available_at: u64,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            payload: payload.into(),
            max_attempts,
            timeout,
            available_at,
        }
    }
}

/// A job held by one worker until its lease ends.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReservedJob {
    /// The identifier.
    pub id: String,
    /// The job name.
    pub name: String,
    /// The job as JSON.
    pub payload: String,
    /// The number of this attempt, starting at 1.
    pub attempts: u32,
    /// How often it may be tried.
    pub max_attempts: u32,
    /// How long this attempt may take.
    pub timeout: Duration,
    /// Proves that the caller holds this reservation.
    pub token: String,
}

impl ReservedJob {
    /// Describes a job a [`QueueStore`] handed to a worker.
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        payload: impl Into<String>,
        attempts: u32,
        max_attempts: u32,
        timeout: Duration,
        token: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            payload: payload.into(),
            attempts,
            max_attempts,
            timeout,
            token: token.into(),
        }
    }
}

/// A job that will not be tried again unless asked to.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FailedJob {
    /// The identifier.
    pub id: String,
    /// The job name.
    pub name: String,
    /// The job as JSON.
    pub payload: String,
    /// How often it was tried.
    pub attempts: u32,
    /// Why the last attempt failed.
    pub error: String,
    /// When it failed, in milliseconds since the Unix epoch.
    pub failed_at: u64,
}

impl FailedJob {
    /// Describes a job that will not be tried again.
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        payload: impl Into<String>,
        attempts: u32,
        error: impl Into<String>,
        failed_at: u64,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            payload: payload.into(),
            attempts,
            error: error.into(),
            failed_at,
        }
    }
}

/// How many jobs a queue holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct QueueSize {
    /// Waiting to run, including delayed ones.
    pub pending: u64,
    /// Held by a worker.
    pub reserved: u64,
    /// Kept after failing.
    pub failed: u64,
}

impl QueueSize {
    /// Counts of a queue.
    pub fn new(pending: u64, reserved: u64, failed: u64) -> Self {
        Self {
            pending,
            reserved,
            failed,
        }
    }
}

/// Where jobs wait. All operations are atomic, so several workers can share a
/// store.
///
/// A worker reports with the `token` of its reservation. A report with an old
/// token returns `false` and changes nothing, because the job was given to
/// another worker after the lease ended.
pub trait QueueStore: Send + Sync + 'static {
    /// Adds a job.
    fn push<'a>(&'a self, queue: &'a str, job: NewJob) -> BoxFuture<'a, Result<(), QueueError>>;

    /// Takes the job that has been ready the longest, counting an attempt and
    /// holding it until [`lease_deadline`].
    fn reserve<'a>(
        &'a self,
        queue: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<Option<ReservedJob>, QueueError>>;

    /// Removes a job that succeeded.
    fn complete<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>>;

    /// Returns a job to the queue, to run again from `available_at`.
    fn release<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
        available_at: u64,
        error: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>>;

    /// Like [`release`](Self::release), but the attempt does not count: the
    /// worker could not try the job.
    fn postpone<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
        available_at: u64,
        error: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>>;

    /// Keeps a job as failed.
    fn fail<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
        error: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<bool, QueueError>>;

    /// Up to `limit` failed jobs, the most recent first.
    fn failed<'a>(
        &'a self,
        queue: &'a str,
        limit: usize,
    ) -> BoxFuture<'a, Result<Vec<FailedJob>, QueueError>>;

    /// Queues a failed job again, with its attempts reset.
    fn retry<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<bool, QueueError>>;

    /// Deletes a failed job.
    fn forget<'a>(&'a self, queue: &'a str, id: &'a str)
    -> BoxFuture<'a, Result<bool, QueueError>>;

    /// Counts the jobs.
    fn size<'a>(&'a self, queue: &'a str, now: u64)
    -> BoxFuture<'a, Result<QueueSize, QueueError>>;
}
