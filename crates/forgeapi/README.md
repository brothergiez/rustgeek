# forgeapi

The public facade of the [ForgeApi](https://github.com/brothergiez/forge-api) framework:
a native, modular, async-first REST API framework for Rust.

```rust,no_run
use forgeapi::prelude::*;

async fn hello(Path(name): Path<String>) -> Json<serde_json::Value> {
    Json(json!({ "message": format!("Hello, {name}!") }))
}

#[tokio::main]
async fn main() -> ForgeResult<()> {
    let mut app = ForgeApp::new();
    app.get("/hello/:name", hello);
    app.listen("127.0.0.1:3000").await
}
```

See the [repository README](https://github.com/brothergiez/forge-api#readme) for the full
documentation.
