//! Authentication and guards in a middleware pipeline.

use std::sync::Arc;

use rustgeek_auth::{Authenticate, Claims, Identity, Jwt, Rbac, Require};
use rustgeek_context::RequestContext;
use rustgeek_controller::FromContext;
use rustgeek_core::{Body, BoxFuture, IntoResponse, Request, Response, StatusCode, header};
use rustgeek_middleware::{BoxMiddleware, Endpoint, Pipeline};

fn jwt() -> Jwt {
    Jwt::hs256("0123456789abcdef0123456789abcdef").unwrap()
}

/// Echoes the authenticated subject, or `anonymous`.
fn endpoint() -> Arc<dyn Endpoint> {
    Arc::new(|mut ctx: RequestContext| -> BoxFuture<'static, Response> {
        Box::pin(async move {
            Option::<Identity>::from_context(&mut ctx)
                .await
                .unwrap()
                .map_or_else(|| "anonymous".to_owned(), |user| user.subject().to_owned())
                .into_response()
        })
    })
}

async fn send(chain: Vec<BoxMiddleware>, authorization: Option<&str>) -> Response {
    let mut request = Request::builder();
    if let Some(value) = authorization {
        request = request.header(header::AUTHORIZATION, value);
    }
    let ctx = RequestContext::from_request(request.body(Body::empty()).unwrap());
    Pipeline::new(chain, endpoint()).call(ctx).await
}

fn bearer(claims: Claims) -> String {
    format!("Bearer {}", jwt().sign(claims).unwrap())
}

async fn text(response: Response) -> String {
    let bytes = response.into_body().collect_limited(1024).await.unwrap();
    String::from_utf8(bytes.into()).unwrap()
}

#[tokio::test]
async fn requires_a_valid_token() {
    let auth = || vec![Arc::new(Authenticate::new(jwt())) as BoxMiddleware];

    let response = send(auth(), Some(&bearer(Claims::new("ana")))).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(text(response).await, "ana");

    for missing in [None, Some("Basic YW5hOnB3"), Some("Bearer ")] {
        let response = send(auth(), missing).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(response.headers()[header::WWW_AUTHENTICATE], "Bearer");
    }

    let response = send(auth(), Some("bearer forged.token.here")).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        response.headers()[header::WWW_AUTHENTICATE],
        "Bearer error=\"invalid_token\""
    );
    assert!(text(response).await.contains("INVALID_TOKEN"));
}

#[tokio::test]
async fn optional_authentication_still_rejects_bad_tokens() {
    let auth = || vec![Arc::new(Authenticate::new(jwt()).optional()) as BoxMiddleware];

    assert_eq!(text(send(auth(), None).await).await, "anonymous");
    let response = send(auth(), Some("Bearer nope")).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn guards_check_roles_permissions_and_policies() {
    let guarded = |guard: Require| {
        vec![
            Arc::new(Authenticate::new(jwt()).optional()) as BoxMiddleware,
            Arc::new(guard) as BoxMiddleware,
        ]
    };
    let editor = bearer(Claims::new("ed").role("editor").permission("posts:*"));

    for (guard, expected) in [
        (Require::authenticated(), StatusCode::OK),
        (Require::role("editor"), StatusCode::OK),
        (Require::any_role(["admin", "editor"]), StatusCode::OK),
        (Require::role("admin"), StatusCode::FORBIDDEN),
        (Require::permission("posts:write"), StatusCode::OK),
        (
            Require::all_permissions(["posts:write", "users:write"]),
            StatusCode::FORBIDDEN,
        ),
        (
            Require::policy(|user, _| user.subject() == "ed"),
            StatusCode::OK,
        ),
    ] {
        let response = send(guarded(guard), Some(&editor)).await;
        assert_eq!(response.status(), expected);
    }

    let response = send(guarded(Require::authenticated()), None).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn roles_grant_permissions_through_rbac() {
    let rbac = Rbac::new()
        .role("viewer", ["posts:read"])
        .inherits("editor", "viewer");
    let chain = vec![
        Arc::new(Authenticate::new(jwt()).rbac(rbac)) as BoxMiddleware,
        Arc::new(Require::permission("posts:read")) as BoxMiddleware,
        Arc::new(Require::role("viewer")) as BoxMiddleware,
    ];

    let response = send(chain, Some(&bearer(Claims::new("ed").role("editor")))).await;
    assert_eq!(response.status(), StatusCode::OK);
}
