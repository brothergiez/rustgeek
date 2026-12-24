//! Run against a real broker when `RUSTGEEK_TEST_KAFKA_BROKERS` is set, for
//! example `127.0.0.1:9092`.
#![allow(missing_docs)]

use std::time::{SystemTime, UNIX_EPOCH};

use rustgeek_kafka::{Kafka, Outgoing, Start};

async fn kafka() -> Option<Kafka> {
    let Ok(brokers) = std::env::var("RUSTGEEK_TEST_KAFKA_BROKERS") else {
        eprintln!("RUSTGEEK_TEST_KAFKA_BROKERS is not set; skipping");
        return None;
    };
    Some(Kafka::connect_csv(&brokers).await.unwrap())
}

fn topic(test: &str) -> String {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("geek-test-{test}-{unique}")
}

#[tokio::test]
async fn produces_and_consumes_a_record() {
    let Some(kafka) = kafka().await else {
        return;
    };
    let topic = topic("roundtrip");
    kafka.create_topic(&topic, 1).await.unwrap();

    let producer = kafka.producer(&topic, 0).await.unwrap();
    let offset = producer
        .send(
            Outgoing::new("hello")
                .key("user-1")
                .header("kind", "greeting"),
        )
        .await
        .unwrap();

    let mut consumer = kafka.consumer(&topic, 0, Start::Earliest).await.unwrap();
    let record = consumer.next().await.unwrap().expect("record");
    assert_eq!(record.offset(), offset);
    assert_eq!(record.key(), Some(b"user-1".as_slice()));
    assert_eq!(record.value(), Some(b"hello".as_slice()));
    assert_eq!(record.header("kind"), Some(b"greeting".as_slice()));
    assert!(consumer.next().await.unwrap().is_none());
}

#[tokio::test]
async fn latest_skips_records_written_before_the_consumer_starts() {
    let Some(kafka) = kafka().await else {
        return;
    };
    let topic = topic("latest");
    kafka.create_topic(&topic, 1).await.unwrap();

    let producer = kafka.producer(&topic, 0).await.unwrap();
    producer.send(Outgoing::new("before")).await.unwrap();

    let mut consumer = kafka.consumer(&topic, 0, Start::Latest).await.unwrap();
    producer.send(Outgoing::new("after")).await.unwrap();

    let record = consumer.next().await.unwrap().expect("record");
    assert_eq!(record.value(), Some(b"after".as_slice()));
}

#[tokio::test]
async fn rejects_a_negative_partition() {
    let Some(kafka) = kafka().await else {
        return;
    };
    let error = kafka.producer("events", -1).await.unwrap_err();
    assert!(error.to_string().contains("partition"));
}
