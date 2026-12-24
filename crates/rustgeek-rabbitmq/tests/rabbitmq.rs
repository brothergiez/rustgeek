//! Run against a real broker when `RUSTGEEK_TEST_RABBITMQ_URL` is set, for
//! example `amqp://guest:guest@127.0.0.1:5672/%2f`.
#![allow(missing_docs)]

use std::time::{SystemTime, UNIX_EPOCH};

use rustgeek_rabbitmq::{Outgoing, Rabbit};

async fn rabbit() -> Option<Rabbit> {
    let Ok(url) = std::env::var("RUSTGEEK_TEST_RABBITMQ_URL") else {
        eprintln!("RUSTGEEK_TEST_RABBITMQ_URL is not set; skipping");
        return None;
    };
    Some(Rabbit::connect(&url).await.unwrap())
}

fn queue(test: &str) -> String {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("geek-test-{test}-{unique}")
}

#[tokio::test]
async fn publishes_and_consumes_a_message() {
    let Some(rabbit) = rabbit().await else {
        return;
    };
    let queue = queue("roundtrip");
    rabbit.declare_queue(&queue).await.unwrap();

    let publisher = rabbit.publisher().await.unwrap();
    publisher
        .publish(&queue, Outgoing::new("hello"))
        .await
        .unwrap();

    let mut consumer = rabbit.consumer(&queue).await.unwrap();
    let delivery = consumer.next().await.unwrap().expect("delivery");
    assert_eq!(delivery.body(), b"hello");
    assert!(!delivery.redelivered());
    delivery.ack().await.unwrap();
}

#[tokio::test]
async fn nack_with_requeue_delivers_again() {
    let Some(rabbit) = rabbit().await else {
        return;
    };
    let queue = queue("requeue");
    rabbit.declare_queue(&queue).await.unwrap();

    let publisher = rabbit.publisher().await.unwrap();
    publisher
        .publish(
            &queue,
            Outgoing::json(&serde_json::json!({"id": 1})).unwrap(),
        )
        .await
        .unwrap();

    let mut consumer = rabbit.consumer(&queue).await.unwrap();
    let first = consumer.next().await.unwrap().expect("delivery");
    first.nack(true).await.unwrap();

    let second = consumer.next().await.unwrap().expect("redelivery");
    assert!(second.redelivered());
    let body: serde_json::Value = second.json().unwrap();
    assert_eq!(body["id"], 1);
    second.ack().await.unwrap();
}
