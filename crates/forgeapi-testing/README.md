# forgeapi-testing

In-process testing for the [ForgeApi](https://github.com/brothergiez/forge-api)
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
