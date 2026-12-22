//! Built-in middleware running inside an application.

mod common;

use common::{call, send};
use forgeapi::middleware::{Logger, RequestIdMiddleware, SecurityHeaders};
use forgeapi::prelude::*;

fn service() -> ForgeService {
    let mut app = ForgeApp::new();
    app.middleware(RequestIdMiddleware::new())
        .middleware(Logger::new().skip_path("/health"))
        .middleware(SecurityHeaders::new());
    app.get("/id", |id: RequestId| async move { id.to_string() });
    app.get("/health", || async { "OK" });
    app.into_service()
}

#[tokio::test]
async fn assigns_request_ids_visible_to_handlers() {
    let response = call(&service(), Method::GET, "/id").await;
    let header = response.header("x-request-id").unwrap().to_owned();
    assert_eq!(response.text(), header);
    assert_eq!(header.len(), 36);
}

#[tokio::test]
async fn propagates_incoming_request_ids() {
    let request = Request::builder()
        .uri("/id")
        .header("x-request-id", "trace-123")
        .body(Body::empty())
        .unwrap();
    let response = send(&service(), request).await;
    assert_eq!(response.text(), "trace-123");
    assert_eq!(response.header("x-request-id"), Some("trace-123"));
}

#[tokio::test]
async fn secures_every_response_including_errors() {
    let service = service();
    for uri in ["/health", "/missing"] {
        let response = call(&service, Method::GET, uri).await;
        assert_eq!(response.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(response.header("x-frame-options"), Some("DENY"));
        assert!(response.header("x-request-id").is_some());
    }
}

#[tokio::test]
async fn request_id_extractor_requires_the_middleware() {
    let mut app = ForgeApp::new();
    app.get("/id", |id: RequestId| async move { id.to_string() });
    let response = call(&app.into_service(), Method::GET, "/id").await;
    assert_eq!(response.status, StatusCode::INTERNAL_SERVER_ERROR);
}
