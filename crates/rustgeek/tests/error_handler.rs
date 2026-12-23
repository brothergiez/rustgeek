//! The application-wide error handler.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::{call, post_json};
use rustgeek::middleware::RequestIdMiddleware;
use rustgeek::prelude::*;
use rustgeek::serde_json::Value;

#[derive(Deserialize)]
struct Signup {
    email: String,
}

impl Validate for Signup {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut v = Validator::new();
        v.field("email", &self.email).email();
        v.finish()
    }
}

fn envelope(error: ErrorResponse) -> Response {
    let body = json!({
        "success": false,
        "error": {
            "code": error.code(),
            "message": error.message(),
            "details": error.details(),
            "path": error.path(),
            "route": error.route(),
            "request_id": error.request_id(),
        },
    });
    error.render(Json(body))
}

fn app() -> ForgeApp {
    let mut app = ForgeApp::new();
    app.middleware(RequestIdMiddleware::new());
    app.error_handler(envelope);
    app.get("/ok", || async { "fine" });
    app.get("/users/:id", |Path(id): Path<u64>| async move {
        Err::<String, _>(ForgeError::not_found(format!("User {id} does not exist")))
    });
    app.post(
        "/signup",
        |Valid(Json(signup)): Valid<Json<Signup>>| async move { signup.email },
    );
    app.get("/crash", || async {
        Err::<String, _>(ForgeError::internal("connection string postgres://secret"))
    });
    app.get("/panic", || async {
        panic!("boom");
        #[allow(unreachable_code)]
        "never"
    });
    app
}

fn error(body: &Value) -> &Value {
    &body["error"]
}

#[tokio::test]
async fn renders_handler_errors() {
    let response = call(&app().into_service(), Method::GET, "/users/7").await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
    assert_eq!(response.header("content-type"), Some("application/json"));

    let request_id = response.header("x-request-id").unwrap().to_owned();
    let body = response.json();
    assert_eq!(body["success"], false);
    assert_eq!(error(&body)["code"], "NOT_FOUND");
    assert_eq!(error(&body)["message"], "User 7 does not exist");
    assert_eq!(error(&body)["path"], "/users/7");
    assert_eq!(error(&body)["route"], "/users/:id");
    assert_eq!(error(&body)["request_id"], request_id.as_str());
}

#[tokio::test]
async fn exposes_validation_details() {
    let response = post_json(&app().into_service(), "/signup", r#"{"email":"nope"}"#).await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        error(&response.json())["details"],
        json!({ "email": ["Invalid email format"] })
    );
}

#[tokio::test]
async fn handles_framework_errors() {
    let service = app().into_service();

    let response = call(&service, Method::GET, "/missing").await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
    assert_eq!(error(&response.json())["route"], Value::Null);

    let response = call(&service, Method::DELETE, "/ok").await;
    assert_eq!(response.status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(response.header("allow"), Some("GET, HEAD"));
    assert_eq!(error(&response.json())["code"], "METHOD_NOT_ALLOWED");
}

#[tokio::test]
async fn hides_server_error_messages() {
    let service = app().into_service();

    for path in ["/crash", "/panic"] {
        let response = call(&service, Method::GET, path).await;
        assert_eq!(response.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(error(&response.json())["message"], "Internal Server Error");
        assert!(!response.text().contains("secret"));
    }
}

#[tokio::test]
async fn handles_timeouts_and_middleware_errors() {
    let mut app = ForgeApp::new();
    app.request_timeout(Some(Duration::from_millis(20)));
    app.error_handler(envelope);
    app.middleware(from_fn(|ctx: RequestContext, next: Next| async move {
        if ctx.headers().contains_key("x-blocked") {
            return ForgeError::forbidden("Blocked").into_response();
        }
        next.run(ctx).await
    }));
    app.get("/slow", || async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        "late"
    });
    let service = app.into_service();

    let response = call(&service, Method::GET, "/slow").await;
    assert_eq!(response.status, StatusCode::REQUEST_TIMEOUT);
    assert_eq!(error(&response.json())["code"], "REQUEST_TIMEOUT");

    let request = Request::builder()
        .uri("/slow")
        .header("x-blocked", "1")
        .body(Body::empty())
        .unwrap();
    let response = common::send(&service, request).await;
    assert_eq!(response.status, StatusCode::FORBIDDEN);
    assert_eq!(error(&response.json())["message"], "Blocked");
}

#[tokio::test]
async fn leaves_successful_responses_untouched() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();

    let mut app = ForgeApp::new();
    app.error_handler(move |error: ErrorResponse| {
        counter.fetch_add(1, Ordering::SeqCst);
        error
    });
    app.get("/ok", || async { "fine" });
    let service = app.into_service();

    let response = call(&service, Method::GET, "/ok").await;
    assert_eq!(response.text(), "fine");
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    let response = call(&service, Method::GET, "/missing").await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
    assert_eq!(response.json()["code"], "NOT_FOUND");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn can_replace_the_whole_response() {
    let mut app = ForgeApp::new();
    app.error_handler(|error: ErrorResponse| {
        (
            StatusCode::BAD_GATEWAY,
            format!("{} {}", error.status().as_u16(), error.code()),
        )
    });
    let response = call(&app.into_service(), Method::GET, "/missing").await;
    assert_eq!(response.status, StatusCode::BAD_GATEWAY);
    assert_eq!(response.text(), "404 NOT_FOUND");
}
