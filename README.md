<div align="center">

# ForgeApi

**A native, modular, async-first REST API framework for Rust.**

*Build fast. Build safe. Build with Rust.*

[![CI](https://github.com/brothergiez/forge-api/actions/workflows/ci.yml/badge.svg)](https://github.com/brothergiez/forge-api/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust 1.85+](https://img.shields.io/badge/rust-1.85%2B-orange.svg)](https://www.rust-lang.org)
[![Edition 2024](https://img.shields.io/badge/edition-2024-informational.svg)](https://doc.rust-lang.org/edition-guide/rust-2024/)

</div>

---

ForgeApi combines the productivity of full-featured backend frameworks such as Laravel,
NestJS and ASP.NET Core with Rust's memory safety, type system and performance.

The routing engine, request context, handler system, middleware and application kernel
are implemented natively. ForgeApi is **not** built on Axum, Actix Web, Rocket, Warp or
Tower. It relies only on mature low-level infrastructure: [Tokio](https://tokio.rs) for
async I/O, [Hyper](https://hyper.rs) for the HTTP protocol and
[Serde](https://serde.rs) for serialization.

> **Status:** `v0.1.0`, the *Foundation* milestone. The public API is still evolving
> and will stabilize at `v1.0.0`. See the [roadmap](#roadmap).

## Table of contents

- [Features](#features)
- [Quick start](#quick-start)
- [Routing](#routing)
- [Handlers and extractors](#handlers-and-extractors)
- [Responses](#responses)
- [Error handling](#error-handling)
- [Application state](#application-state)
- [Configuration](#configuration)
- [Testing](#testing)
- [Architecture](#architecture)
- [Examples](#examples)
- [Roadmap](#roadmap)
- [Development](#development)
- [Contributing](#contributing)
- [License](#license)

## Features

- **Native routing engine**: a segment trie with static, parameter, constrained and
  wildcard segments, deterministic precedence and backtracking.
- **Async handlers**: plain `async fn`s with up to twelve typed extractors.
- **Typed extraction**: `Path`, `Query`, `Json`, `State`, `Extension`, headers,
  raw bodies and custom extractors.
- **Consistent errors**: one `ForgeError` type, a stable JSON error format, and
  sanitized server errors that never leak internals.
- **Production safeguards**: request body limits, request timeouts, panic
  isolation, connection limits, header read timeouts and graceful shutdown.
- **HTTP/1.1 and HTTP/2** through Hyper, with automatic `HEAD` and `OPTIONS` handling.
- **Testable by design**: drive the full application in-process, without a TCP socket.
- **Modular workspace**: each concern lives in its own crate behind a single facade.

## Quick start

ForgeApi is not yet published on crates.io. Add it as a Git dependency:

```toml
[dependencies]
forgeapi = { git = "https://github.com/brothergiez/forge-api" }
serde = { version = "1", features = ["derive"] }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

Write your first API:

```rust
use forgeapi::prelude::*;

#[derive(Serialize)]
struct HelloResponse {
    message: String,
}

async fn health() -> &'static str {
    "ForgeApi is running"
}

async fn hello(Path(name): Path<String>) -> ForgeResult<Json<HelloResponse>> {
    Ok(Json(HelloResponse {
        message: format!("Hello, {}!", name),
    }))
}

#[tokio::main]
async fn main() -> ForgeResult<()> {
    let mut app = ForgeApp::new();

    app.get("/health", health);
    app.get("/hello/:name", hello);

    app.listen("127.0.0.1:3000").await?;

    Ok(())
}
```

```console
$ curl http://127.0.0.1:3000/hello/sugianto
{"message":"Hello, sugianto!"}
```

The server stops gracefully on `Ctrl+C` or `SIGTERM`, draining in-flight requests.

## Routing

```rust
app.get("/users", list_users);
app.post("/users", create_user);
app.get("/users/:id", get_user);
app.put("/users/:id", replace_user);
app.patch("/users/:id", update_user);
app.delete("/users/:id", delete_user);
app.options("/users", users_options);
app.head("/users", users_head);
app.route(Method::from_bytes(b"PURGE").unwrap(), "/cache", purge);
app.any("/echo", echo); // GET, POST, PUT, PATCH, DELETE and OPTIONS
```

### Route syntax

| Segment | Example | Matches |
|---|---|---|
| Static | `/users` | exactly `users` |
| Parameter | `/users/:id` | any single segment |
| Constrained parameter | `/users/:id<uint>` | a segment satisfying the constraint |
| Wildcard | `/files/*path` | one or more remaining segments |

Available constraints: `int`, `uint`, `alpha`, `alnum`, `slug` and `uuid`.

### Precedence

At every segment, the router tries static segments first, then parameters (constrained
ones before unconstrained ones), then wildcards. When a branch fails deeper in the path,
the router backtracks. The most specific route therefore always wins, regardless of
registration order:

```rust
app.get("/users/me", current_user);   // GET /users/me
app.get("/users/:id<uint>", get_user); // GET /users/42
app.get("/users/*rest", users_misc);   // GET /users/42/anything/else
```

### Built-in behaviour

- `HEAD` requests are served by the matching `GET` handler, without a body.
- `OPTIONS` requests to known paths get `204 No Content` with an `Allow` header,
  unless you register an `OPTIONS` handler.
- Known paths requested with the wrong method get `405 Method Not Allowed` with an
  `Allow` header.
- Unknown paths get a JSON `404 Not Found`, or are handled by your fallback.
- Trailing and duplicate slashes are ignored, and parameters are percent-decoded.
- Conflicting or malformed routes are rejected at startup with a descriptive panic.
  Use `try_route` to handle these errors yourself.

### Named routes and fallbacks

```rust
app.get("/users/:id", get_user).name("users.show");
assert_eq!(app.url_for("users.show", &[("id", "42")]).unwrap(), "/users/42");

app.fallback(|uri: Uri| async move {
    (StatusCode::NOT_FOUND, format!("Nothing at {}", uri.path()))
});
```

## Handlers and extractors

A handler is any `async fn` whose arguments implement `FromContext` and whose return
type implements `IntoResponse`. Extractors run in argument order. Body extractors
(`Json`, `String`, `Bytes`, `Body`) consume the request body, so they must come last
and a handler can use only one of them.

```rust
#[derive(Deserialize)]
struct Paging {
    page: Option<u32>,
}

async fn list_posts(
    State(db): State<Database>,
    Path(user_id): Path<u64>,
    Query(paging): Query<Paging>,
) -> ForgeResult<Json<Vec<Post>>> {
    db.posts_of(user_id, paging.page.unwrap_or(1)).await.map(Json)
}
```

| Extractor | Extracts | Failure |
|---|---|---|
| `Path<T>` | path parameters into a scalar, tuple or struct | `400` |
| `Query<T>` | the query string through Serde | `400` |
| `Json<T>` | a JSON body | `415`, `413`, `400`, `422` |
| `State<T>` | shared application state | `500` when not registered |
| `Extension<T>` | a request-scoped extension | `500` when missing |
| `String` / `Bytes` / `Body` | the raw body | `413`, `400` |
| `HeaderMap`, `Method`, `Uri`, `Version`, `PathParams` | request metadata | never fails |
| `Option<T>` | any extractor, `None` on failure | never fails |
| `Result<T, ForgeError>` | any extractor, with the error | never fails |

### Custom extractors

```rust
struct ApiKey(String);

impl FromContext for ApiKey {
    async fn from_context(ctx: &mut RequestContext) -> ForgeResult<Self> {
        ctx.header("x-api-key")
            .map(|key| ApiKey(key.to_owned()))
            .ok_or_else(|| ForgeError::unauthorized("Missing API key"))
    }
}
```

## Responses

| Return type | Response |
|---|---|
| `&'static str`, `String` | `200`, `text/plain; charset=utf-8` |
| `Html<T>` | `200`, `text/html; charset=utf-8` |
| `Json<T>` | `200`, `application/json` |
| `Bytes`, `Vec<u8>` | `200`, `application/octet-stream` |
| `Body::from_stream(..)` | streamed with chunked encoding |
| `StatusCode` | the status with an empty body |
| `(StatusCode, R)` | `R` with a different status |
| `(HeaderMap, R)`, `(StatusCode, HeaderMap, R)` | `R` with extra headers |
| `Result<T, E>` | `T` or `E`, both `IntoResponse` |
| `ForgeError` | a JSON error document |

```rust
async fn create_user(Json(input): Json<NewUser>) -> ForgeResult<(StatusCode, Json<User>)> {
    let user = users::create(input).await?;
    Ok((StatusCode::CREATED, Json(user)))
}
```

## Error handling

All failures, whether raised by the framework, extractors or your own code, are
`ForgeError`s and render the same way:

```json
{
  "status": 422,
  "code": "VALIDATION_ERROR",
  "message": "Request validation failed",
  "errors": {
    "email": ["Invalid email format"],
    "password": ["Must contain at least 8 characters"]
  }
}
```

```rust
ForgeError::not_found("User 42 does not exist");
ForgeError::validation("Request validation failed").with_details(field_errors);
ForgeError::new(StatusCode::IM_A_TEAPOT, "TEAPOT", "Short and stout");
ForgeError::from_error(io_error); // 500 that keeps the cause for logs only
```

Server errors (`5xx`) are **sanitized**: clients only see the generic status message,
while the full message, details and source are logged with `tracing`. Handler panics
are caught and turned into `500 Internal Server Error` responses.

| Situation | Status | Code |
|---|---|---|
| Malformed JSON | `400` | `INVALID_JSON` |
| Unparseable path parameter | `400` | `INVALID_PATH_PARAMETER` |
| Invalid query string | `400` | `INVALID_QUERY` |
| Unknown route | `404` | `NOT_FOUND` |
| Wrong method | `405` | `METHOD_NOT_ALLOWED` |
| Handler timeout | `408` | `REQUEST_TIMEOUT` |
| Body over the limit | `413` | `PAYLOAD_TOO_LARGE` |
| Body without a JSON content type | `415` | `UNSUPPORTED_MEDIA_TYPE` |
| JSON with the wrong shape | `422` | `VALIDATION_ERROR` |
| Panic or internal failure | `500` | `INTERNAL_SERVER_ERROR` |

## Application state

State is registered once at startup and shared read-only (through `Arc`) by all
requests. Use interior mutability, such as atomics, locks or connection pools, for
mutable data.

```rust
struct AppConfig {
    greeting: String,
}

app.state(AppConfig { greeting: "Hi".into() });
app.get("/greet", |State(config): State<AppConfig>| async move {
    config.greeting.clone()
});
```

## Configuration

```rust
use std::time::Duration;
use forgeapi::server::ServerConfig;

let mut app = ForgeApp::new();
app.body_limit(10 * 1024 * 1024)                       // default: 2 MiB
    .request_timeout(Some(Duration::from_secs(10)))    // default: 30 s
    .server_config(
        ServerConfig::default()
            .max_connections(10_000)                   // default: unlimited
            .shutdown_timeout(Duration::from_secs(15)) // default: 30 s
            .header_read_timeout(Some(Duration::from_secs(5))),
    );

// Custom shutdown trigger or an existing listener:
app.listen_with_shutdown("0.0.0.0:8080", my_shutdown_signal()).await?;
```

## Testing

A finalized application is a `ForgeService`, which can process requests in-process
without a TCP listener:

```rust
#[tokio::test]
async fn returns_users() {
    let mut app = ForgeApp::new();
    app.get("/users", || async { Json(json!([])) });
    let service = app.into_service();

    let request = Request::builder().uri("/users").body(Body::empty()).unwrap();
    let response = service.handle(request).await;

    assert_eq!(response.status(), StatusCode::OK);
}
```

## Architecture

ForgeApi is a Cargo workspace. Every concern is an independent crate, and the
`forgeapi` facade re-exports them all:

| Crate | Responsibility |
|---|---|
| [`forgeapi`](crates/forgeapi) | Public facade: `ForgeApp`, the application kernel and the prelude |
| [`forgeapi-core`](crates/forgeapi-core) | Bodies, responses, typed state, the service contract and lifecycle |
| [`forgeapi-error`](crates/forgeapi-error) | `ForgeError`, `ForgeResult` and the JSON error format |
| [`forgeapi-router`](crates/forgeapi-router) | Trie-based routing engine |
| [`forgeapi-context`](crates/forgeapi-context) | Request-scoped `RequestContext` |
| [`forgeapi-controller`](crates/forgeapi-controller) | Handler abstraction and extractors |
| [`forgeapi-serializer`](crates/forgeapi-serializer) | JSON serialization |
| [`forgeapi-http`](crates/forgeapi-http) | Hyper-based HTTP transport |

```mermaid
flowchart TD
    Facade[forgeapi] --> HTTP[forgeapi-http]
    Facade --> Router[forgeapi-router]
    Facade --> Controller[forgeapi-controller]
    Controller --> Context[forgeapi-context]
    Controller --> Serializer[forgeapi-serializer]
    HTTP --> Core[forgeapi-core]
    Router --> Core
    Context --> Core
    Serializer --> Core
    Core --> Error[forgeapi-error]
```

### Request lifecycle

```mermaid
sequenceDiagram
    participant Client
    participant Transport as forgeapi-http
    participant Kernel as ForgeApp kernel
    participant Router
    participant Handler

    Client->>Transport: HTTP request
    Transport->>Kernel: Request + RemoteAddr
    Kernel->>Router: lookup(method, path)
    Router-->>Kernel: handler + path params (or 404 / 405)
    Kernel->>Handler: RequestContext (timeout + panic isolation)
    Handler-->>Kernel: IntoResponse
    Kernel-->>Transport: Response
    Transport-->>Client: HTTP response
```

The core crates never depend on optional modules, the dependency graph is acyclic, and
each crate is tested independently.

## Examples

| Example | Description | Run |
|---|---|---|
| [`hello-world`](examples/hello-world) | The v0.1.0 milestone API | `cargo run -p hello-world` |
| [`crud-api`](examples/crud-api) | In-memory users CRUD with validation errors | `cargo run -p crud-api` |

## Roadmap

| Version | Milestone | Highlights | Status |
|---|---|---|---|
| `v0.1.0` | Foundation | Workspace, kernel, HTTP transport, routing, context, handlers, JSON, errors | ✅ Done |
| `v0.2.0` | Core developer experience | Middleware engine, route groups, configuration, structured logging, request ID | 🚧 Next |
| `v0.3.0` | Application layer | Controllers, dependency injection, request validation | Planned |
| `v0.4.0` | Database | PostgreSQL adapter, pooling, transactions, query builder, migrations | Planned |
| `v0.5.0` | Security | JWT, Argon2id passwords, guards, RBAC, CORS, rate limiting | Planned |
| `v0.6.0` | Developer tooling | `forge` CLI, scaffolding, procedural macros, OpenAPI, testing utilities | Planned |
| `v0.7.0` | Advanced features | Redis, background jobs, scheduler, SSE, WebSocket, multipart | Planned |
| `v1.0.0` | Production release | Security review, benchmarks, complete documentation, API stability | Planned |

## Development

```bash
cargo build --workspace                                       # build everything
cargo test --workspace                                        # run all tests
cargo clippy --workspace --all-targets -- -D warnings         # lint
cargo fmt --all                                               # format
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --open  # API docs
```

The minimum supported Rust version is **1.85** (Rust 2024 edition).

## Contributing

Contributions are welcome. Please read [CONTRIBUTING.md](CONTRIBUTING.md) before
opening an issue or a pull request.

## License

ForgeApi is released under the [MIT License](LICENSE).
