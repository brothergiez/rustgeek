//! Request extraction, error rendering and kernel safeguards, exercised without TCP.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::{call, post_json, send};
use rustgeek::prelude::*;

#[derive(Debug, Serialize, Deserialize)]
struct NewUser {
    name: String,
    email: String,
}

async fn create_user(Json(user): Json<NewUser>) -> (StatusCode, Json<NewUser>) {
    (StatusCode::CREATED, Json(user))
}

fn user_app() -> ForgeService {
    let mut app = ForgeApp::new();
    app.post("/users", create_user);
    app.body_limit(64);
    app.into_service()
}

#[tokio::test]
async fn decodes_json_bodies() {
    let response = post_json(&user_app(), "/users", r#"{"name":"Ana","email":"a@b.c"}"#).await;
    assert_eq!(response.status, StatusCode::CREATED);
    assert_eq!(response.json(), json!({ "name": "Ana", "email": "a@b.c" }));
}

#[tokio::test]
async fn rejects_malformed_json_with_400() {
    let response = post_json(&user_app(), "/users", r#"{"name":"#).await;
    assert_eq!(response.status, StatusCode::BAD_REQUEST);
    assert_eq!(response.json()["code"], "INVALID_JSON");
}

#[tokio::test]
async fn rejects_mismatched_json_with_422() {
    let response = post_json(&user_app(), "/users", r#"{"name":"Ana"}"#).await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(response.json()["code"], "VALIDATION_ERROR");
}

#[tokio::test]
async fn rejects_non_json_content_type_with_415() {
    let request = Request::builder()
        .method(Method::POST)
        .uri("/users")
        .header("content-type", "text/plain")
        .body(Body::from(r#"{"name":"Ana","email":"a@b.c"}"#))
        .unwrap();
    let response = send(&user_app(), request).await;
    assert_eq!(response.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[tokio::test]
async fn enforces_body_limit_with_413() {
    let body = r#"{"name":"a very long name that will not fit","email":"long@example.com"}"#;
    let response = post_json(&user_app(), "/users", body).await;
    assert_eq!(response.status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn extracts_query_parameters() {
    #[derive(Deserialize)]
    struct Paging {
        page: Option<u32>,
        per_page: Option<u32>,
    }

    let mut app = ForgeApp::new();
    app.get("/items", |Query(p): Query<Paging>| async move {
        format!("{}/{}", p.page.unwrap_or(1), p.per_page.unwrap_or(20))
    });
    let service = app.into_service();

    assert_eq!(call(&service, Method::GET, "/items").await.text(), "1/20");
    assert_eq!(
        call(&service, Method::GET, "/items?page=3&per_page=5")
            .await
            .text(),
        "3/5"
    );
    let invalid = call(&service, Method::GET, "/items?page=x").await;
    assert_eq!(invalid.status, StatusCode::BAD_REQUEST);
    assert_eq!(invalid.json()["code"], "INVALID_QUERY");
}

#[tokio::test]
async fn shares_application_state() {
    struct Counter(AtomicUsize);

    let mut app = ForgeApp::new();
    app.state(Counter(AtomicUsize::new(0)));
    app.post("/hits", |State(counter): State<Counter>| async move {
        (counter.0.fetch_add(1, Ordering::SeqCst) + 1).to_string()
    });
    let service = app.into_service();

    assert_eq!(call(&service, Method::POST, "/hits").await.text(), "1");
    assert_eq!(call(&service, Method::POST, "/hits").await.text(), "2");
}

#[tokio::test]
async fn missing_state_is_a_sanitized_server_error() {
    let mut app = ForgeApp::new();
    app.get("/", |State(_): State<String>| async { "unreachable" });
    let response = call(&app.into_service(), Method::GET, "/").await;

    assert_eq!(response.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(response.json()["message"], "Internal Server Error");
}

#[tokio::test]
async fn handler_errors_render_consistently() {
    let mut app = ForgeApp::new();
    app.get("/users/:id", |Path(id): Path<u64>| async move {
        if id == 1 {
            Ok(Json(json!({ "id": 1 })))
        } else {
            Err(ForgeError::not_found(format!("User {id} not found")))
        }
    });
    let service = app.into_service();

    assert_eq!(
        call(&service, Method::GET, "/users/1").await.status,
        StatusCode::OK
    );
    let missing = call(&service, Method::GET, "/users/2").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.json()["message"], "User 2 not found");
}

#[tokio::test]
async fn panics_become_500_responses() {
    let mut app = ForgeApp::new();
    app.get("/boom", || async {
        if true {
            panic!("secret internal detail");
        }
        "unreachable"
    });
    let response = call(&app.into_service(), Method::GET, "/boom").await;

    assert_eq!(response.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!response.text().contains("secret"));
}

#[tokio::test]
async fn slow_handlers_time_out() {
    let mut app = ForgeApp::new();
    app.request_timeout(Some(Duration::from_millis(20)));
    app.get("/slow", || async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        "done"
    });
    let response = call(&app.into_service(), Method::GET, "/slow").await;

    assert_eq!(response.status, StatusCode::REQUEST_TIMEOUT);
    assert_eq!(response.json()["code"], "REQUEST_TIMEOUT");
}

#[tokio::test]
async fn global_middleware_sees_timeouts_and_panics() {
    let mut app = ForgeApp::new();
    app.request_timeout(Some(Duration::from_millis(20)));
    app.middleware(from_fn(|ctx: RequestContext, next: Next| async move {
        let mut response = next.run(ctx).await;
        response
            .headers_mut()
            .insert("x-seen", rustgeek::HeaderValue::from_static("yes"));
        response
    }));
    app.get("/slow", || async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        "done"
    });
    app.get("/boom", || async {
        if true {
            panic!("boom");
        }
        "unreachable"
    });
    let service = app.into_service();

    for (path, status) in [
        ("/slow", StatusCode::REQUEST_TIMEOUT),
        ("/boom", StatusCode::INTERNAL_SERVER_ERROR),
    ] {
        let response = call(&service, Method::GET, path).await;
        assert_eq!(response.status, status);
        assert_eq!(response.header("x-seen"), Some("yes"), "{path}");
    }
}

#[tokio::test]
async fn supports_custom_extractors_and_response_types() {
    struct ApiKey(String);

    impl FromContext for ApiKey {
        async fn from_context(ctx: &mut RequestContext) -> ForgeResult<Self> {
            ctx.header("x-api-key")
                .map(|key| ApiKey(key.to_owned()))
                .ok_or_else(|| ForgeError::unauthorized("Missing API key"))
        }
    }

    let mut app = ForgeApp::new();
    app.get("/secure", |ApiKey(key): ApiKey| async move {
        Html(format!("<p>{}</p>", key.len()))
    });
    let service = app.into_service();

    let unauthorized = call(&service, Method::GET, "/secure").await;
    assert_eq!(unauthorized.status, StatusCode::UNAUTHORIZED);

    let request = Request::builder()
        .uri("/secure")
        .header("x-api-key", "abc")
        .body(Body::empty())
        .unwrap();
    let response = send(&service, request).await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(
        response.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(response.text(), "<p>3</p>");
}

#[tokio::test]
async fn exposes_matched_route_in_context() {
    struct Route;

    impl FromContext for Route {
        async fn from_context(ctx: &mut RequestContext) -> ForgeResult<Self> {
            assert_eq!(ctx.route(), Some("/users/:id"));
            assert_eq!(ctx.param("id"), Some("9"));
            Ok(Route)
        }
    }

    let mut app = ForgeApp::new();
    app.get("/users/:id", |_: Route| async { "ok" });
    let response = call(&app.into_service(), Method::GET, "/users/9").await;
    assert_eq!(response.status, StatusCode::OK);
}
