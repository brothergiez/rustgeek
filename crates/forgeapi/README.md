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

## Features

| Feature | Default | Enables |
|---|---|---|
| `logging` | yes | `forgeapi::logging`, built on `tracing-subscriber` |
| `yaml` | yes | YAML configuration files |
| `macros` | yes | `#[derive(Validate, Injectable)]`, `#[controller]` and `#[routes]` |
| `openapi` | no | `forgeapi::openapi`: OpenAPI 3.1, `#[derive(ApiSchema)]` and Swagger UI |
| `testing` | no | `forgeapi::testing`: an in-process test client |
| `auth` | no | `forgeapi::auth`: passwords, JWT, refresh tokens, guards, RBAC, API keys |
| `database` | no | `forgeapi::database`: query builder, transactions, migrations |
| `postgres` | no | the PostgreSQL driver (implies `database`) |
| `mysql` | no | the MySQL driver (implies `database`) |
| `mongodb` | no | the MongoDB adapter (implies `database`) |

See the [repository README](https://github.com/brothergiez/forge-api#readme) for the full
documentation.
