//! Routing behaviour of a full ForgeApi application, exercised without TCP.

mod common;

use common::{call, send};
use forgeapi::prelude::*;

#[derive(Serialize)]
struct HelloResponse {
    message: String,
}

async fn health() -> &'static str {
    "ForgeApi is running"
}

async fn hello(Path(name): Path<String>) -> ForgeResult<Json<HelloResponse>> {
    Ok(Json(HelloResponse {
        message: format!("Hello, {}!", name),
    }))
}

#[tokio::test]
async fn initial_milestone_endpoints() {
    let mut app = ForgeApp::new();
    app.get("/health", health);
    app.get("/hello/:name", hello);
    let service = app.into_service();

    let response = call(&service, Method::GET, "/health").await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.text(), "ForgeApi is running");

    let response = call(&service, Method::GET, "/hello/sugianto").await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.header("content-type"), Some("application/json"));
    assert_eq!(response.json(), json!({ "message": "Hello, sugianto!" }));
}

#[tokio::test]
async fn supports_every_http_method() {
    let mut app = ForgeApp::new();
    app.get("/resource", || async { "get" });
    app.post("/resource", || async { "post" });
    app.put("/resource", || async { "put" });
    app.patch("/resource", || async { "patch" });
    app.delete("/resource", || async { "delete" });
    app.options("/resource", || async { "options" });
    let service = app.into_service();

    for (method, expected) in [
        (Method::GET, "get"),
        (Method::POST, "post"),
        (Method::PUT, "put"),
        (Method::PATCH, "patch"),
        (Method::DELETE, "delete"),
        (Method::OPTIONS, "options"),
    ] {
        let response = call(&service, method.clone(), "/resource").await;
        assert_eq!(response.status, StatusCode::OK, "{method}");
        assert_eq!(response.text(), expected, "{method}");
    }

    let head = call(&service, Method::HEAD, "/resource").await;
    assert_eq!(head.status, StatusCode::OK);
}

#[tokio::test]
async fn unknown_routes_return_json_404() {
    let service = ForgeApp::new().into_service();
    let response = call(&service, Method::GET, "/missing").await;

    assert_eq!(response.status, StatusCode::NOT_FOUND);
    assert_eq!(
        response.json(),
        json!({
            "status": 404,
            "code": "NOT_FOUND",
            "message": "No route matches GET /missing"
        })
    );
}

