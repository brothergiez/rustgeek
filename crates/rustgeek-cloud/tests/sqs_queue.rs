#![allow(missing_docs)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use rustgeek_cloud::{Sqs, SqsQueue};
use rustgeek_jobs::{NewJob, QueueStore};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

struct Message {
    body: String,
    visible_at: u64,
    receives: u32,
    receipt: Option<String>,
}

#[tokio::test]
async fn sqs_queue_runs_a_job_and_keeps_a_failure() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let messages = Arc::new(Mutex::new(Vec::<Message>::new()));
    let state = messages.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let state = state.clone();
            tokio::spawn(async move {
                let mut buf = vec![0; 16_384];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let target = request
                    .lines()
                    .find_map(|line| line.strip_prefix("x-amz-target: "))
                    .unwrap_or("")
                    .to_owned();
                let body = request.split("\r\n\r\n").nth(1).unwrap_or("");
                let json: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
                let response = handle(&state, &target, &json);
                let reply = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/x-amz-json-1.0\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{response}",
                    response.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
            });
        }
    });

    let sqs = Sqs::new(
        "us-east-1",
        format!("http://{address}/123/jobs"),
        "akid",
        "secret",
    )
    .unwrap();
    let store = SqsQueue::new(sqs);
    let now = now();
    store
        .push(
            "default",
            NewJob::new(
                "job-1",
                "send",
                "{}",
                3,
                std::time::Duration::from_secs(5),
                now,
            ),
        )
        .await
        .unwrap();

    let reserved = store.reserve("default", now).await.unwrap().unwrap();
    assert_eq!(reserved.id, "job-1");
    assert_eq!(reserved.attempts, 1);
    assert!(
        store
            .fail("default", "job-1", &reserved.token, "broken", now)
            .await
            .unwrap()
    );
    let failed = store.failed("default", 10).await.unwrap();
    assert_eq!(failed[0].error, "broken");
    assert!(store.retry("default", "job-1", now).await.unwrap());
    let again = store.reserve("default", now).await.unwrap().unwrap();
    assert_eq!(again.attempts, 1);
    assert!(
        store
            .complete("default", "job-1", &again.token)
            .await
            .unwrap()
    );
    assert!(store.reserve("default", now).await.unwrap().is_none());
}

fn handle(messages: &Mutex<Vec<Message>>, target: &str, json: &serde_json::Value) -> String {
    let mut messages = messages.lock().unwrap();
    let now = now();
    match target {
        "AmazonSQS.SendMessage" => {
            let delay = json["DelaySeconds"].as_u64().unwrap_or(0) * 1_000;
            messages.push(Message {
                body: json["MessageBody"].as_str().unwrap_or("").to_owned(),
                visible_at: now + delay,
                receives: 0,
                receipt: None,
            });
            "{}".to_owned()
        }
        "AmazonSQS.ReceiveMessage" => {
            let visibility = json["VisibilityTimeout"].as_u64().unwrap_or(30) * 1_000;
            let Some(message) = messages
                .iter_mut()
                .find(|message| message.visible_at <= now && message.receipt.is_none())
            else {
                return "{}".to_owned();
            };
            message.receives += 1;
            message.visible_at = now + visibility;
            let receipt = format!("r{}", message.receives);
            message.receipt = Some(receipt.clone());
            serde_json::json!({
                "Messages": [{
                    "Body": message.body,
                    "ReceiptHandle": receipt,
                    "Attributes": { "ApproximateReceiveCount": message.receives.to_string() }
                }]
            })
            .to_string()
        }
        "AmazonSQS.DeleteMessage" => {
            let receipt = json["ReceiptHandle"].as_str().unwrap_or("");
            messages.retain(|message| message.receipt.as_deref() != Some(receipt));
            "{}".to_owned()
        }
        "AmazonSQS.ChangeMessageVisibility" => {
            let receipt = json["ReceiptHandle"].as_str().unwrap_or("");
            let visibility = json["VisibilityTimeout"].as_u64().unwrap_or(0) * 1_000;
            if let Some(message) = messages
                .iter_mut()
                .find(|message| message.receipt.as_deref() == Some(receipt))
            {
                message.visible_at = now + visibility;
                if visibility == 0 {
                    message.receipt = None;
                }
            }
            "{}".to_owned()
        }
        "AmazonSQS.GetQueueAttributes" => {
            let pending = messages
                .iter()
                .filter(|message| message.receipt.is_none())
                .count();
            let reserved = messages.len() - pending;
            serde_json::json!({
                "Attributes": {
                    "ApproximateNumberOfMessages": pending.to_string(),
                    "ApproximateNumberOfMessagesNotVisible": reserved.to_string()
                }
            })
            .to_string()
        }
        _ => {
            let _ = HashMap::<String, String>::new();
            "{}".to_owned()
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}
