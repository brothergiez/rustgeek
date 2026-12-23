use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use forgeapi_core::{BoxError, BoxFuture};
use forgeapi_di::Container;
use tokio::sync::Semaphore;
use tokio::task::{AbortHandle, JoinSet};

use crate::job::{Job, JobContext, Permanent};
use crate::queue::{Queue, QueueError, after, now};
use crate::store::ReservedJob;

/// How long to wait before offering a job again to workers that do not know it,
/// which happens while a new release is being rolled out.
const UNKNOWN_JOB_DELAY: Duration = Duration::from_secs(30);

/// Runs one attempt of a job from its JSON.
type Run = fn(String, JobContext) -> BoxFuture<'static, Result<(), BoxError>>;

#[derive(Clone, Copy)]
struct Handler {
    run: Run,
    backoff: fn(u32) -> Duration,
}

fn run_job<J: Job>(payload: String, ctx: JobContext) -> BoxFuture<'static, Result<(), BoxError>> {
    Box::pin(async move {
        // A payload that does not decode never will.
        let job: J = serde_json::from_str(&payload)
            .map_err(|error| Permanent::new(format!("invalid payload: {error}")))?;
        job.handle(ctx).await
    })
}

/// Stops a task when the value is dropped.
pub(crate) struct AbortOnDrop(pub(crate) AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Takes jobs from a [`Queue`] and runs them.
///
/// A job that fails is retried after its [`backoff`](Job::backoff) until its
/// [`MAX_ATTEMPTS`](Job::MAX_ATTEMPTS), then kept as failed. Panics and
/// timeouts count as failures.
pub struct Worker {
    queue: Queue,
    handlers: HashMap<&'static str, Handler>,
    services: Option<Container>,
    concurrency: usize,
    poll_interval: Duration,
    shutdown_timeout: Duration,
}

impl Worker {
    /// A worker of `queue` running up to four jobs at once.
    pub fn new(queue: Queue) -> Self {
        Self {
            queue,
            handlers: HashMap::new(),
            services: None,
            concurrency: 4,
            poll_interval: Duration::from_millis(500),
            shutdown_timeout: Duration::from_secs(30),
        }
    }

    /// Handles jobs of type `J`.
    ///
    /// # Panics
    ///
    /// Panics when another job type uses the same [`Job::NAME`].
    #[must_use]
    pub fn register<J: Job>(mut self) -> Self {
        let handler = Handler {
            run: run_job::<J>,
            backoff: J::backoff,
        };
        assert!(
            self.handlers.insert(J::NAME, handler).is_none(),
            "two jobs are named `{}`",
            J::NAME
        );
        self
    }

    /// The container that [`JobContext::resolve`] uses.
    #[must_use]
    pub fn services(mut self, container: Container) -> Self {
        self.services = Some(container);
        self
    }

    /// How many jobs may run at once, at least one.
    #[must_use]
    pub fn concurrency(mut self, jobs: usize) -> Self {
        self.concurrency = jobs.max(1);
        self
    }

    /// How often an empty queue is checked. Defaults to 500 ms.
    #[must_use]
    pub fn poll_interval(mut self, interval: Duration) -> Self {
        self.poll_interval = interval;
        self
    }

    /// How long running jobs may take to finish on shutdown. Defaults to 30 s.
    #[must_use]
    pub fn shutdown_timeout(mut self, timeout: Duration) -> Self {
        self.shutdown_timeout = timeout;
        self
    }

    /// Runs jobs until `shutdown` resolves, then waits for running ones.
    ///
    /// ```no_run
    /// # async fn example(worker: forgeapi_jobs::Worker) {
    /// worker.run(async { tokio::signal::ctrl_c().await.ok(); }).await;
    /// # }
    /// ```
    pub async fn run(self, shutdown: impl Future<Output = ()> + Send) {
        let worker = Arc::new(self);
        let slots = Arc::new(Semaphore::new(worker.concurrency));
        let mut running = JoinSet::new();
        let mut shutdown = std::pin::pin!(shutdown);
        tracing::info!(queue = worker.queue.name(), "worker started");

        loop {
            let slot = tokio::select! {
                biased;
                () = &mut shutdown => break,
                slot = slots.clone().acquire_owned() => slot,
            };
            // The semaphore is never closed.
            let Ok(slot) = slot else { break };
            // Not raced against shutdown: a cancelled reservation would be lost
            // until its lease ended.
            let reserved = worker.reserve().await;
            while running.try_join_next().is_some() {}
            match reserved {
                Ok(Some(job)) => {
                    let worker = worker.clone();
                    running.spawn(async move {
                        worker.process(job).await;
                        drop(slot);
                    });
                    continue;
                }
                Ok(None) => {}
                Err(error) => tracing::error!(%error, "failed to reserve a job"),
            }
            drop(slot);
            tokio::select! {
                () = &mut shutdown => break,
                () = tokio::time::sleep(worker.poll_interval) => {}
            }
        }

        let drain = async { while running.join_next().await.is_some() {} };
        if tokio::time::timeout(worker.shutdown_timeout, drain)
            .await
            .is_err()
        {
            tracing::warn!("stopping unfinished jobs; they will run again");
            running.shutdown().await;
        }
        tracing::info!(queue = worker.queue.name(), "worker stopped");
    }

    /// Runs the jobs that are ready, one at a time, and returns how many
    /// attempts were made. Delayed jobs and pending retries stay queued, which
    /// makes this useful in tests.
    pub async fn run_until_empty(&self) -> Result<usize, QueueError> {
        let mut attempts = 0;
        while let Some(job) = self.reserve().await? {
            self.process(job).await;
            attempts += 1;
        }
        Ok(attempts)
    }

    async fn reserve(&self) -> Result<Option<ReservedJob>, QueueError> {
        self.queue.store.reserve(&self.queue.name, now()).await
    }

    /// Runs one attempt and reports the outcome to the store.
    async fn process(&self, job: ReservedJob) {
        let handler = self.handlers.get(job.name.as_str()).copied();
        let outcome = match handler {
            // It was reserved more often than allowed without ever reporting.
            _ if job.attempts > job.max_attempts => Err(Failure::Final(
                "no attempts left; a worker may have stopped while running the job".to_owned(),
            )),
            Some(handler) => self.attempt(handler, &job).await,
            None => Err(Failure::Unknown),
        };

        let store = &self.queue.store;
        let queue = &self.queue.name;
        let reported = match outcome {
            Ok(()) => {
                tracing::debug!(job = %job.name, id = %job.id, "job succeeded");
                store.complete(queue, &job.id, &job.token).await
            }
            Err(Failure::Unknown) => {
                let error = format!("no handler is registered for `{}`", job.name);
                tracing::warn!(job = %job.name, id = %job.id, "{error}, postponing it");
                let at = after(now(), UNKNOWN_JOB_DELAY);
                store.postpone(queue, &job.id, &job.token, at, &error).await
            }
            Err(Failure::Retry(error, delay)) if job.attempts < job.max_attempts => {
                tracing::warn!(job = %job.name, id = %job.id, attempt = job.attempts, %error,
                    "job failed, will retry");
                let at = after(now(), delay);
                store.release(queue, &job.id, &job.token, at, &error).await
            }
            Err(Failure::Retry(error, _) | Failure::Final(error)) => {
                tracing::error!(job = %job.name, id = %job.id, attempt = job.attempts, %error,
                    "job failed");
                store.fail(queue, &job.id, &job.token, &error, now()).await
            }
        };
        match reported {
            Ok(true) => {}
            Ok(false) => tracing::warn!(job = %job.name, id = %job.id,
                "the job was taken over after its lease ended"),
            // The lease will end and the job will run again.
            Err(error) => tracing::error!(job = %job.name, id = %job.id, %error,
                "failed to report a job"),
        }
    }

    async fn attempt(&self, handler: Handler, job: &ReservedJob) -> Result<(), Failure> {
        let ctx = JobContext {
            id: job.id.as_str().into(),
            attempt: job.attempts,
            services: self.services.as_ref().map(Container::scope),
        };
        let retry = |error| Failure::Retry(error, (handler.backoff)(job.attempts));
        // A separate task, so a panic does not reach the worker.
        let task = tokio::spawn((handler.run)(job.payload.clone(), ctx));
        let _guard = AbortOnDrop(task.abort_handle());
        match tokio::time::timeout(job.timeout, task).await {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err(error))) if error.is::<Permanent>() => Err(Failure::Final(error.to_string())),
            Ok(Ok(Err(error))) => Err(retry(error.to_string())),
            Ok(Err(panic)) => Err(retry(format!("the job panicked: {panic}"))),
            Err(_) => Err(retry(format!("timed out after {:?}", job.timeout))),
        }
    }
}

/// Why an attempt did not succeed.
enum Failure {
    /// This worker has no handler for the job.
    Unknown,
    Retry(String, Duration),
    Final(String),
}

impl fmt::Debug for Worker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Worker")
            .field("queue", &self.queue)
            .field("jobs", &self.handlers.keys().collect::<Vec<_>>())
            .field("concurrency", &self.concurrency)
            .finish_non_exhaustive()
    }
}