#[tokio::test]
async fn wrong_methods_return_405_with_allow_header() {
    let mut app = ForgeApp::new();
    app.get("/users", || async { "list" });
    app.post("/users", || async { "create" });
    let service = app.into_service();

    let response = call(&service, Method::DELETE, "/users").await;
    assert_eq!(response.status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(response.header("allow"), Some("GET, POST, HEAD"));
    assert_eq!(response.json()["code"], "METHOD_NOT_ALLOWED");
}

#[tokio::test]
async fn answers_options_automatically() {
    let mut app = ForgeApp::new();
    app.get("/users", || async { "list" });
    let service = app.into_service();

    let response = call(&service, Method::OPTIONS, "/users").await;
    assert_eq!(response.status, StatusCode::NO_CONTENT);
    assert_eq!(response.header("allow"), Some("GET, HEAD, OPTIONS"));
}

#[tokio::test]
async fn static_routes_win_over_dynamic_routes() {
    let mut app = ForgeApp::new();
    app.get("/users/:id", |Path(id): Path<String>| async move {
        format!("user {id}")
    });
    app.get("/users/me", || async { "current user" });
    app.get("/files/*path", |Path(path): Path<String>| async move {
        format!("file {path}")
    });
    let service = app.into_service();

    assert_eq!(
        call(&service, Method::GET, "/users/me").await.text(),
        "current user"
    );
    assert_eq!(
        call(&service, Method::GET, "/users/7").await.text(),
        "user 7"
    );
    assert_eq!(
        call(&service, Method::GET, "/files/docs/a%20b.txt")
            .await
            .text(),
        "file docs/a b.txt"
    );
}

#[tokio::test]
async fn path_extraction_shapes() {
    #[derive(Deserialize)]
    struct PostPath {
        user: String,
        post: u32,
    }

    let mut app = ForgeApp::new();
    app.get(
        "/tuple/:user/:post",
        |Path((user, post)): Path<(String, u32)>| async move { format!("{user}:{post}") },
    );
    app.get(
        "/struct/:user/:post",
        |Path(p): Path<PostPath>| async move { format!("{}:{}", p.user, p.post) },
    );
    app.get(
        "/typed/:id",
        |Path(id): Path<u64>| async move { id.to_string() },
    );
    let service = app.into_service();

    assert_eq!(
        call(&service, Method::GET, "/tuple/ana/3").await.text(),
        "ana:3"
    );
    assert_eq!(
        call(&service, Method::GET, "/struct/ana/3").await.text(),
        "ana:3"
    );

    let invalid = call(&service, Method::GET, "/typed/abc").await;
    assert_eq!(invalid.status, StatusCode::BAD_REQUEST);
    assert_eq!(invalid.json()["code"], "INVALID_PATH_PARAMETER");
}

#[tokio::test]
async fn route_constraints_filter_matches() {
    let mut app = ForgeApp::new();
    app.get("/orders/:id<uint>", |Path(id): Path<u64>| async move {
        format!("order {id}")
    });
    let service = app.into_service();

    assert_eq!(
        call(&service, Method::GET, "/orders/12").await.text(),
        "order 12"
    );
    assert_eq!(
        call(&service, Method::GET, "/orders/abc").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn named_routes_generate_urls() {
    let mut app = ForgeApp::new();
    app.get("/users/:id", || async { "user" })
        .name("users.show");

    assert_eq!(
        app.url_for("users.show", &[("id", "42")]).unwrap(),
        "/users/42"
    );
    let routes: Vec<_> = app
        .routes()
        .map(|r| (r.method().as_str(), r.pattern()))
        .collect();
    assert_eq!(routes, vec![("GET", "/users/:id")]);
}

#[tokio::test]
#[should_panic(expected = "is already registered")]
async fn duplicate_routes_panic_at_registration() {
    let mut app = ForgeApp::new();
    app.get("/users", || async { "a" });
    app.get("/users", || async { "b" });
}

#[tokio::test]
async fn fallback_handles_unmatched_requests() {
    let mut app = ForgeApp::new();
    app.fallback(|uri: Uri| async move {
        (StatusCode::NOT_FOUND, format!("nothing at {}", uri.path()))
    });
    let service = app.into_service();

    let request = Request::builder().uri("/nope").body(Body::empty()).unwrap();
    let response = send(&service, request).await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
    assert_eq!(response.text(), "nothing at /nope");
}

#[tokio::test]
async fn paths_cannot_sidestep_checks_on_them() {
    let mut app = ForgeApp::new();
    app.middleware(from_fn(|ctx: RequestContext, next: Next| async move {
        if ctx.path().starts_with("/admin") {
            return StatusCode::FORBIDDEN.into_response();
        }
        next.run(ctx).await
    }));
    app.get("/admin/users", || async { "secret" });
    app.get("/users/me", || async { "static" });
    app.get("/users/:id", || async { "param" });
    let service = app.into_service();

    for path in ["//admin/users", "/%61dmin/users", "/admin//users/"] {
        let response = call(&service, Method::GET, path).await;
        assert_eq!(response.status, StatusCode::FORBIDDEN, "{path}");
    }
    let response = call(&service, Method::GET, "/users/%6De").await;
    assert_eq!(response.text(), "static");
    let response = call(&service, Method::GET, "/users/../admin/users").await;
    assert_eq!(response.status, StatusCode::BAD_REQUEST);
    assert_eq!(response.json()["code"], "INVALID_PATH");
}
