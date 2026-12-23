use std::any::type_name;
use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use forgeapi_core::BoxError;
use forgeapi_di::Scope;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// A unit of background work. Its fields are stored in the queue as JSON.
pub trait Job: Serialize + DeserializeOwned + Send + 'static {
    /// Identifies the job in the queue. Keep it stable across releases.
    const NAME: &'static str;

    /// How often the job is tried before it is kept as failed.
    const MAX_ATTEMPTS: u32 = 3;

    /// How long one attempt may take.
    const TIMEOUT: Duration = Duration::from_secs(60);

    /// How long to wait after the failed attempt number `attempt`, from 1.
    /// Doubles from one second up to about an hour.
    fn backoff(attempt: u32) -> Duration {
        Duration::from_secs(1 << attempt.saturating_sub(1).min(12))
    }

    /// Does the work. An error schedules another attempt; wrap it in
    /// [`Permanent`] to fail at once.
    fn handle(self, ctx: JobContext) -> impl Future<Output = Result<(), BoxError>> + Send;
}

/// What a running job knows about itself, and access to services.
pub struct JobContext {
    pub(crate) id: Arc<str>,
    pub(crate) attempt: u32,
    pub(crate) services: Option<Scope>,
}

impl JobContext {
    /// The identifier returned when the job was dispatched.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The number of this attempt, starting at 1.
    pub fn attempt(&self) -> u32 {
        self.attempt
    }

    /// Resolves a service from the container given to the worker. Every attempt
    /// has its own scope.
    pub fn resolve<T: ?Sized + Send + Sync + 'static>(&self) -> Result<Arc<T>, BoxError> {
        let services = self.services.as_ref().ok_or_else(|| {
            format!(
                "cannot resolve `{}`: the worker has no services",
                type_name::<T>()
            )
        })?;
        Ok(services.resolve::<T>()?)
    }
}

impl fmt::Debug for JobContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JobContext")
            .field("id", &self.id)
            .field("attempt", &self.attempt)
            .finish_non_exhaustive()
    }
}

/// An error that retrying cannot fix, such as a recipient that no longer exists.
///
/// ```
/// # use forgeapi_jobs::{BoxError, Permanent};
/// fn check(exists: bool) -> Result<(), BoxError> {
///     if !exists {
///         return Err(Permanent::new("the account was deleted").into());
///     }
///     Ok(())
/// }
/// ```
#[derive(Debug)]
pub struct Permanent(BoxError);

impl Permanent {
    /// Marks `error` as final.
    pub fn new(error: impl Into<BoxError>) -> Self {
        Self(error.into())
    }
}

impl fmt::Display for Permanent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl std::error::Error for Permanent {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.0.source()
    }
}
