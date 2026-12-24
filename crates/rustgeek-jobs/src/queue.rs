use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustgeek_core::BoxError;
use rustgeek_di::Container;
use rustgeek_error::GeekError;

use crate::job::{Job, JobContext};
use crate::memory::MemoryQueue;
use crate::store::{FailedJob, NewJob, QueueSize, QueueStore};
use crate::worker::AbortOnDrop;

/// The queue used unless another name is chosen.
const DEFAULT_QUEUE: &str = "default";

/// A queue operation failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum QueueError {
    /// The store could not be reached or rejected the operation.
    Store(BoxError),
    /// A job could not be converted to JSON.
    Serialization(serde_json::Error),
    /// A job on the sync connection failed.
    Job(String),
}

impl QueueError {
    /// A store failure.
    pub fn store(error: impl Into<BoxError>) -> Self {
        QueueError::Store(error.into())
    }
}

impl fmt::Display for QueueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            QueueError::Store(error) => write!(f, "queue store failed: {error}"),
            QueueError::Serialization(error) => write!(f, "job cannot be serialized: {error}"),
            QueueError::Job(error) => write!(f, "job failed: {error}"),
        }
    }
}

impl std::error::Error for QueueError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            QueueError::Store(error) => Some(&**error),
            QueueError::Serialization(error) => Some(error),
            QueueError::Job(_) => None,
        }
    }
}

/// Queue failures are server errors; their details are not sent to clients.
impl From<QueueError> for GeekError {
    fn from(error: QueueError) -> Self {
        GeekError::internal("queue operation failed").with_source(error)
    }
}

/// The time now, in milliseconds since the Unix epoch.
pub(crate) fn now() -> u64 {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

/// `time` plus `delay`, in milliseconds.
pub(crate) fn after(time: u64, delay: Duration) -> u64 {
    time.saturating_add(u64::try_from(delay.as_millis()).unwrap_or(u64::MAX))
}

/// A random identifier.
fn random_id() -> Result<String, QueueError> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| QueueError::store(error.to_string()))?;
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}

/// A named queue in a [`QueueStore`].
///
/// Cloning is cheap and shares the store. Register one in the container to
/// dispatch jobs from services.
#[derive(Clone)]
pub struct Queue {
    pub(crate) store: Arc<dyn QueueStore>,
    pub(crate) name: Arc<str>,
    sync: bool,
    services: Arc<Mutex<Option<Container>>>,
}

impl Queue {
    /// The default queue of `store`.
    pub fn new(store: impl QueueStore) -> Self {
        Self {
            store: Arc::new(store),
            name: DEFAULT_QUEUE.into(),
            sync: false,
            services: Arc::new(Mutex::new(None)),
        }
    }

    /// A queue inside the process.
    pub fn memory() -> Self {
        Self::new(MemoryQueue::new())
    }

    /// Runs each job in the process that dispatches it.
    ///
    /// This is the `sync` connection. A delay is ignored, the job runs once, and
    /// a failure is returned to the caller. Nothing is stored for a worker.
    pub fn sync() -> Self {
        let mut queue = Self::memory();
        queue.sync = true;
        queue
    }

    /// Whether dispatch runs the job immediately.
    pub fn is_sync(&self) -> bool {
        self.sync
    }

    /// Gives sync jobs the services [`JobContext::resolve`] uses.
    ///
    /// The application calls this after the container is built.
    pub fn attach_services(&self, container: Container) {
        *self.services.lock().unwrap_or_else(PoisonError::into_inner) = Some(container);
    }

    /// Another queue in the same store, such as `emails`.
    #[must_use]
    pub fn named(&self, name: &str) -> Self {
        Self {
            store: self.store.clone(),
            name: name.into(),
            sync: self.sync,
            services: self.services.clone(),
        }
    }

    /// The queue name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Adds a job to run as soon as possible and returns its identifier.
    pub async fn dispatch<J: Job>(&self, job: &J) -> Result<String, QueueError> {
        self.dispatch_in(job, Duration::ZERO).await
    }

    /// Adds a job to run after `delay`.
    pub async fn dispatch_in<J: Job>(
        &self,
        job: &J,
        delay: Duration,
    ) -> Result<String, QueueError> {
        let id = random_id()?;
        let payload = serde_json::to_string(job).map_err(QueueError::Serialization)?;
        if self.sync {
            self.run_now::<J>(&id, payload).await?;
            return Ok(id);
        }
        let job = NewJob {
            id: id.clone(),
            name: J::NAME.to_owned(),
            payload,
            max_attempts: J::MAX_ATTEMPTS.max(1),
            timeout: J::TIMEOUT,
            available_at: after(now(), delay),
        };
        self.store.push(&self.name, job).await?;
        Ok(id)
    }

    /// Runs one sync job and returns its failure to the caller.
    async fn run_now<J: Job>(&self, id: &str, payload: String) -> Result<(), QueueError> {
        let job: J = serde_json::from_str(&payload).map_err(QueueError::Serialization)?;
        let services = self
            .services
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let ctx = JobContext {
            id: id.into(),
            attempt: 1,
            services: services.map(|container| container.scope()),
        };
        let task = tokio::spawn(async move { job.handle(ctx).await });
        let _guard = AbortOnDrop(task.abort_handle());
        match tokio::time::timeout(J::TIMEOUT, task).await {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err(error))) => Err(QueueError::Job(error.to_string())),
            Ok(Err(panic)) => Err(QueueError::Job(format!("the job panicked: {panic}"))),
            Err(_) => Err(QueueError::Job(format!("timed out after {:?}", J::TIMEOUT))),
        }
    }

    /// Up to `limit` failed jobs, the most recent first.
    pub async fn failed(&self, limit: usize) -> Result<Vec<FailedJob>, QueueError> {
        self.store.failed(&self.name, limit).await
    }

    /// Queues a failed job again. Returns whether there was one.
    pub async fn retry(&self, id: &str) -> Result<bool, QueueError> {
        self.store.retry(&self.name, id, now()).await
    }

    /// Deletes a failed job. Returns whether there was one.
    pub async fn forget(&self, id: &str) -> Result<bool, QueueError> {
        self.store.forget(&self.name, id).await
    }

    /// How many jobs the queue holds.
    pub async fn size(&self) -> Result<QueueSize, QueueError> {
        self.store.size(&self.name, now()).await
    }
}

impl fmt::Debug for Queue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Queue")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}
