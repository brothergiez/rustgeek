# rustgeek-testing

## Install

Most applications enable the facade feature as a dev-dependency and pin this crate:

```toml
[dev-dependencies]
rustgeek = { version = "=1.2.4", features = ["testing"] }
rustgeek-testing = "=1.2.0"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

In-process testing for the [RustGeek](https://github.com/brothergiez/rustgeek)
framework: requests run through routing, middleware, extractors and handlers
without opening a TCP socket.

```rust,ignore
let app = TestClient::new(app().into_service());

let response = app.post("/users").json(&json!({ "name": "Ana" })).send().await;

response.assert_status(201);
assert_eq!(response.json::<Value>()["name"], "Ana");
```

With the facade, enable the `testing` feature as a dev-dependency and use
`app.into_test_client()`.
