#![allow(missing_docs)]

use std::sync::Arc;
use std::time::Duration;

use async_graphql::{Context, Object, Schema, Subscription};
use futures_util::{SinkExt, StreamExt};
use rustgeek::graphql::GraphQl;
use rustgeek::prelude::*;
use rustgeek::server::{Server, ServerConfig};
use serde_json::{Value, json};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message as Frame;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

struct Query;

#[Object]
impl Query {
    async fn hello(&self) -> &'static str {
        "hello"
    }

    async fn greet(&self, name: String) -> String {
        format!("hello {name}")
    }

    async fn greeting(&self, ctx: &Context<'_>) -> String {
        let scope = ctx.data::<rustgeek::di::Scope>().expect("request scope");
        scope
            .resolve::<Greeter>()
            .expect("greeter")
            .text()
            .to_owned()
    }
}

struct Mutation;

#[Object]
impl Mutation {
    async fn ping(&self) -> bool {
        true
    }
}

struct SubscriptionRoot;

#[Subscription]
impl SubscriptionRoot {
    async fn ticks(&self) -> impl futures_util::Stream<Item = i32> {
        futures_util::stream::iter([1, 2])
    }
}

struct Greeter;

impl Greeter {
    fn text(&self) -> &'static str {
        "from the container"
    }
}

fn schema() -> Schema<Query, Mutation, SubscriptionRoot> {
    Schema::new(Query, Mutation, SubscriptionRoot)
}

fn app() -> GeekApp {
    let mut app = GeekApp::new();
    app.services().singleton(|()| Arc::new(Greeter));
    app.graphql("/graphql", schema());
    app
}

#[tokio::test]
async fn runs_a_query_and_a_mutation() {
    let client = app().into_test_client();

    let query = client
        .post("/graphql")
        .json(&json!({ "query": "{ hello }" }))
        .send()
        .await;
    query.assert_status(200);
    assert_eq!(query.json::<Value>()["data"]["hello"], "hello");

    let variables = client
        .post("/graphql")
        .json(&json!({
            "query": "query($name: String!) { greet(name: $name) }",
            "variables": { "name": "ana" }
        }))
        .send()
        .await;
    variables.assert_status(200);
    assert_eq!(variables.json::<Value>()["data"]["greet"], "hello ana");

    let mutation = client
        .post("/graphql")
        .json(&json!({ "query": "mutation { ping }" }))
        .send()
        .await;
    mutation.assert_status(200);
    assert_eq!(mutation.json::<Value>()["data"]["ping"], true);
}

#[tokio::test]
async fn accepts_a_get_query_and_a_batch() {
    let client = app().into_test_client();

    let get = client
        .get("/graphql")
        .query(&json!({ "query": "{ hello }" }))
        .send()
        .await;
    get.assert_status(200);
    assert_eq!(get.json::<Value>()["data"]["hello"], "hello");

    let batch = client
        .post("/graphql")
        .json(&json!([{ "query": "{ hello }" }, { "query": "{ hello }" }]))
        .send()
        .await;
    batch.assert_status(200);
    let body = batch.json::<Value>();
    assert_eq!(body.as_array().unwrap().len(), 2);
    assert_eq!(body[0]["data"]["hello"], "hello");
}

#[tokio::test]
async fn reports_field_errors_and_rejects_unsafe_posts() {
    let client = app().into_test_client();

    let missing = client
        .post("/graphql")
        .json(&json!({ "query": "{ missing }" }))
        .send()
        .await;
    missing.assert_status(200);
    assert!(missing.json::<Value>()["errors"].is_array());

    let plain = client
        .post("/graphql")
        .header("content-type", "text/plain")
        .body("{ hello }")
        .send()
        .await;
    plain.assert_status(400);

    let mutation = client
        .get("/graphql")
        .query(&json!({ "query": "mutation { ping }" }))
        .send()
        .await;
    mutation.assert_status(405);
}

