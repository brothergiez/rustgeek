use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use forgeapi_cache::Cache;
use forgeapi_core::{BoxError, BoxFuture};
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::cron::{Cron, CronError};
use crate::worker::AbortOnDrop;

/// How long the lock of one occurrence is kept, which must exceed the clock
/// difference between instances.
const LOCK_TTL: Duration = Duration::from_secs(300);

/// How long a task stays locked after the instance running it disappears. The
/// lock is renewed while the task runs.
const RUNNING_TTL: Duration = Duration::from_secs(60);

/// The longest sleep before looking at the clock again, so that a changed system
/// clock is noticed.
const MAX_SLEEP: Duration = Duration::from_secs(60);

type Run = Arc<dyn Fn() -> BoxFuture<'static, Result<(), BoxError>> + Send + Sync>;

enum When {
    Every(Duration),
    Cron(Cron),
}

impl When {
    /// The first occurrence after `now`. Occurrences are fixed points in time,
    /// so every instance computes the same ones.
    fn next(&self, now: SystemTime) -> Option<SystemTime> {
        match self {
            Self::Every(interval) => {
                let since = now.duration_since(UNIX_EPOCH).ok()?.as_nanos();
                let step = interval.as_nanos();
                let next = (since / step + 1) * step;
                let seconds = u64::try_from(next / 1_000_000_000).ok()?;
                let nanos = (next % 1_000_000_000) as u32;
                UNIX_EPOCH.checked_add(Duration::new(seconds, nanos))
            }
            Self::Cron(cron) => cron.next_after(now),
        }
    }
}

struct Task {
    name: String,
    when: When,
    run: Run,
}

/// Runs tasks at fixed times.
///
/// A task never overlaps with itself: occurrences that pass while it is still
/// running are skipped. For work that must be retried, dispatch a job from the
/// task.
///
/// ```no_run
/// use std::time::Duration;
///
/// use forgeapi_jobs::Scheduler;
///
/// # async fn example() -> Result<(), forgeapi_jobs::CronError> {
/// let scheduler = Scheduler::new()
///     .every("heartbeat", Duration::from_secs(30), || async { Ok(()) })
///     .cron("nightly-report", "0 2 * * *", || async { Ok(()) })?;
/// scheduler.run(std::future::pending()).await;
/// # Ok(())
/// # }
/// ```
pub struct Scheduler {
    tasks: Vec<Task>,
    lock: Option<Cache>,
    shutdown_timeout: Duration,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl Scheduler {
    /// A scheduler without tasks.
    pub fn new() -> Self {
        Self {
            tasks: Vec::new(),
            lock: None,
            shutdown_timeout: Duration::from_secs(30),
        }
    }

    /// Runs each occurrence on only one of the instances sharing `cache`, such
    /// as a Redis cache, and skips it while any of them is still running the
    /// task. When the cache cannot be reached, the occurrence is skipped.
    #[must_use]
    pub fn single_instance(mut self, cache: Cache) -> Self {
        self.lock = Some(cache.namespaced("schedule"));
        self
    }

    /// How long running tasks may take to finish on shutdown. Defaults to 30
    /// seconds.
    #[must_use]
    pub fn shutdown_timeout(mut self, timeout: Duration) -> Self {
        self.shutdown_timeout = timeout;
        self
    }

    /// Runs `task` every `interval`, counted from the Unix epoch: an interval of
    /// one hour runs on the hour.
    ///
    /// # Panics
    ///
    /// Panics when the interval is zero or the name is taken.
    #[must_use]
    pub fn every<F, Fut>(self, name: &str, interval: Duration, task: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), BoxError>> + Send + 'static,
    {
        assert!(!interval.is_zero(), "the interval of `{name}` is zero");
        self.add(name, When::Every(interval), task)
    }

    /// Runs `task` when the [`Cron`] expression matches, in UTC.
    ///
    /// # Panics
    ///
    /// Panics when the name is taken.
    pub fn cron<F, Fut>(self, name: &str, expression: &str, task: F) -> Result<Self, CronError>
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), BoxError>> + Send + 'static,
    {
        let cron = Cron::parse(expression)?;
        Ok(self.add(name, When::Cron(cron), task))
    }

