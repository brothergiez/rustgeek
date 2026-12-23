#![allow(missing_docs)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use rustgeek_cache::Cache;
use rustgeek_jobs::Scheduler;

fn counting(
    count: &Arc<AtomicUsize>,
) -> impl Fn() -> std::future::Ready<Result<(), rustgeek_jobs::BoxError>> + Send + Sync + 'static {
    let count = count.clone();
    move || {
        count.fetch_add(1, Ordering::SeqCst);
        std::future::ready(Ok(()))
    }
}

async fn after(duration: Duration) {
    tokio::time::sleep(duration).await;
}

#[tokio::test]
async fn runs_repeatedly_until_shutdown() {
    let count = Arc::new(AtomicUsize::new(0));
    Scheduler::new()
        .every("count", Duration::from_millis(50), counting(&count))
        .run(after(Duration::from_millis(400)))
        .await;

    let runs = count.load(Ordering::SeqCst);
    assert!((3..=9).contains(&runs), "{runs} runs");
    after(Duration::from_millis(150)).await;
    assert_eq!(count.load(Ordering::SeqCst), runs);
}

#[tokio::test]
async fn failures_and_panics_do_not_end_the_schedule() {
    let count = Arc::new(AtomicUsize::new(0));
    let attempts = count.clone();
    Scheduler::new()
        .every("flaky", Duration::from_millis(50), move || {
            let run = attempts.fetch_add(1, Ordering::SeqCst);
            async move {
                assert!(run != 0, "the first run panics");
                Err("always fails".into())
            }
        })
        .run(after(Duration::from_millis(300)))
        .await;
    assert!(count.load(Ordering::SeqCst) >= 3);
}

#[tokio::test]
async fn a_slow_task_does_not_overlap_and_is_finished_on_shutdown() {
    let started = Arc::new(AtomicUsize::new(0));
    let finished = Arc::new(AtomicUsize::new(0));
    let (starts, ends) = (started.clone(), finished.clone());
    Scheduler::new()
        .every("slow", Duration::from_millis(20), move || {
            starts.fetch_add(1, Ordering::SeqCst);
            let ends = ends.clone();
            async move {
                after(Duration::from_millis(500)).await;
                ends.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
        })
        .run(after(Duration::from_millis(200)))
        .await;
    assert_eq!(started.load(Ordering::SeqCst), 1);
    assert_eq!(finished.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn instances_sharing_a_lock_run_each_occurrence_once() {
    let cache = Cache::memory();
    let count = Arc::new(AtomicUsize::new(0));
    let instance = || {
        Scheduler::new()
            .single_instance(cache.clone())
            .every("once", Duration::from_millis(200), counting(&count))
            .run(after(Duration::from_millis(1000)))
    };
    tokio::join!(instance(), instance(), instance());

    let runs = count.load(Ordering::SeqCst);
    assert!((3..=6).contains(&runs), "{runs} runs");
}

#[tokio::test]
async fn instances_sharing_a_lock_never_overlap() {
    let cache = Cache::memory();
    let running = Arc::new(AtomicUsize::new(0));
    let overlaps = Arc::new(AtomicUsize::new(0));
    let instance = || {
        let (running, overlaps) = (running.clone(), overlaps.clone());
        Scheduler::new()
            .single_instance(cache.clone())
            // Longer than the interval, so occurrences pass while it runs.
            .every("slow", Duration::from_millis(100), move || {
                let (running, overlaps) = (running.clone(), overlaps.clone());
                async move {
                    if running.fetch_add(1, Ordering::SeqCst) > 0 {
                        overlaps.fetch_add(1, Ordering::SeqCst);
                    }
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    running.fetch_sub(1, Ordering::SeqCst);
                    Ok(())
                }
            })
            .run(after(Duration::from_millis(1000)))
    };
    tokio::join!(instance(), instance(), instance());

    assert_eq!(overlaps.load(Ordering::SeqCst), 0);
}