#[tokio::test]
async fn serves_the_schema_the_playground_and_a_service() {
    let client = app().into_test_client();

    let sdl = client.get("/graphql?sdl").send().await;
    sdl.assert_status(200);
    assert!(sdl.text().contains("type Query"));

    let playground = client
        .get("/graphql")
        .header("accept", "text/html")
        .send()
        .await;
    playground.assert_status(200);
    assert!(playground.text().contains("GraphQL"));
    assert_eq!(
        playground.header("content-security-policy"),
        Some(
            "default-src 'none'; script-src 'sha256-i0rVNQZOIpCUt9an3f9F/cnnEZJYmdf3QzVnPVPdPE8='; style-src 'sha256-ZBgd6xbC2DUKzjuv64owrdpB5xQj/QxDc4nZ5OYMm88='; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
        )
    );

    let greeting = client
        .post("/graphql")
        .json(&json!({ "query": "{ greeting }" }))
        .send()
        .await;
    greeting.assert_status(200);
    assert_eq!(
        greeting.json::<Value>()["data"]["greeting"],
        "from the container"
    );

    let mut quiet = GeekApp::new();
    quiet.graphql("/graphql", GraphQl::new(schema()).playground(false));
    let quiet = quiet.into_test_client();
    let hidden = quiet
        .get("/graphql")
        .header("accept", "text/html")
        .send()
        .await;
    hidden.assert_status(400);
}

#[tokio::test]
async fn playground_policy_survives_security_headers() {
    let mut app = app();
    app.middleware(rustgeek::middleware::SecurityHeaders::new());
    let client = app.into_test_client();

    let playground = client
        .get("/graphql")
        .header("accept", "text/html")
        .send()
        .await;
    playground.assert_status(200);
    let policy = playground
        .header("content-security-policy")
        .expect("playground policy");
    assert!(policy.contains("connect-src 'self'"), "{policy}");
    assert!(
        !policy.contains("default-src 'none'; frame-ancestors 'none'"),
        "{policy}"
    );

    let query = client
        .post("/graphql")
        .json(&json!({ "query": "{ hello }" }))
        .send()
        .await;
    query.assert_status(200);
    assert_eq!(
        query.header("content-security-policy"),
        Some("default-src 'none'; frame-ancestors 'none'")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn streams_a_subscription() {
    subscribe("graphql-transport-ws", "subscribe", "next").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn streams_a_legacy_subscription() {
    subscribe("graphql-ws", "start", "data").await;
}

async fn subscribe(protocol: &str, start_type: &str, data_type: &str) {
    let service = app().into_service();
    let server = Server::bind("127.0.0.1:0", ServerConfig::default())
        .await
        .unwrap();
    let addr = server.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(server.serve_with_shutdown(service, async {
        stopped.await.ok();
    }));

    let mut request = format!("ws://{addr}/graphql")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("sec-websocket-protocol", protocol.parse().unwrap());
    let (mut socket, response) =
        tokio::time::timeout(Duration::from_secs(5), connect_async(request))
            .await
            .unwrap()
            .unwrap();
    assert_eq!(response.headers()["sec-websocket-protocol"], protocol);

    socket
        .send(Frame::text(r#"{"type":"connection_init"}"#))
        .await
        .unwrap();
    let ack = next_json(&mut socket).await;
    assert_eq!(ack["type"], "connection_ack");

    let start = format!(
        r#"{{"id":"1","type":"{start_type}","payload":{{"query":"subscription {{ ticks }}"}}}}"#
    );
    socket.send(Frame::text(start)).await.unwrap();
    let first = next_json(&mut socket).await;
    assert_eq!(first["type"], data_type);
    assert_eq!(first["payload"]["data"]["ticks"], 1);
    let second = next_json(&mut socket).await;
    assert_eq!(second["payload"]["data"]["ticks"], 2);
    let done = next_json(&mut socket).await;
    assert_eq!(done["type"], "complete");

    let _ = stop.send(());
    server.await.unwrap().unwrap();
}

async fn next_json(
    socket: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
) -> Value {
    let frame = tokio::time::timeout(Duration::from_secs(5), socket.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    serde_json::from_str(frame.to_text().unwrap()).unwrap()
}
