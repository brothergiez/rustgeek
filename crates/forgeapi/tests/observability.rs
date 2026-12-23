//! Metrics and health endpoints of an application.

mod common;

use std::time::Duration;

use common::call;
use forgeapi::health::Health;
use forgeapi::middleware::Metrics;
use forgeapi::prelude::*;
use forgeapi::serde_json::json;

fn service(health: Health) -> ForgeService {
    let mut app = ForgeApp::new();
    app.metrics(Metrics::new());
    app.health(health);
    app.get(
        "/users/:id",
        |Path(id): Path<u32>| async move { id.to_string() },
    );
    app.into_service()
}

#[tokio::test]
async fn serves_request_metrics() {
    let service = service(Health::new());
    call(&service, Method::GET, "/users/1").await;
    call(&service, Method::GET, "/users/2").await;
    call(&service, Method::GET, "/nowhere/3").await;
    call(&service, Method::GET, "/users/x").await;

    let response = call(&service, Method::GET, "/metrics").await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(
        response.header("content-type"),
        Some("text/plain; version=0.0.4; charset=utf-8")
    );
    let text = response.text();
    for line in [
        r#"http_requests_total{method="GET",route="/users/:id",status="200"} 2"#,
        r#"http_requests_total{method="GET",route="/users/:id",status="400"} 1"#,
        r#"http_requests_total{method="GET",route="unmatched",status="404"} 1"#,
        r#"http_errors_total{code="NOT_FOUND"} 1"#,
        "http_requests_in_flight 1",
    ] {
        assert!(text.contains(line), "missing {line}\n{text}");
    }
}

#[tokio::test]
async fn is_healthy_without_checks() {
    let service = service(Health::new());
    for path in ["/health", "/health/live", "/health/ready"] {
        let response = call(&service, Method::GET, path).await;
        assert_eq!(response.status, StatusCode::OK, "{path}");
        assert_eq!(response.json(), json!({ "status": "up" }));
        assert_eq!(response.header("cache-control"), Some("no-store"));
    }
}

#[tokio::test]
async fn reports_failing_checks_without_their_errors() {
    let health = Health::new()
        .timeout(Duration::from_millis(50))
        .check("good", || async { Ok::<_, String>(()) })
        .check("bad", || async { Err("password=hunter2") })
        .check("slow", std::future::pending::<Result<(), String>>)
        .check("broken", || async {
            if true {
                panic!("boom");
            }
            Ok::<_, String>(())
        });
    let service = service(health);

    for path in ["/health", "/health/ready"] {
        let response = call(&service, Method::GET, path).await;
        assert_eq!(response.status, StatusCode::SERVICE_UNAVAILABLE, "{path}");
        assert_eq!(
            response.json(),
            json!({
                "status": "down",
                "checks": { "bad": "down", "broken": "down", "good": "up", "slow": "down" },
            })
        );
        assert!(!response.text().contains("hunter2"));
    }

    // Liveness does not depend on the checks.
    let live = call(&service, Method::GET, "/health/live").await;
    assert_eq!(live.status, StatusCode::OK);
}
