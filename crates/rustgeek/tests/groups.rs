//! Route groups: prefixes, nesting and group middleware.

mod common;

use std::sync::{Arc, Mutex};

use common::call;
use rustgeek::prelude::*;

type Log = Arc<Mutex<Vec<String>>>;

fn recorder(log: &Log, name: &'static str) -> impl Middleware {
    let log = log.clone();
    from_fn(move |ctx, next: Next| {
        let log = log.clone();
        async move {
            log.lock().unwrap().push(name.to_owned());
            next.run(ctx).await
        }
    })
}

#[tokio::test]
async fn groups_prefix_routes() {
    let mut app = ForgeApp::new();
    app.group("/api/v1", |api| {
        api.get("/", || async { "index" });
        api.get("/users/:id", |Path(id): Path<u32>| async move {
            format!("user {id}")
        });
        api.group("admin", |admin| {
            admin.post("/reports", || async { "report" });
        });
    });

    let patterns: Vec<_> = app.routes().map(|r| r.pattern().to_owned()).collect();
    assert_eq!(
        patterns,
        ["/api/v1", "/api/v1/users/:id", "/api/v1/admin/reports"]
    );

    let service = app.into_service();
    assert_eq!(call(&service, Method::GET, "/api/v1").await.text(), "index");
    assert_eq!(
        call(&service, Method::GET, "/api/v1/users/3").await.text(),
        "user 3"
    );
    assert_eq!(
        call(&service, Method::POST, "/api/v1/admin/reports")
            .await
            .text(),
        "report"
    );
}

#[tokio::test]
async fn group_middleware_order_is_global_outer_inner_route() {
    let log: Log = Arc::default();
    let mut app = ForgeApp::new();
    app.middleware(recorder(&log, "global"));
    app.group("/api", |api| {
        api.group("/admin", |admin| {
            admin
                .get("/stats", || async { "stats" })
                .middleware(recorder(&log, "route"));
            admin.middleware(recorder(&log, "inner"));
        });
        // Added after the nested group: still applies, and still runs first.
        api.middleware(recorder(&log, "outer"));
    });

    let response = call(&app.into_service(), Method::GET, "/api/admin/stats").await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(*log.lock().unwrap(), ["global", "outer", "inner", "route"]);
}

#[tokio::test]
async fn group_middleware_does_not_leak_outside_the_group() {
    let log: Log = Arc::default();
    let mut app = ForgeApp::new();
    app.group("/admin", |admin| {
        admin.middleware(recorder(&log, "admin"));
        admin.get("/dashboard", || async { "dashboard" });
    });
    app.get("/public", || async { "public" });
    let service = app.into_service();

    call(&service, Method::GET, "/public").await;
    assert!(log.lock().unwrap().is_empty());

    call(&service, Method::GET, "/admin/dashboard").await;
    assert_eq!(*log.lock().unwrap(), ["admin"]);
}

#[tokio::test]
async fn groups_can_guard_routes() {
    let mut app = ForgeApp::new();
    app.group("/admin", |admin| {
        admin.middleware(from_fn(|ctx: RequestContext, next: Next| async move {
            match ctx.header("x-role") {
                Some("admin") => Ok(next.run(ctx).await),
                _ => Err(ForgeError::forbidden("Administrators only")),
            }
        }));
        admin.delete("/users/:id", || async { StatusCode::NO_CONTENT });
    });
    let service = app.into_service();

    let denied = call(&service, Method::DELETE, "/admin/users/1").await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    assert_eq!(denied.json()["code"], "FORBIDDEN");

    let request = Request::builder()
        .method(Method::DELETE)
        .uri("/admin/users/1")
        .header("x-role", "admin")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        common::send(&service, request).await.status,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn named_routes_inside_groups_use_full_paths() {
    let mut app = ForgeApp::new();
    app.group("/api", |api| {
        api.get("/users/:id", || async { "user" })
            .name("api.users.show");
    });
    assert_eq!(
        app.url_for("api.users.show", &[("id", "9")]).unwrap(),
        "/api/users/9"
    );
}
