#![allow(missing_docs)]

use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use rustgeek_context::RequestContext;
use rustgeek_controller::FromContext;
use rustgeek_core::{IntoResponse, Request, service_fn};
use rustgeek_http::{Server, ServerConfig};
use rustgeek_realtime::{Message, WebSocketUpgrade};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message as Frame;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::{connect_async, tungstenite};

struct Running {
    addr: SocketAddr,
    stop: oneshot::Sender<()>,
    server: tokio::task::JoinHandle<std::io::Result<()>>,
    /// What the server side of each connection saw.
    events: mpsc::UnboundedReceiver<String>,
}

/// An echo server.
async fn start(ping: Duration) -> Running {
    let server = Server::bind("127.0.0.1:0", ServerConfig::default())
        .await
        .unwrap();
    let addr = server.local_addr().unwrap();
    let (stop, stopped) = oneshot::channel::<()>();
    let (report, events) = mpsc::unbounded_channel();
    let service = service_fn(move |request: Request| {
        let report = report.clone();
        async move {
            let mut ctx = RequestContext::new(request, Default::default());
            let upgrade = match WebSocketUpgrade::from_context(&mut ctx).await {
                Ok(upgrade) => upgrade,
                Err(error) => return error.into_response(),
            };
            upgrade
                .allow_origins(["https://app.example.com"])
                .max_message_size(1024)
                .ping_interval(ping)
                .on_upgrade(|mut socket| async move {
                    while let Some(message) = socket.recv().await {
                        match message {
                            Ok(Message::Text(text)) if text == "bye" => {
                                socket.close().await.unwrap();
                            }
                            Ok(message) => socket.send(message).await.unwrap(),
                            Err(error) => report.send(error.to_string()).unwrap(),
                        }
                    }
                    report.send("over".to_owned()).unwrap();
                })
        }
    });
    let server = tokio::spawn(server.serve_with_shutdown(service, async {
        stopped.await.ok();
    }));
    Running {
        addr,
        stop,
        server,
        events,
    }
}

async fn connect(
    addr: SocketAddr,
    origin: Option<&str>,
) -> Result<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>,
    tungstenite::Error,
> {
    let mut request = format!("ws://{addr}/ws").into_client_request().unwrap();
    if let Some(origin) = origin {
        request
            .headers_mut()
            .insert("origin", origin.parse().unwrap());
    }
    connect_async(request).await.map(|(socket, _)| socket)
}

async fn within<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("timed out")
}

#[tokio::test(flavor = "multi_thread")]
async fn echoes_and_closes() {
    let mut running = start(Duration::from_secs(30)).await;
    let mut client = within(connect(running.addr, None)).await.unwrap();

    client.send(Frame::text("hello ✓")).await.unwrap();
    assert_eq!(
        within(client.next()).await.unwrap().unwrap(),
        Frame::text("hello ✓")
    );
    client.send(Frame::binary(vec![0, 1, 2])).await.unwrap();
    assert_eq!(
        within(client.next()).await.unwrap().unwrap(),
        Frame::binary(vec![0, 1, 2])
    );

    client.send(Frame::text("bye")).await.unwrap();
    let close = within(client.next()).await.unwrap().unwrap();
    assert!(
        matches!(&close, Frame::Close(Some(frame)) if frame.code == CloseCode::Normal),
        "{close:?}"
    );
    while within(client.next()).await.is_some() {}
    assert_eq!(within(running.events.recv()).await.unwrap(), "over");
}

#[tokio::test(flavor = "multi_thread")]
async fn client_closing_ends_the_connection() {
    let mut running = start(Duration::from_secs(30)).await;
    let mut client = within(connect(running.addr, None)).await.unwrap();
    within(client.close(None)).await.unwrap();
    while within(client.next()).await.is_some() {}
    assert_eq!(within(running.events.recv()).await.unwrap(), "over");
}

#[tokio::test(flavor = "multi_thread")]
async fn rejects_oversized_messages() {
    let mut running = start(Duration::from_secs(30)).await;
    let mut client = within(connect(running.addr, None)).await.unwrap();
    client.send(Frame::text("x".repeat(2000))).await.unwrap();
    let error = within(running.events.recv()).await.unwrap();
    assert!(error.contains("too long"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn disconnects_a_client_that_stops_answering() {
    let mut running = start(Duration::from_millis(100)).await;
    // A client that reads answers pings by itself.
    let mut alive = within(connect(running.addr, None)).await.unwrap();
    let reading = tokio::spawn(async move { while alive.next().await.is_some() {} });
    // One that does not, never does.
    let _silent = within(connect(running.addr, None)).await.unwrap();

    assert_eq!(within(running.events.recv()).await.unwrap(), "over");
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(running.events.try_recv().is_err());
    assert!(!reading.is_finished());
}

#[tokio::test(flavor = "multi_thread")]
async fn closes_connections_on_shutdown() {
    let mut running = start(Duration::from_secs(30)).await;
    let mut client = within(connect(running.addr, None)).await.unwrap();
    client.send(Frame::text("ready")).await.unwrap();
    within(client.next()).await.unwrap().unwrap();

    running.stop.send(()).unwrap();
    let close = within(client.next()).await.unwrap().unwrap();
    assert!(
        matches!(&close, Frame::Close(Some(frame)) if frame.code == CloseCode::Away),
        "{close:?}"
    );
    while within(client.next()).await.is_some() {}
    within(running.server).await.unwrap().unwrap();
    assert_eq!(running.events.try_recv().unwrap(), "over");
}

#[tokio::test(flavor = "multi_thread")]
async fn checks_the_origin() {
    let running = start(Duration::from_secs(30)).await;
    let same = format!("http://{}", running.addr);
    for origin in [same.as_str(), "https://app.example.com"] {
        within(connect(running.addr, Some(origin))).await.unwrap();
    }
    for origin in ["https://evil.example.com", "null"] {
        match within(connect(running.addr, Some(origin))).await {
            Err(tungstenite::Error::Http(response)) => assert_eq!(response.status(), 403),
            other => panic!("{origin}: {other:?}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn requires_a_handshake() {
    let running = start(Duration::from_secs(30)).await;
    let mut stream = TcpStream::connect(running.addr).await.unwrap();
    stream
        .write_all(b"GET /ws HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut response = String::new();
    within(stream.read_to_string(&mut response)).await.unwrap();
    assert!(response.starts_with("HTTP/1.1 426"), "{response}");
}
