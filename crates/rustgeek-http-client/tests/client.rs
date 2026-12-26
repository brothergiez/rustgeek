//! The client against a local HTTP server.
#![allow(missing_docs)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use rustgeek_http_client::{HttpClient, HttpClientError};
use serde::Deserialize;

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct Charge {
    id: String,
}

fn serve(response: String) -> String {
    serve_with(move |_request| response.clone())
}

fn serve_with(handler: impl Fn(String) -> String + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = vec![0; 4096];
        let read = stream.read(&mut buffer).unwrap();
        let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
        let response = handler(request);
        stream.write_all(response.as_bytes()).unwrap();
    });
    format!("http://{address}")
}

fn json_response(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[tokio::test]
async fn gets_json() {
    let url = serve(json_response("200 OK", "{\"id\":\"ch_1\"}"));
    let response = HttpClient::new().unwrap().get(&url).send().await.unwrap();

    assert_eq!(response.status().as_u16(), 200);
    assert_eq!(
        response.json::<Charge>().unwrap(),
        Charge { id: "ch_1".into() }
    );
}

#[tokio::test]
async fn posts_json_and_reads_the_request() {
    let url = serve_with(|request| {
        assert!(request.starts_with("POST "), "{request}");
        assert!(
            request.contains("authorization: Bearer secret"),
            "{request}"
        );
        assert!(request.contains("\"amount\":15000"), "{request}");
        json_response("201 Created", "{\"id\":\"ch_2\"}")
    });

    let response = HttpClient::new()
        .unwrap()
        .post(&url)
        .bearer_auth("secret")
        .json(&serde_json::json!({ "amount": 15000 }))
        .unwrap()
        .send()
        .await
        .unwrap();

    assert_eq!(response.status().as_u16(), 201);
    assert_eq!(response.json::<Charge>().unwrap().id, "ch_2");
}

#[tokio::test]
async fn turns_an_error_status_into_an_error() {
    let url = serve(json_response("404 Not Found", "{\"error\":\"missing\"}"));
    let error = HttpClient::new()
        .unwrap()
        .get(&url)
        .send()
        .await
        .unwrap_err();

    assert!(
        matches!(error, HttpClientError::Status { status, .. } if status.as_u16() == 404),
        "{error}"
    );
}

#[tokio::test]
async fn can_return_an_error_status() {
    let url = serve(json_response("404 Not Found", "{\"error\":\"missing\"}"));
    let response = HttpClient::new()
        .unwrap()
        .get(&url)
        .allow_error_status()
        .send()
        .await
        .unwrap();

    assert_eq!(response.status().as_u16(), 404);
    assert_eq!(response.text().unwrap(), "{\"error\":\"missing\"}");
}

#[tokio::test]
async fn times_out_when_the_server_does_not_reply() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || {
        let (_stream, _) = listener.accept().unwrap();
        thread::sleep(Duration::from_secs(2));
    });

    let error = HttpClient::builder()
        .timeout(Duration::from_millis(200))
        .build()
        .unwrap()
        .get(format!("http://{address}"))
        .send()
        .await
        .unwrap_err();

    assert!(matches!(error, HttpClientError::Transport(_)), "{error}");
}
