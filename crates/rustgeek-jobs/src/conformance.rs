//! Behavior every [`QueueStore`] must have. Store crates call [`check`] from
//! their tests with a queue name nothing else uses.

use std::time::Duration;

use crate::store::{NewJob, QueueSize, QueueStore, lease_deadline};

fn job(id: &str, available_at: u64) -> NewJob {
    NewJob {
        id: id.to_owned(),
        name: "test".to_owned(),
        payload: format!("{{\"id\":\"{id}\",\"text\":\"a'b\\\"c é\"}}"),
        max_attempts: 3,
        timeout: Duration::from_secs(10),
        available_at,
    }
}

/// Panics unless `store` behaves as [`QueueStore`] describes.
pub async fn check(store: &dyn QueueStore, queue: &str) {
    let size = |pending, reserved, failed| QueueSize {
        pending,
        reserved,
        failed,
    };
    // Job identifiers must be unique across queues.
    let (a, b) = (format!("{queue}-a"), format!("{queue}-b"));
    let t = 1_000_000;

    assert!(store.reserve(queue, t).await.unwrap().is_none());
    store.push(queue, job(&a, t + 100)).await.unwrap();
    store.push(queue, job(&b, t)).await.unwrap();
    assert_eq!(store.size(queue, t).await.unwrap(), size(2, 0, 0));

    // The job that has been ready longest comes first; `a` is still delayed.
    let first = store.reserve(queue, t + 50).await.unwrap().unwrap();
    assert_eq!(
        (first.id.as_str(), first.attempts, first.max_attempts),
        (b.as_str(), 1, 3)
    );
    assert_eq!(first.payload, job(&b, t).payload);
    assert_eq!(first.name, "test");
    assert_eq!(first.timeout, Duration::from_secs(10));
    assert!(store.reserve(queue, t + 50).await.unwrap().is_none());
    assert_eq!(store.size(queue, t + 50).await.unwrap(), size(1, 1, 0));

    // A lease that ends gives the job to another worker, and the first one
    // can no longer report.
    let second = store.reserve(queue, t + 100).await.unwrap().unwrap();
    assert_eq!(second.id, a);
    let expired = lease_deadline(t + 50, first.timeout);
    let again = store.reserve(queue, expired).await.unwrap().unwrap();
    assert_eq!((again.id.as_str(), again.attempts), (b.as_str(), 2));
    assert_ne!(again.token, first.token);
    assert!(!store.complete(queue, &b, &first.token).await.unwrap());
    assert!(
        !store
            .fail(queue, &b, &first.token, "stale", t)
            .await
            .unwrap()
    );
    assert!(store.complete(queue, &b, &again.token).await.unwrap());
    assert!(!store.complete(queue, &b, &again.token).await.unwrap());

    // Released jobs wait until their new time.
    let later = expired + 1_000;
    assert!(
        store
            .release(queue, &a, &second.token, later, "try again")
            .await
            .unwrap()
    );
    assert!(store.reserve(queue, later - 1).await.unwrap().is_none());
    let third = store.reserve(queue, later).await.unwrap().unwrap();
    assert_eq!((third.id.as_str(), third.attempts), (a.as_str(), 2));

    // Postponed jobs wait too, without using up an attempt.
    let stale = third.token.clone();
    let later = later + 1_000;
    assert!(
        store
            .postpone(queue, &a, &stale, later, "not here")
            .await
            .unwrap()
    );
    assert!(
        !store
            .postpone(queue, &a, &stale, later, "stale")
            .await
            .unwrap()
    );
    assert!(store.reserve(queue, later - 1).await.unwrap().is_none());
    let third = store.reserve(queue, later).await.unwrap().unwrap();
    assert_eq!((third.id.as_str(), third.attempts), (a.as_str(), 2));

    assert!(
        store
            .fail(queue, &a, &third.token, "broken", later)
            .await
            .unwrap()
    );
    assert!(
        store
            .reserve(queue, u32::MAX.into())
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(store.size(queue, later).await.unwrap(), size(0, 0, 1));
    let failed = store.failed(queue, 10).await.unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(
        (failed[0].id.as_str(), failed[0].error.as_str()),
        (a.as_str(), "broken")
    );
    assert_eq!((failed[0].attempts, failed[0].failed_at), (2, later));
    assert!(store.failed(queue, 0).await.unwrap().is_empty());

    // Retrying starts over; only failed jobs can be retried or forgotten.
    assert!(store.retry(queue, &a, later).await.unwrap());
    assert!(!store.retry(queue, &a, later).await.unwrap());
    assert!(!store.forget(queue, &a).await.unwrap());
    let retried = store.reserve(queue, later).await.unwrap().unwrap();
    assert_eq!(retried.attempts, 1);
    store
        .fail(queue, &a, &retried.token, "again", later)
        .await
        .unwrap();
    assert!(store.forget(queue, &a).await.unwrap());
    assert_eq!(store.size(queue, later).await.unwrap(), size(0, 0, 0));
}
