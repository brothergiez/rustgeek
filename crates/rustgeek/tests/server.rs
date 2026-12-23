//! End-to-end test over a real TCP listener.

use rustgeek::prelude::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

async fn raw_request(addr: std::net::SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    response
}

#[tokio::test(flavor = "multi_thread")]
async fn serves_over_tcp() {
    let mut app = ForgeApp::new();
    app.get("/hello/:name", |Path(name): Path<String>| async move {
        Json(json!({ "message": format!("Hello, {name}!") }))
    });
    app.post("/echo", |body: String| async move { body });

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stopped) = oneshot::channel::<()>();
    let server = tokio::spawn(app.serve(listener, async {
        stopped.await.ok();
    }));

    let response = raw_request(
        addr,
        "GET /hello/sugianto HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(
        response.contains("content-type: application/json"),
        "{response}"
    );
    assert!(
        response.ends_with(r#"{"message":"Hello, sugianto!"}"#),
        "{response}"
    );

    let response = raw_request(
        addr,
        "POST /echo HTTP/1.1\r\nHost: localhost\r\nContent-Length: 5\r\nConnection: close\r\n\r\nforge",
    )
    .await;
    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(response.ends_with("forge"), "{response}");

    let response = raw_request(
        addr,
        "HEAD /hello/sugianto HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(
        response.ends_with("\r\n\r\n"),
        "HEAD must not send a body: {response}"
    );

    stop.send(()).unwrap();
    server.await.unwrap().unwrap();
}