    fn add<F, Fut>(mut self, name: &str, when: When, task: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), BoxError>> + Send + 'static,
    {
        assert!(
            self.tasks.iter().all(|existing| existing.name != name),
            "a task named `{name}` is already scheduled"
        );
        self.tasks.push(Task {
            name: name.to_owned(),
            when,
            run: Arc::new(move || Box::pin(task())),
        });
        self
    }

    /// Runs the tasks until `shutdown` completes, then waits for those running.
    pub async fn run(self, shutdown: impl Future<Output = ()>) {
        let (stop, stopped) = watch::channel(false);
        let mut loops = JoinSet::new();
        for task in self.tasks {
            loops.spawn(repeat(task, self.lock.clone(), stopped.clone()));
        }

        shutdown.await;
        let _ = stop.send(true);
        let finished = async { while loops.join_next().await.is_some() {} };
        if tokio::time::timeout(self.shutdown_timeout, finished)
            .await
            .is_err()
        {
            tracing::warn!("stopping scheduled tasks that are still running");
            loops.shutdown().await;
        }
    }
}

impl fmt::Debug for Scheduler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tasks: Vec<&str> = self.tasks.iter().map(|task| task.name.as_str()).collect();
        f.debug_struct("Scheduler")
            .field("tasks", &tasks)
            .finish_non_exhaustive()
    }
}

/// Waits for each occurrence of one task and runs it.
async fn repeat(task: Task, lock: Option<Cache>, mut stopped: watch::Receiver<bool>) {
    let mut last = SystemTime::now();
    loop {
        // Never the same occurrence twice, even if the clock moved back.
        let Some(due) = task.when.next(SystemTime::now().max(last)) else {
            return;
        };
        last = due;
        while let Ok(remaining) = due.duration_since(SystemTime::now()) {
            tokio::select! {
                _ = stopped.changed() => return,
                () = tokio::time::sleep(remaining.min(MAX_SLEEP)) => {}
            }
        }
        if *stopped.borrow() {
            return;
        }
        if let Some(lock) = &lock
            && !claim(lock, &task.name, due).await
        {
            continue;
        }

        // A task of its own, so that a panic does not end the schedule.
        let mut running = tokio::spawn((task.run)());
        let _guard = AbortOnDrop(running.abort_handle());
        let outcome = match &lock {
            Some(lock) => hold(lock, &task.name, &mut running).await,
            None => (&mut running).await,
        };
        match outcome {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                tracing::error!(task = %task.name, %error, "scheduled task failed");
            }
            Err(error) => {
                tracing::error!(task = %task.name, %error, "scheduled task panicked");
            }
        }
    }
}

fn running_key(name: &str) -> String {
    format!("{name}:running")
}

/// Keeps the task locked until `work` completes.
async fn hold<T>(lock: &Cache, name: &str, work: impl Future<Output = T>) -> T {
    let key = running_key(name);
    let mut work = std::pin::pin!(work);
    let output = loop {
        tokio::select! {
            output = &mut work => break output,
            () = tokio::time::sleep(RUNNING_TTL / 3) => {
                if let Err(error) = lock.set_for(&key, &true, RUNNING_TTL).await {
                    tracing::warn!(task = %name, %error, "cannot renew the lock of a running task");
                }
            }
        }
    };
    if let Err(error) = lock.delete(&key).await {
        tracing::warn!(task = %name, %error, "cannot unlock a finished task");
    }
    output
}

/// Whether this instance is the one to run the occurrence.
async fn claim(lock: &Cache, name: &str, due: SystemTime) -> bool {
    let millis = due
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let claimed = match lock.add(&format!("{name}:{millis}"), &true, LOCK_TTL).await {
        Ok(true) => lock.add(&running_key(name), &true, RUNNING_TTL).await,
        other => other,
    };
    match claimed {
        Ok(claimed) => claimed,
        Err(error) => {
            tracing::error!(task = %name, %error, "cannot lock scheduled task, skipping it");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn renews_the_lock_of_a_long_task() {
        let cache = Cache::memory();
        let key = running_key("report");
        assert!(cache.add(&key, &true, RUNNING_TTL).await.unwrap());

        let work = async {
            tokio::time::sleep(RUNNING_TTL * 3).await;
            // Still locked, although longer ago than the lock lasts.
            assert!(!cache.add(&key, &true, RUNNING_TTL).await.unwrap());
        };
        hold(&cache, "report", work).await;

        assert!(cache.add(&key, &true, RUNNING_TTL).await.unwrap());
    }
}
