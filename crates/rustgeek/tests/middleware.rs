//! Global and route-level middleware behaviour.

mod common;

use std::sync::{Arc, Mutex};

use common::call;
use rustgeek::prelude::*;
use rustgeek::{ErrorInfo, HeaderValue, MatchedRoute};

type Log = Arc<Mutex<Vec<String>>>;

fn recorder(log: &Log, name: &'static str) -> impl Middleware {
    let log = log.clone();
    from_fn(move |ctx, next: Next| {
        let log = log.clone();
        async move {
            log.lock().unwrap().push(format!("> {name}"));
            let response = next.run(ctx).await;
            log.lock().unwrap().push(format!("< {name}"));
            response
        }
    })
}

#[tokio::test]
async fn global_and_route_middleware_run_in_deterministic_order() {
    let log: Log = Arc::default();
    let handler_log = log.clone();

    let mut app = ForgeApp::new();
    app.middleware(recorder(&log, "global-1"));
    app.middleware(recorder(&log, "global-2"));
    app.get("/", move || {
        let log = handler_log.clone();
        async move {
            log.lock().unwrap().push("handler".into());
            "ok"
        }
    })
    .middleware(recorder(&log, "route-1"))
    .middleware(recorder(&log, "route-2"));

    let response = call(&app.into_service(), Method::GET, "/").await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(
        *log.lock().unwrap(),
        [
            "> global-1",
            "> global-2",
            "> route-1",
            "> route-2",
            "handler",
            "< route-2",
            "< route-1",
            "< global-2",
            "< global-1",
        ]
    );
}

#[tokio::test]
async fn global_middleware_sees_unmatched_requests() {
    let log: Log = Arc::default();
    let mut app = ForgeApp::new();
    app.middleware(recorder(&log, "global"));
    app.get("/known", || async { "ok" })
        .middleware(recorder(&log, "route"));

    let response = call(&app.into_service(), Method::GET, "/unknown").await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
    assert_eq!(*log.lock().unwrap(), ["> global", "< global"]);
}

#[tokio::test]
async fn middleware_can_short_circuit_and_modify_responses() {
    let mut app = ForgeApp::new();
    app.middleware(from_fn(|ctx: RequestContext, next: Next| async move {
        if ctx.header("authorization").is_none() {
            return Err(ForgeError::unauthorized("Missing credentials"));
        }
        let mut response = next.run(ctx).await;
        response
            .headers_mut()
            .insert("x-checked", HeaderValue::from_static("yes"));
        Ok(response)
    }));
    app.get("/", || async { "secret" });
    let service = app.into_service();

    let denied = call(&service, Method::GET, "/").await;
    assert_eq!(denied.status, StatusCode::UNAUTHORIZED);

    let request = Request::builder()
        .uri("/")
        .header("authorization", "Bearer token")
        .body(Body::empty())
        .unwrap();
    let allowed = common::send(&service, request).await;
    assert_eq!(allowed.text(), "secret");
    assert_eq!(allowed.header("x-checked"), Some("yes"));
}

#[tokio::test]
async fn middleware_can_intercept_errors_and_read_the_matched_route() {
    let seen: Arc<Mutex<Option<(String, String)>>> = Arc::default();
    let observed = seen.clone();

    let mut app = ForgeApp::new();
    app.middleware(from_fn(move |ctx, next: Next| {
        let observed = observed.clone();
        async move {
            let response = next.run(ctx).await;
            let route = response.extensions().get::<MatchedRoute>().cloned();
            let error = response.extensions().get::<ErrorInfo>().cloned();
            if let (Some(route), Some(error)) = (route, error) {
                *observed.lock().unwrap() = Some((route.as_str().to_owned(), error.code));
            }
            response
        }
    }));
    app.get("/users/:id", |Path(id): Path<u64>| async move {
        Err::<&str, _>(ForgeError::not_found(format!("User {id} not found")))
    });

    let response = call(&app.into_service(), Method::GET, "/users/5").await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
    assert_eq!(
        *seen.lock().unwrap(),
        Some(("/users/:id".to_owned(), "NOT_FOUND".to_owned()))
    );
}

#[tokio::test]
async fn middleware_can_pass_data_to_handlers() {
    #[derive(Clone)]
    struct CurrentUser(&'static str);

    let mut app = ForgeApp::new();
    app.middleware(from_fn(|mut ctx: RequestContext, next: Next| async move {
        ctx.extensions_mut().insert(CurrentUser("ana"));
        next.run(ctx).await
    }));
    app.get(
        "/me",
        |Extension(user): Extension<CurrentUser>| async move { user.0 },
    );

    assert_eq!(
        call(&app.into_service(), Method::GET, "/me").await.text(),
        "ana"
    );
}

#[tokio::test]
async fn panics_in_middleware_are_contained() {
    let mut app = ForgeApp::new();
    app.middleware(from_fn(|_ctx: RequestContext, _next: Next| async move {
        if true {
            panic!("middleware bug");
        }
        "unreachable"
    }));
    app.get("/", || async { "ok" });

    let response = call(&app.into_service(), Method::GET, "/").await;
    assert_eq!(response.status, StatusCode::INTERNAL_SERVER_ERROR);
}
