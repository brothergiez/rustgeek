#![allow(missing_docs)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use rustgeek_di::Container;
use rustgeek_jobs::{
    BoxError, Job, JobContext, MemoryQueue, Permanent, Queue, Worker, conformance,
};
use serde::{Deserialize, Serialize};

#[derive(Default)]
struct Seen {
    runs: AtomicU32,
}

#[derive(Serialize, Deserialize)]
enum Task {
    Succeed,
    Fail,
    FailFor(u32),
    Refuse,
    Panic,
    Hang,
}

impl Job for Task {
    const NAME: &'static str = "task";
    const TIMEOUT: Duration = Duration::from_millis(50);

    fn backoff(_: u32) -> Duration {
        Duration::ZERO
    }

    async fn handle(self, ctx: JobContext) -> Result<(), BoxError> {
        ctx.resolve::<Seen>()?.runs.fetch_add(1, Ordering::SeqCst);
        match self {
            Task::Succeed => Ok(()),
            Task::Fail => Err("boom".into()),
            Task::FailFor(times) if ctx.attempt() <= times => Err("not yet".into()),
            Task::FailFor(_) => Ok(()),
            Task::Refuse => Err(Permanent::new("never").into()),
            Task::Panic => panic!("oh no"),
            Task::Hang => {
                std::future::pending::<()>().await;
                Ok(())
            }
        }
    }
}

fn setup() -> (Queue, Worker, Arc<Seen>) {
    let queue = Queue::memory();
    let mut services = Container::builder();
    let seen = Arc::new(Seen::default());
    services.instance_arc(seen.clone());
    let worker = Worker::new(queue.clone())
        .register::<Task>()
        .services(services.build().unwrap());
    (queue, worker, seen)
}

#[tokio::test]
async fn memory_queue_conforms() {
    conformance::check(&MemoryQueue::new(), "q").await;
}

#[tokio::test]
async fn sync_dispatch_runs_the_job_in_the_caller() {
    #[derive(Serialize, Deserialize)]
    struct Mark;

    static RAN: AtomicU32 = AtomicU32::new(0);

    impl Job for Mark {
        const NAME: &'static str = "mark";

        async fn handle(self, _ctx: JobContext) -> Result<(), BoxError> {
            RAN.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    let queue = Queue::sync();
    assert!(queue.is_sync());
    queue
        .dispatch_in(&Mark, Duration::from_secs(3600))
        .await
        .unwrap();
    assert_eq!(RAN.load(Ordering::SeqCst), 1);
    assert_eq!(queue.size().await.unwrap().pending, 0);
}

#[tokio::test]
async fn sync_dispatch_returns_the_job_error() {
    #[derive(Serialize, Deserialize)]
    struct Boom;

    impl Job for Boom {
        const NAME: &'static str = "boom";

        async fn handle(self, _ctx: JobContext) -> Result<(), BoxError> {
            Err("nope".into())
        }
    }

    let error = Queue::sync().dispatch(&Boom).await.unwrap_err();
    assert!(error.to_string().contains("nope"), "{error}");
}

#[tokio::test]
async fn retries_until_success_or_the_last_attempt() {
    let (queue, worker, _) = setup();
    queue.dispatch(&Task::Succeed).await.unwrap();
    queue.dispatch(&Task::FailFor(2)).await.unwrap();
    assert_eq!(worker.run_until_empty().await.unwrap(), 4);
    assert_eq!(queue.size().await.unwrap(), Default::default());

    let id = queue.dispatch(&Task::Fail).await.unwrap();
    assert_eq!(worker.run_until_empty().await.unwrap(), 3);
    let failed = queue.failed(10).await.unwrap();
    assert_eq!(
        (failed[0].id.as_str(), failed[0].attempts),
        (id.as_str(), 3)
    );
    assert_eq!(failed[0].error, "boom");

    assert!(queue.retry(&id).await.unwrap());
    assert_eq!(worker.run_until_empty().await.unwrap(), 3);
}

#[tokio::test]
async fn records_why_jobs_fail() {
    for (task, attempts, reason) in [
        (Task::Refuse, 1, "never"),
        (Task::Panic, 3, "panicked"),
        (Task::Hang, 3, "timed out"),
    ] {
        let (queue, worker, seen) = setup();
        queue.dispatch(&task).await.unwrap();
        worker.run_until_empty().await.unwrap();

        let failed = queue.failed(1).await.unwrap();
        assert_eq!(failed[0].attempts, attempts, "{reason}");
        assert!(failed[0].error.contains(reason), "{}", failed[0].error);
        assert_eq!(seen.runs.load(Ordering::SeqCst), attempts, "{reason}");
    }
}

#[tokio::test]
async fn keeps_queues_apart_and_waits_for_delays() {
    let (queue, worker, _) = setup();
    queue.named("other").dispatch(&Task::Succeed).await.unwrap();
    queue
        .dispatch_in(&Task::Succeed, Duration::from_secs(60))
        .await
        .unwrap();

    assert_eq!(worker.run_until_empty().await.unwrap(), 0);
    assert_eq!(queue.size().await.unwrap().pending, 1);
    assert_eq!(queue.named("other").size().await.unwrap().pending, 1);
}

#[tokio::test]
async fn unknown_jobs_are_left_for_other_workers() {
    #[derive(Serialize, Deserialize)]
    struct Newer;
    impl Job for Newer {
        const NAME: &'static str = "newer";
        async fn handle(self, _: JobContext) -> Result<(), BoxError> {
            Ok(())
        }
    }
    let (queue, worker, _) = setup();
    queue.dispatch(&Newer).await.unwrap();

    assert_eq!(worker.run_until_empty().await.unwrap(), 1);
    assert_eq!(queue.size().await.unwrap().pending, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_concurrently_and_finishes_on_shutdown() {
    static FINISHED: AtomicU32 = AtomicU32::new(0);

    #[derive(Serialize, Deserialize)]
    struct Slow;
    impl Job for Slow {
        const NAME: &'static str = "slow";
        async fn handle(self, _: JobContext) -> Result<(), BoxError> {
            tokio::time::sleep(Duration::from_millis(100)).await;
            FINISHED.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    let queue = Queue::memory();
    for _ in 0..4 {
        queue.dispatch(&Slow).await.unwrap();
    }
    let worker = Worker::new(queue.clone())
        .register::<Slow>()
        .concurrency(4)
        .poll_interval(Duration::from_millis(5));
    let started = std::time::Instant::now();
    // Asked to stop while all four are running.
    worker
        .run(tokio::time::sleep(Duration::from_millis(30)))
        .await;

    assert_eq!(FINISHED.load(Ordering::SeqCst), 4);
    assert!(started.elapsed() < Duration::from_millis(350));
    assert_eq!(queue.size().await.unwrap(), Default::default());
}
