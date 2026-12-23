use super::*;

fn router(routes: &[(Method, &'static str)]) -> Router<&'static str> {
    let mut router = Router::new();
    for (method, pattern) in routes {
        router.insert(method.clone(), pattern, *pattern).unwrap();
    }
    router
}

fn found<'a>(
    router: &'a Router<&'static str>,
    method: Method,
    path: &str,
) -> Match<'a, &'static str> {
    match router.lookup(&method, path) {
        Lookup::Found(found) => found,
        other => panic!("expected {method} {path} to match, got {other:?}"),
    }
}

#[test]
fn matches_static_routes() {
    let router = router(&[
        (Method::GET, "/"),
        (Method::GET, "/users"),
        (Method::GET, "/users/all"),
    ]);
    assert_eq!(*found(&router, Method::GET, "/").value, "/");
    assert_eq!(*found(&router, Method::GET, "/users").value, "/users");
    assert_eq!(*found(&router, Method::GET, "/users/").value, "/users");
    assert_eq!(
        *found(&router, Method::GET, "//users//all").value,
        "/users/all"
    );
    assert!(matches!(
        router.lookup(&Method::GET, "/nope"),
        Lookup::NotFound
    ));
}

#[test]
fn static_routes_take_precedence() {
    let router = router(&[
        (Method::GET, "/users/*rest"),
        (Method::GET, "/users/:id"),
        (Method::GET, "/users/me"),
    ]);
    assert_eq!(*found(&router, Method::GET, "/users/me").value, "/users/me");
    assert_eq!(
        *found(&router, Method::GET, "/users/42").value,
        "/users/:id"
    );
    assert_eq!(
        *found(&router, Method::GET, "/users/42/posts").value,
        "/users/*rest"
    );
}

#[test]
fn backtracks_when_a_static_branch_fails() {
    let router = router(&[
        (Method::GET, "/users/me/settings"),
        (Method::GET, "/users/:id/posts"),
    ]);
    let matched = found(&router, Method::GET, "/users/me/posts");
    assert_eq!(*matched.value, "/users/:id/posts");
    assert_eq!(matched.params.get("id"), Some("me"));
}

#[test]
fn captures_and_decodes_parameters() {
    let router = router(&[(Method::GET, "/users/:user/posts/:post")]);
    let matched = found(&router, Method::GET, "/users/j%C3%B6rg/posts/hello%20world");
    let params: Vec<_> = matched.params.iter().collect();
    assert_eq!(params, vec![("user", "jörg"), ("post", "hello world")]);
    assert_eq!(matched.route.pattern(), "/users/:user/posts/:post");
}

#[test]
fn constrained_parameters_are_tried_first() {
    let router = router(&[
        (Method::GET, "/items/:slug"),
        (Method::GET, "/items/:id<int>"),
    ]);
    assert_eq!(
        *found(&router, Method::GET, "/items/12").value,
        "/items/:id<int>"
    );
    assert_eq!(
        *found(&router, Method::GET, "/items/twelve").value,
        "/items/:slug"
    );
}

#[test]
fn wildcards_capture_the_remaining_path() {
    let router = router(&[(Method::GET, "/files/*path"), (Method::GET, "/assets/*")]);
    let matched = found(&router, Method::GET, "/files/a/b%20c/d.txt");
    assert_eq!(matched.params.get("path"), Some("a/b c/d.txt"));
    assert_eq!(
        found(&router, Method::GET, "/assets/x")
            .params
            .get("wildcard"),
        Some("x")
    );
    assert!(matches!(
        router.lookup(&Method::GET, "/files"),
        Lookup::NotFound
    ));
}

#[test]
fn reports_method_not_allowed() {
    let router = router(&[(Method::GET, "/users"), (Method::POST, "/users")]);
    match router.lookup(&Method::DELETE, "/users") {
        Lookup::MethodNotAllowed { allowed } => {
            assert_eq!(allowed, vec![Method::GET, Method::POST, Method::HEAD]);
        }
        other => panic!("expected 405, got {other:?}"),
    }
}

#[test]
fn prefers_a_route_matching_the_method() {
    let router = router(&[(Method::POST, "/users/new"), (Method::GET, "/users/:id")]);
    assert_eq!(
        *found(&router, Method::GET, "/users/new").value,
        "/users/:id"
    );
    assert_eq!(
        *found(&router, Method::POST, "/users/new").value,
        "/users/new"
    );
}

#[test]
fn head_falls_back_to_get() {
    let router = router(&[(Method::GET, "/health")]);
    assert_eq!(*found(&router, Method::HEAD, "/health").value, "/health");
}

#[test]
fn rejects_conflicting_routes() {
    let mut router = Router::new();
    router.insert(Method::GET, "/users/:id", ()).unwrap();
    assert!(matches!(
        router.insert(Method::GET, "/users/:id/", ()),
        Err(RouteError::Conflict { .. })
    ));
    assert!(matches!(
        router.insert(Method::GET, "/users/:user_id/posts", ()),
        Err(RouteError::ConflictingParameter { .. })
    ));
    router.insert(Method::PUT, "/users/:id", ()).unwrap();
    assert_eq!(router.len(), 2);
}

#[test]
fn names_routes_and_builds_urls() {
    let mut router = Router::new();
    let show = router.insert(Method::GET, "/users/:id", ()).unwrap();
    let list = router.insert(Method::GET, "/users", ()).unwrap();
    router.set_name(show, "users.show").unwrap();
    router.set_name(list, "users.index").unwrap();

    assert_eq!(
        router.url_for("users.show", &[("id", "5")]).unwrap(),
        "/users/5"
    );
    assert_eq!(router.url_for("users.index", &[]).unwrap(), "/users");
    assert_eq!(router.route(show).unwrap().name(), Some("users.show"));
    assert!(matches!(
        router.set_name(list, "users.show"),
        Err(RouteError::DuplicateName(_))
    ));
    assert!(matches!(
        router.url_for("missing", &[]),
        Err(RouteError::UnknownName(_))
    ));
}
