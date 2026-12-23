# Testing

```toml
[dev-dependencies]
rustgeek = { git = "https://github.com/brothergiez/rustgeek", features = ["testing"] }
```

## The test client

`into_test_client()` runs requests through the whole application, including
routing, middleware, extractors, validation and dependency injection, without
opening a TCP port. Tests are fast and can run in parallel.

Build the application with the same function the server uses. In a generated
project that is `app::build`:

```rust
use rustgeek::config::Config;
use rustgeek::prelude::*;
use rustgeek::testing::TestClient;
use serde_json::{Value, json};

fn client() -> TestClient {
    let config = Config::builder().build().expect("configuration");
    my_api::app::build(config).expect("application").into_test_client()
}

#[tokio::test]
async fn creates_a_user() {
    let app = client();

    let response = app
        .post("/api/v1/users")
        .json(&json!({ "name": "Ana", "email": "ana@example.com" }))
        .send()
        .await;

    response.assert_status(201);
    let user: Value = response.json();
    assert_eq!(user["name"], "Ana");
}

#[tokio::test]
async fn rejects_an_invalid_email() {
    let response = client()
        .post("/api/v1/users")
        .json(&json!({ "name": "Ana", "email": "not-an-email" }))
        .send()
        .await;

    response.assert_status(422);
    assert_eq!(response.json::<Value>()["code"], "VALIDATION_ERROR");
}
```

Run them with `geek test` or `cargo test`.

## Requests

| Method | Effect |
|---|---|
| `app.get(path)`, `post`, `put`, `patch`, `delete`, `head`, `options` | Starts a request |
| `app.request(Method::…, path)` | Any method |
| `.json(&value)` | JSON body with the JSON content type |
| `.form(&value)` | URL-encoded form body |
| `.body(bytes)` | Raw body |
| `.query(&value)` | Query string |
| `.header(name, value)` | A header |
| `.bearer(token)` | `Authorization: Bearer <token>` |
| `.remote_addr(address)` | The client address, for rate limit tests |

`app.header(name, value)` on the client itself adds a header to every request,
for example an API key.

## Responses

| Method | Returns |
|---|---|
| `status()` | The status code |
| `assert_status(201)`, `assert_success()` | The response, or panics with its body |
| `header(name)` | A response header |
| `headers()` | All headers |
| `text()`, `bytes()` | The body |
| `json::<T>()` | The body deserialized into `T` |

## Testing with fakes

Because services depend on traits, a test can register an in-memory
implementation instead of the database:

```rust
fn client_with(users: impl UserRepository + 'static) -> TestClient {
    let mut app = GeekApp::new();
    app.services()
        .instance_arc::<dyn UserRepository>(Arc::new(users))
        .add::<UserService>(Lifetime::Singleton);
    app.controller::<UserController>();
    app.into_test_client()
}
```

`MemoryStorage` and `Cache::memory()` play the same role for files and caches.

## Testing authentication

Log in through the API, then send the token:

```rust
let login = app.post("/auth/login").json(&credentials).send().await;
let token = login.json::<Value>()["access_token"].as_str().unwrap().to_owned();

let me = app.get("/api/me").bearer(&token).send().await;
me.assert_status(200);

app.get("/api/me").send().await.assert_status(401);
```

## Database tests

Tests that need a real database should read its URL from an environment
variable and skip when it is not set, so `cargo test` works without Docker:

```rust
let Ok(url) = std::env::var("TEST_DATABASE_URL") else {
    eprintln!("TEST_DATABASE_URL is not set; skipping");
    return;
};
```

Give each test its own schema or unique names, so tests can run in parallel.
RustGeek's own test suite works this way.
