//! Configuration-driven applications.

mod common;

use std::time::Duration;

use common::{call, send};
use rustgeek::config::Format;
use rustgeek::prelude::*;

fn config(toml: &str) -> Config {
    Config::builder()
        .source(Format::Toml, toml)
        .env_prefix("FORGE_TEST")
        .env_vars([("FORGE_TEST_APP__NAME", "from-env")])
        .build()
        .unwrap()
}

#[test]
fn applies_server_settings() {
    let app = ForgeApp::from_config(config(
        "[server]\nhost = \"0.0.0.0\"\nport = 8080\nrequest_timeout = 0\n",
    ))
    .unwrap();
    let settings = app.server_settings();
    assert_eq!(settings.address(), "0.0.0.0:8080");
    assert_eq!(settings.request_timeout(), None);
    assert_eq!(settings.body_limit, rustgeek::context::DEFAULT_BODY_LIMIT);
    assert!(app.config().is_some());
}

#[test]
fn rejects_invalid_server_settings() {
    let error = ForgeApp::from_config(config("[server]\nport = \"not-a-port\"\n")).unwrap_err();
    assert!(error.to_string().contains("server.port"), "{error}");
}

#[tokio::test]
async fn exposes_configuration_to_handlers() {
    let mut app = ForgeApp::from_config(config("[app]\ngreeting = \"hello\"\n")).unwrap();
    app.get("/", |State(config): State<Config>| async move {
        let greeting: String = config.get("app.greeting")?;
        let name: String = config.get("app.name")?;
        Ok::<_, ForgeError>(format!("{greeting} {name}"))
    });

    let response = call(&app.into_service(), Method::GET, "/").await;
    assert_eq!(response.text(), "hello from-env");
}

#[tokio::test]
async fn enforces_configured_limits() {
    let mut app =
        ForgeApp::from_config(config("[server]\nbody_limit = 4\nrequest_timeout = 1\n")).unwrap();
    app.post("/echo", |body: String| async move { body });
    app.get("/slow", || async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        "late"
    });
    let service = app.into_service();

    let request = Request::builder()
        .method(Method::POST)
        .uri("/echo")
        .body(Body::from("too long"))
        .unwrap();
    assert_eq!(
        send(&service, request).await.status,
        StatusCode::PAYLOAD_TOO_LARGE
    );

    let response = call(&service, Method::GET, "/slow").await;
    assert_eq!(response.status, StatusCode::REQUEST_TIMEOUT);
}

#[test]
fn refuses_to_start_without_the_configured_certificate() {
    let settings = "[server.tls]\ncert = \"missing.pem\"\nkey = \"missing.key\"\n";
    let error = ForgeApp::from_config(config(settings)).unwrap_err();
    // Plain HTTP instead would be a silent downgrade.
    assert!(error.to_string().contains("server.tls"), "{error}");
}
