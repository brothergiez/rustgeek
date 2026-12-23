//! Controllers, dependency injection and validated requests.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{call, post_json};
use rustgeek::config::Format;
use rustgeek::di::DiError;
use rustgeek::prelude::*;

trait Greeter: Send + Sync {
    fn greet(&self, name: &str) -> String;
}

struct English;

impl Greeter for English {
    fn greet(&self, name: &str) -> String {
        format!("Hello, {name}!")
    }
}

#[derive(Default)]
struct Counter(AtomicUsize);

impl Counter {
    fn next(&self) -> usize {
        self.0.fetch_add(1, Ordering::SeqCst) + 1
    }
}

struct RequestCounter(Arc<Counter>);

#[derive(Deserialize)]
struct CreateUser {
    name: String,
    age: u32,
}

impl Validate for CreateUser {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut v = Validator::new();
        v.field("name", &self.name).required().min_length(3);
        v.field("age", &self.age).min(18);
        v.finish()
    }
}

struct UserController {
    greeter: Arc<dyn Greeter>,
    counter: Arc<RequestCounter>,
}

impl Injectable for UserController {
    type Dependencies = (Arc<dyn Greeter>, Arc<RequestCounter>);

    fn inject((greeter, counter): Self::Dependencies) -> Self {
        Self { greeter, counter }
    }
}

impl Controller for UserController {
    const PREFIX: &'static str = "/users";

    fn routes(routes: &mut ControllerRoutes<Self>) {
        routes.middleware(from_fn(|ctx, next| async move {
            let mut response = next.run(ctx).await;
            response
                .headers_mut()
                .insert("x-controller", "users".parse().unwrap());
            response
        }));
        routes.get("/:name", Self::show).name("users.show");
        routes.post("/", Self::create);
    }
}

impl UserController {
    async fn show(self: Arc<Self>, Path(name): Path<String>) -> String {
        self.greeter.greet(&name)
    }

    async fn create(
        self: Arc<Self>,
        counter: Inject<RequestCounter>,
        Valid(Json(user)): Valid<Json<CreateUser>>,
    ) -> ForgeResult<Json<serde_json::Value>> {
        Ok(Json(json!({
            "name": user.name,
            "age": user.age,
            "same_scope": Arc::ptr_eq(&self.counter, &counter.into_inner()),
            "request": self.counter.0.next(),
        })))
    }
}

fn app() -> ForgeApp {
    let mut app = ForgeApp::new();
    app.services()
        .instance_arc::<dyn Greeter>(Arc::new(English))
        .instance(Counter::default())
        .scoped(|counter: Arc<Counter>| Arc::new(RequestCounter(counter)));
    app.controller::<UserController>();
    app
}

#[tokio::test]
async fn routes_requests_to_controllers() {
    let service = app().into_service();

    let response = call(&service, Method::GET, "/users/ada").await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.text(), "Hello, ada!");
    assert_eq!(response.header("x-controller"), Some("users"));
}

#[tokio::test]
async fn shares_scoped_services_within_a_request() {
    let service = app().into_service();

    for expected in 1..=2 {
        let response = post_json(&service, "/users", r#"{"name":"Ada","age":36}"#).await;
        assert_eq!(response.status, StatusCode::OK);
        let body = response.json();
        assert_eq!(body["same_scope"], true);
        assert_eq!(body["request"], expected);
    }
}

#[tokio::test]
async fn rejects_invalid_requests() {
    let service = app().into_service();

    let response = post_json(&service, "/users", r#"{"name":"Al","age":12}"#).await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        response.json(),
        json!({
            "status": 422,
            "code": "VALIDATION_ERROR",
            "message": "Request validation failed",
            "errors": {
                "age": ["Must be at least 18"],
                "name": ["Must contain at least 3 characters"],
            },
        })
    );
}

#[tokio::test]
async fn injects_services_into_handlers() {
    let mut app = ForgeApp::new();
    app.services()
        .instance_arc::<dyn Greeter>(Arc::new(English));
    app.get("/hello/:name", |greeter: Inject<dyn Greeter>, Path(name): Path<String>| async move {
        greeter.greet(&name)
    });

    let response = call(&app.into_service(), Method::GET, "/hello/world").await;
    assert_eq!(response.text(), "Hello, world!");
}

#[tokio::test]
async fn injects_configuration() {
    struct Settings(String);

    let config = Config::builder()
        .source(Format::Toml, "[app]\nname = \"forge\"\n")
        .build()
        .unwrap();
    let mut app = ForgeApp::from_config(config).unwrap();
    app.services()
        .singleton(|config: Arc<Config>| Arc::new(Settings(config.get("app.name").unwrap())));
    app.get("/", |Inject(settings): Inject<Settings>| async move {
        settings.0.clone()
    });

    let response = call(&app.into_service(), Method::GET, "/").await;
    assert_eq!(response.text(), "forge");
}

#[tokio::test]
async fn reports_unregistered_services() {
    let mut app = ForgeApp::new();
    app.get("/", |_greeter: Inject<dyn Greeter>| async { "unreachable" });

    let response = call(&app.into_service(), Method::GET, "/").await;
    assert_eq!(response.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(response.json()["code"], "DEPENDENCY_ERROR");
}

#[test]
fn validates_the_container_at_startup() {
    let mut app = ForgeApp::new();
    app.controller::<UserController>();

    let error = app.try_into_service().err().unwrap();
    assert!(matches!(error, DiError::Missing { .. }), "{error}");
    assert!(error.to_string().contains("Greeter"), "{error}");
}

#[test]
#[should_panic(expected = "ForgeApi:")]
fn panics_on_an_invalid_container() {
    let mut app = ForgeApp::new();
    app.controller::<UserController>();
    let _ = app.into_service();
}
