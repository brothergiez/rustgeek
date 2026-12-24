#![allow(missing_docs)]
#![cfg(all(feature = "macros", feature = "testing"))]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rustgeek::prelude::*;
use rustgeek::serde_json::{Value, json};

const MAX_TAGS: usize = 2;

fn is_slug(value: &str) -> bool {
    value.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
}

fn even(value: &u32) -> Result<(), &'static str> {
    if value & 1 == 0 {
        Ok(())
    } else {
        Err("Must be even")
    }
}

fn passwords_match(input: &Signup, v: &mut Validator) {
    v.check(
        input.password == input.password_confirmation,
        "passwordConfirmation",
        "Passwords do not match",
    );
}

#[derive(Deserialize, Validate)]
struct Address {
    #[validate(required)]
    city: String,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[validate(custom = passwords_match)]
struct Signup {
    #[validate(required, message = "Tell us your name", length(min = 3, max = 10))]
    name: String,
    #[validate(email)]
    email: String,
    #[validate(length(min = 8, message = "Too short"))]
    password: String,
    password_confirmation: String,
    #[validate(url)]
    home_page: Option<String>,
    #[validate(range(min = 18, max = 99))]
    age: u32,
    #[validate(one_of("free", "pro"))]
    plan: String,
    #[validate(matches(is_slug, message = "Lowercase letters and dashes only"))]
    handle: String,
    #[validate(custom = even)]
    #[serde(rename = "lucky")]
    lucky_number: u32,
    #[validate(nested)]
    address: Address,
    #[validate(length(max = MAX_TAGS), each(required, length(max = 3)))]
    tags: Vec<String>,
    #[validate(each(email))]
    invites: Option<Vec<String>>,
}

fn valid() -> Value {
    json!({
        "name": "Ana",
        "email": "ana@example.com",
        "password": "correct horse",
        "passwordConfirmation": "correct horse",
        "age": 30,
        "plan": "pro",
        "handle": "ana-b",
        "lucky": 8,
        "address": { "city": "Jakarta" },
        "tags": ["a"],
    })
}

#[test]
fn derived_rules_accept_valid_values() {
    let input: Signup = rustgeek::serde_json::from_value(valid()).unwrap();
    input.validate().unwrap();
}

#[test]
fn derived_rules_report_json_field_names() {
    let input: Signup = rustgeek::serde_json::from_value(json!({
        "name": "",
        "email": "nope",
        "password": "short",
        "passwordConfirmation": "other",
        "homePage": "ftp://x",
        "age": 12,
        "plan": "gold",
        "handle": "Ana B",
        "lucky": 7,
        "address": { "city": " " },
        "tags": ["ok", "", "toolong"],
        "invites": ["a@b.co", "bad"],
    }))
    .unwrap();

    let errors = input.validate().unwrap_err();
    let errors = rustgeek::serde_json::to_value(GeekError::from(errors).details()).unwrap();
    assert_eq!(
        errors,
        json!({
            "name": ["Tell us your name"],
            "email": ["Invalid email format"],
            "password": ["Too short"],
            "passwordConfirmation": ["Passwords do not match"],
            "homePage": ["Invalid URL"],
            "age": ["Must be at least 18"],
            "plan": ["Must be one of: free, pro"],
            "handle": ["Lowercase letters and dashes only"],
            "lucky": ["Must be even"],
            "address.city": ["This field is required"],
            "tags": ["Must contain at most 2 items"],
            "tags[1]": ["This field is required"],
            "tags[2]": ["Must contain at most 3 characters"],
            "invites[1]": ["Invalid email format"],
        })
    );
}

#[derive(Default)]
struct Greeting(AtomicUsize);

#[derive(Injectable)]
struct Greeter {
    greeting: Arc<Greeting>,
    missing: Option<Arc<String>>,
    #[inject(default)]
    calls: AtomicUsize,
}

#[derive(Injectable)]
struct Wrapper(Arc<Greeter>);

#[derive(Injectable)]
struct Unit;

#[tokio::test]
async fn derived_services_are_injected() {
    let mut app = GeekApp::new();
    app.services()
        .instance(Greeting::default())
        .add::<Greeter>(Lifetime::Singleton)
        .add::<Wrapper>(Lifetime::Singleton)
        .add::<Unit>(Lifetime::Singleton);
    app.get(
        "/",
        |Inject(wrapper): Inject<Wrapper>, Inject(_unit): Inject<Unit>| async move {
            let greeter = &wrapper.0;
            assert!(greeter.missing.is_none());
            greeter.greeting.0.fetch_add(1, Ordering::SeqCst);
            (greeter.calls.fetch_add(1, Ordering::SeqCst) + 1).to_string()
        },
    );
    let app = app.into_test_client();

    assert_eq!(app.get("/").send().await.text(), "1");
    assert_eq!(app.get("/").send().await.text(), "2");
}

#[derive(Default)]
struct Catalog(AtomicUsize);

fn tag(value: &'static str) -> impl Middleware {
    from_fn(move |ctx: RequestContext, next: Next| async move {
        let mut response = next.run(ctx).await;
        response
            .headers_mut()
            .append("x-tag", rustgeek::HeaderValue::from_static(value));
        response
    })
}

#[controller("/books", middleware = tag("controller"))]
struct BookController {
    catalog: Arc<Catalog>,
    #[inject(default)]
    greeting: &'static str,
}

#[routes]
impl BookController {
    #[get]
    async fn index(&self) -> String {
        format!("{}{}", self.greeting, self.catalog.0.load(Ordering::SeqCst))
    }

    #[post("", name = "books.store", middleware = tag("route"))]
    async fn store(&self, body: String) -> (StatusCode, String) {
        self.catalog.0.fetch_add(1, Ordering::SeqCst);
        (StatusCode::CREATED, body)
    }

    #[put("/:id<uint>")]
    #[patch("/:id<uint>")]
    async fn update(self: Arc<Self>, Path(id): Path<u64>) -> String {
        self.label(id)
    }

    #[get("/version")]
    fn version() -> &'static str {
        "1"
    }

    fn label(&self, id: u64) -> String {
        format!("book {id}")
    }
}

#[tokio::test]
async fn controllers_declare_routes_with_attributes() {
    let mut app = GeekApp::new();
    app.services().instance(Catalog::default());
    app.controller::<BookController>();
    assert_eq!(app.url_for("books.store", &[]).unwrap(), "/books");
    let app = app.into_test_client();

    let response = app.post("/books").body("Dune").send().await;
    response.assert_status(201);
    assert_eq!(response.text(), "Dune");
    let tags: Vec<_> = response.headers().get_all("x-tag").iter().collect();
    assert_eq!(tags, ["route", "controller"]);

    assert_eq!(app.get("/books").send().await.text(), "1");
    assert_eq!(app.put("/books/7").send().await.text(), "book 7");
    assert_eq!(app.patch("/books/8").send().await.text(), "book 8");
    assert_eq!(app.get("/books/version").send().await.text(), "1");
}

#[derive(Injectable)]
struct StatusService;

impl StatusService {
    fn label(&self) -> &'static str {
        "ready"
    }
}

#[controller("/status")]
struct StatusController {
    status: Arc<StatusService>,
}

#[routes]
impl StatusController {
    #[get]
    async fn show(&self) -> &'static str {
        self.status.label()
    }
}

#[tokio::test]
async fn controllers_register_their_injectable_services() {
    let mut app = GeekApp::new();
    app.controller::<StatusController>();
    let app = app.into_test_client();

    assert_eq!(app.get("/status").send().await.text(), "ready");
}
