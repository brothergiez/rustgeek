//! Run against real servers when `FORGEAPI_TEST_POSTGRES_URL` or
//! `FORGEAPI_TEST_MYSQL_URL` is set.
#![cfg(feature = "database")]
#![allow(missing_docs)]

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use forgeapi_database::{Database, PoolOptions};
use forgeapi_jobs::{DatabaseQueue, NewJob, QueueStore, conformance};

async fn check(db: Database) {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let table = format!("jobs_test_{unique}");
    let store = DatabaseQueue::new(db.clone()).table(&table);
    // Installing twice is harmless.
    store.install().await.unwrap();
    store.install().await.unwrap();

    conformance::check(&store, "conformance").await;
    reserves_each_job_once(&store).await;

    db.batch(&format!("DROP TABLE {table}")).await.unwrap();
}

/// Workers asking at the same moment must get different jobs.
async fn reserves_each_job_once(store: &DatabaseQueue) {
    for index in 0..20 {
        let job = NewJob {
            id: format!("parallel-{index}"),
            name: "test".to_owned(),
            payload: "{}".to_owned(),
            max_attempts: 1,
            timeout: std::time::Duration::from_secs(60),
            available_at: 0,
        };
        store.push("parallel", job).await.unwrap();
    }

    let workers: Vec<_> = (0..4)
        .map(|_| {
            let store = store.clone();
            tokio::spawn(async move {
                let mut taken = Vec::new();
                // A locked row is skipped, so an empty answer may be temporary.
                for _ in 0..20 {
                    if let Ok(Some(job)) = store.reserve("parallel", 1).await {
                        taken.push(job.id);
                    }
                }
                taken
            })
        })
        .collect();
    let mut taken = Vec::new();
    for worker in workers {
        taken.extend(worker.await.unwrap());
    }

    let distinct: HashSet<_> = taken.iter().collect();
    assert_eq!(distinct.len(), taken.len(), "a job was reserved twice");
    assert_eq!(taken.len(), 20);
}

fn url(variable: &str) -> Option<String> {
    let url = std::env::var(variable).ok();
    if url.is_none() {
        eprintln!("{variable} is not set; skipping");
    }
    url
}

#[tokio::test(flavor = "multi_thread")]
async fn postgres() {
    if let Some(url) = url("FORGEAPI_TEST_POSTGRES_URL") {
        let options = PoolOptions::new().max_connections(4);
        check(forgeapi_postgres::connect(&url, options).await.unwrap()).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mysql() {
    if let Some(url) = url("FORGEAPI_TEST_MYSQL_URL") {
        let options = PoolOptions::new().max_connections(4);
        check(forgeapi_mysql::connect(&url, options).await.unwrap()).await;
    }
}
