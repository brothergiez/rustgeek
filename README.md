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

> **Status:** `v0.3.0`, the *Application layer* milestone. The public API is
> still evolving and will stabilize at `v1.0.0`. See the [roadmap](#roadmap).

## Table of contents

- [Features](#features)
- [Quick start](#quick-start)
- [Routing](#routing)
- [Handlers and extractors](#handlers-and-extractors)
- [Responses](#responses)
- [Error handling](#error-handling)
- [Application state](#application-state)
- [Middleware](#middleware)
- [Route groups](#route-groups)
- [Validation](#validation)
- [Dependency injection](#dependency-injection)
- [Controllers](#controllers)
- [Configuration](#configuration)
- [Logging](#logging)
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
- **Middleware engine**: a deterministic onion of global, group and route
  middleware, with built-in request IDs, structured logging and security headers.
- **Route groups**: shared prefixes and middleware, nestable to any depth.
- **Request validation**: declarative rules with per-field error messages,
  enforced by the `Valid` extractor before your handler runs.
- **Dependency injection**: singleton, transient and request-scoped services,
  trait-object bindings and a dependency graph validated at startup.
- **Controllers**: injectable route groups for a layered architecture of
  controllers, services and repositories.
- **Centralized error handling**: one hook that shapes every error response.
- **Layered configuration**: TOML, YAML, JSON, `.env` files and environment
  variables, with profiles, validation, `${VAR}` secret injection and redacted secrets.
- **Structured logging**: `tracing` spans per request, in pretty, compact or JSON format.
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
| `RequestId` | the id assigned by `RequestIdMiddleware` | `500` when missing |
| `Valid<E>` | `Json`, `Query` or `Path`, then validates it | `422` with field errors |
| `Inject<T>` | a service from the container | `500` when not registered |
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
| Failed validation rules | `422` | `VALIDATION_ERROR` |
| Unregistered or failing service | `500` | `DEPENDENCY_ERROR` |
| Panic or internal failure | `500` | `INTERNAL_SERVER_ERROR` |

### Centralized error handling

Map your own error types into `ForgeError` with `From`, so `?` works everywhere:

```rust
impl From<OrderError> for ForgeError {
    fn from(error: OrderError) -> Self {
        match error {
            OrderError::NotFound(id) => ForgeError::not_found(format!("Order {id} not found")),
            OrderError::AlreadyPaid => ForgeError::conflict("The order is already paid"),
        }
    }
}
```

Then shape every error response in one place. The error handler sees errors from
handlers, extractors and middleware, as well as `404`, `405`, timeouts and panics,
after all middleware has run:

```rust
app.error_handler(|error: ErrorResponse| {
    let body = json!({
        "status": error.status().as_u16(),
        "code": error.code(),
        "message": error.message(),   // sanitized for 5xx
        "errors": error.details(),
        "path": error.path(),
        "request_id": error.request_id(),
    });
    error.render(Json(body)) // keeps the status and headers
});
```

The handler can also return the `ErrorResponse` unchanged, for example after reporting
the error, or build an entirely different response.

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

## Middleware

Middleware wraps request handling like an onion: it runs code before the request
reaches the inner layers, can answer early with its own response, and can inspect or
change the response on the way out. Write middleware as a closure with `from_fn`, or
implement the `Middleware` trait for reusable components.

```rust
use std::time::Instant;

app.middleware(from_fn(|ctx: RequestContext, next: Next| async move {
    let started = Instant::now();
    let mut response = next.run(ctx).await;
    let elapsed = started.elapsed().as_millis().to_string();
    response.headers_mut().insert("x-response-time-ms", elapsed.parse().unwrap());
    response
}));

app.get("/admin", admin_dashboard).middleware(require_admin()); // route-level
```

Middleware runs in a deterministic order: global, then group (outer to inner), then
route middleware, in registration order at each level. Global middleware also runs
for unmatched routes, so it sees `404` and `405` responses too. Inside middleware,
`MatchedRoute` and `ErrorInfo` in the response extensions describe the matched route
pattern and the error behind an error response.

### Built-in middleware

```rust
use forgeapi::middleware::{Logger, RequestIdMiddleware, SecurityHeaders};

app.middleware(RequestIdMiddleware::new())          // x-request-id in and out
    .middleware(Logger::new().skip_path("/health")) // one structured event per request
    .middleware(SecurityHeaders::new());            // nosniff, frame denial, CSP, ...
```

| Middleware | Behaviour |
|---|---|
| `RequestIdMiddleware` | Reuses a well-formed incoming `x-request-id` or generates a UUID v4, exposes it through the `RequestId` extractor and echoes it in the response. |
| `Logger` | Runs each request in a `tracing` span with method, path and request ID, then logs status, route, latency, client address and error code: `ERROR` for `5xx`, `WARN` for `4xx`, `INFO` otherwise. |
| `SecurityHeaders` | Adds `X-Content-Type-Options`, `X-Frame-Options`, `Referrer-Policy`, `Content-Security-Policy` and cross-origin policies without overriding handler headers; HSTS is opt-in. |

## Route groups

Groups share a path prefix and middleware, and nest to any depth:

```rust
app.group("/api/v1", |api| {
    api.middleware(rate_limit());
    api.get("/status", status);

    api.group("/users", |users| {
        users.get("/", list_users);
        users.get("/:id<uint>", get_user);

        users.group("", |writes| {
            writes.middleware(require_api_key());
            writes.post("/", create_user);
            writes.delete("/:id<uint>", delete_user);
        });
    });
});
```

Group middleware only runs for the group's routes, and always runs outside route
middleware, wherever it is registered inside the closure.

## Validation

Implement `Validate` for a payload and extract it through `Valid`. Invalid requests
are rejected with `422 Unprocessable Entity` before the handler runs, with every
failed rule reported per field:

```rust
#[derive(Deserialize)]
struct CreateUser {
    name: String,
    email: String,
    age: u8,
    website: Option<String>,
    tags: Vec<String>,
}

impl Validate for CreateUser {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut v = Validator::new();
        v.field("name", &self.name).required().length(3, 50);
        v.field("email", &self.email).required().email();
        v.field("age", &self.age).range(18, 120);
        v.field("website", &self.website).url(); // skipped when absent
        v.field("tags", &self.tags).max_length(5);
        v.each("tags", &self.tags, |tag| {
            tag.required().max_length(20);
        });
        v.finish()
    }
}

async fn create_user(Valid(Json(input)): Valid<Json<CreateUser>>) -> ForgeResult<Json<User>> {
    // `input` is guaranteed to be valid here.
}
```

| Rule | Applies to | Default message |
|---|---|---|
| `required()` | strings, collections, `Option` | `This field is required` |
| `length(min, max)`, `min_length`, `max_length` | strings (characters), collections (items) | `Must contain at least 3 characters` |
| `range(min, max)`, `min`, `max` | integers and floats | `Must be at least 18` |
| `email()`, `url()` | strings | `Invalid email format`, `Invalid URL` |
| `one_of(&[..])` | strings | `Must be one of: draft, published` |
| `matches(predicate, message)` | strings | your message |
| `custom(check)` | any value | your message |
| `nested()`, `Validator::nested` | nested `Validate` types | errors as `address.city` |

`message("...")` replaces the message of the preceding rule, and `Validator::check`
expresses cross-field rules such as password confirmation. Rules on an absent
`Option` are skipped, which makes partial updates straightforward. `Valid` works with
`Json`, `Query` and `Path`.

## Dependency injection

Register services on the application's container. Factories declare their
dependencies as arguments, and the container builds them in the right order:

```rust
use std::sync::Arc;

let mut app = ForgeApp::new();
app.services()
    .instance_arc::<dyn UserRepository>(Arc::new(PostgresUsers::new(pool)))
    .singleton(|users: Arc<dyn UserRepository>| Arc::new(UserService::new(users)))
    .scoped(|()| Arc::new(RequestClock::now()))
    .transient(|clock: Arc<RequestClock>| Arc::new(AuditEntry::new(clock)));

app.get("/users/:id", |users: Inject<UserService>, Path(id): Path<u64>| async move {
    users.find(id).map(Json)
});
```

| Lifetime | Instances |
|---|---|
| `Singleton` | one for the whole application, created at startup |
| `Scoped` | one per request, shared by everything resolved during that request |
| `Transient` | a new one every time it is resolved |

Types can also describe their own dependencies with `Injectable` and be registered
with `add`:

```rust
struct UserService {
    users: Arc<dyn UserRepository>,
    mailer: Arc<Mailer>,
}

impl Injectable for UserService {
    type Dependencies = (Arc<dyn UserRepository>, Arc<Mailer>);

    fn inject((users, mailer): Self::Dependencies) -> Self {
        Self { users, mailer }
    }
}

app.services().add::<UserService>(Lifetime::Singleton);
```

The container is validated when the application starts: missing dependencies,
circular dependencies (reported with the full cycle) and singletons that would capture
request-scoped services fail fast with a descriptive error. Use `Option<Arc<T>>` for
optional dependencies and `try_register` for fallible factories. With
`ForgeApp::from_config`, the `Config` itself is injectable, so typed settings can be
registered as services.

## Controllers

A controller groups related routes under a prefix. It is constructed per request by
the container, so it receives its services through `Injectable`, and its handlers are
methods taking `self: Arc<Self>` followed by ordinary extractors:

```rust
struct UserController {
    users: Arc<UserService>,
}

impl Injectable for UserController {
    type Dependencies = Arc<UserService>;

    fn inject(users: Arc<UserService>) -> Self {
        Self { users }
    }
}

impl Controller for UserController {
    const PREFIX: &'static str = "/api/v1/users";

    fn routes(routes: &mut ControllerRoutes<Self>) {
        routes.middleware(Logger::new()); // controller-wide
        routes.get("/", Self::index).name("users.index");
        routes.get("/:id<uint>", Self::show).name("users.show");
        routes
            .post("/", Self::store)
            .name("users.store")
            .middleware(require_api_key()); // route-specific
    }
}

impl UserController {
    async fn index(self: Arc<Self>) -> Json<Vec<User>> {
        Json(self.users.list())
    }

    async fn show(self: Arc<Self>, Path(id): Path<u64>) -> ForgeResult<Json<User>> {
        Ok(Json(self.users.get(id)?))
    }

    async fn store(
        self: Arc<Self>,
        Valid(Json(input)): Valid<Json<CreateUser>>,
    ) -> ForgeResult<(StatusCode, Json<User>)> {
        Ok((StatusCode::CREATED, Json(self.users.create(input)?)))
    }
}

app.controller::<UserController>();
```

Together with services and repositories this gives the layered architecture of the
[`layered-api`](examples/layered-api) example:

```text
Controller  ─ HTTP: routing, extraction, validation, status codes
    │
Service     ─ business rules, domain errors
    │
Repository  ─ data access behind a trait, swappable implementations
```

## Configuration

ForgeApi loads layered configuration with `forgeapi::config`. `Config::load()` reads
the conventional sources, from lowest to highest precedence:

1. `forge.toml`, `forge.yaml`, `forge.yml` or `forge.json`,
2. the active profile's overlay, such as `forge.production.toml`,
3. environment variables prefixed with `FORGE_`, using `__` for nesting:
   `FORGE_SERVER__PORT=8080` sets `server.port`.

The profile comes from `FORGE_PROFILE` and defaults to `development`. A `.env` file is
read too, without modifying the process environment.

```toml
# forge.toml
[server]
host = "0.0.0.0"
port = 3000
request_timeout = 30   # seconds, 0 disables
body_limit = 2097152   # bytes

[database]
url = "${DATABASE_URL}"                # required environment variable
max_connections = "${DB_POOL:-20}"     # with a default

[logging]
level = "info"
format = "json"
```

```rust
#[derive(Debug, Deserialize)]
struct DatabaseSettings {
    url: Secret<String>, // prints as [REDACTED]
    max_connections: u32,
}

#[tokio::main]
async fn main() -> ForgeResult<()> {
    let config = Config::load()?;
    forgeapi::logging::init_from_config(&config)?;
    let database: DatabaseSettings = config.get("database")?;

    let mut app = ForgeApp::from_config(config)?; // applies [server]
    app.get("/health", || async { "OK" });
    app.run().await                               // binds server.host:server.port
}
```

Values from the environment are strings, so typed reads convert them: `"8080"` reads as
a `u16`, `"true"` as a `bool` and `"a,b"` as a `Vec<String>`. Handlers can read the
configuration with `State<Config>`.

Use `Config::builder()` for full control over sources, defaults, overrides, required
keys and validation:

```rust
use forgeapi::config::{Config, ConfigError};

let config = Config::builder()
    .defaults(AppSettings::default())
    .file("config/app.toml")
    .optional_file("config/app.{profile}.yaml")
    .env_file(".env")
    .env_prefix("APP")
    .set("server.port", 8080)
    .require("database.url")
    .validate(|config| match config.get::<u32>("database.max_connections")? {
        0 => Err(ConfigError::validation("database.max_connections must be positive")),
        _ => Ok(()),
    })
    .build()?;
```

Configuration errors name the file, line, key or variable at fault but never include
values. `Config`'s `Debug` output lists keys only, so secrets never reach logs.

### Programmatic settings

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

## Logging

ForgeApi logs through [`tracing`](https://docs.rs/tracing).
`forgeapi::logging::init_from_config` installs a subscriber configured by the
`[logging]` section: `level` accepts any `tracing` filter such as
`info,my_app=debug`, `RUST_LOG` takes precedence, and `format` is `pretty`, `compact`
or `json`. Combined with `Logger` and `RequestIdMiddleware`, every log line emitted
while handling a request carries its request ID:

```json
{"timestamp":"2026-12-22T13:36:25.613Z","level":"INFO","message":"request completed","status":201,"route":"/api/v1/users","latency_ms":0.5,"remote_addr":"127.0.0.1:51701","error_code":"-","target":"forgeapi_middleware::logger","span":{"method":"POST","path":"/api/v1/users","request_id":"fa6dac75-a2da-46f8-89be-4397962d2667","name":"request"}}
```

The `logging` and `yaml` features are enabled by default and can be disabled with
`default-features = false`.

## Testing

A finalized application is a `ForgeService`, which can process requests in-process
without a TCP listener. Register in-memory or fake implementations of your services
to test controllers in isolation:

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
| [`forgeapi-controller`](crates/forgeapi-controller) | Handlers, extractors and controllers |
| [`forgeapi-middleware`](crates/forgeapi-middleware) | Middleware engine and built-in middleware |
| [`forgeapi-di`](crates/forgeapi-di) | Dependency injection container |
| [`forgeapi-validation`](crates/forgeapi-validation) | Request validation rules |
| [`forgeapi-config`](crates/forgeapi-config) | Layered configuration management |
| [`forgeapi-serializer`](crates/forgeapi-serializer) | JSON serialization |
| [`forgeapi-http`](crates/forgeapi-http) | Hyper-based HTTP transport |

```mermaid
flowchart TD
    Facade[forgeapi] --> HTTP[forgeapi-http]
    Facade --> Router[forgeapi-router]
    Facade --> Controller[forgeapi-controller]
    Facade --> Middleware[forgeapi-middleware]
    Facade --> Config[forgeapi-config]
    Middleware --> Context
    Config --> Error
    Controller --> Context[forgeapi-context]
    Controller --> Serializer[forgeapi-serializer]
    Controller --> Middleware
    Controller --> DI[forgeapi-di]
    Controller --> Validation[forgeapi-validation]
    DI --> Error
    Validation --> Error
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
    participant Global as Global middleware
    participant Router
    participant Route as Controller, group + route middleware
    participant Handler

    Client->>Transport: HTTP request
    Transport->>Kernel: Request + RemoteAddr
    Kernel->>Global: RequestContext (timeout + panic isolation)
    Global->>Router: lookup(method, path)
    Router-->>Global: 404 / 405 when nothing matches
    Router->>Route: matched endpoint + path params
    Route->>Handler: RequestContext
    Note over Handler: extractors run, services are resolved<br/>from the request scope, payloads validated
    Handler-->>Route: IntoResponse
    Route-->>Global: Response
    Global-->>Kernel: Response
    Note over Kernel: error responses pass through<br/>the error handler
    Kernel-->>Transport: Response
    Transport-->>Client: HTTP response
```

The core crates never depend on optional modules, the dependency graph is acyclic, and
each crate is tested independently.

## Examples

| Example | Description | Run |
|---|---|---|
| [`hello-world`](examples/hello-world) | The v0.1.0 milestone API | `cargo run -p hello-world` |
| [`crud-api`](examples/crud-api) | Users CRUD with route groups, built-in and custom middleware, validation, `forge.toml` configuration, profiles and an injected API key | `cargo run -p crud-api` |
| [`layered-api`](examples/layered-api) | A library catalog in layers: repositories behind traits, services, controllers, dependency injection, validated DTOs, domain errors and a centralized error handler | `cargo run -p layered-api` |

## Roadmap

| Version | Milestone | Highlights | Status |
|---|---|---|---|
| `v0.1.0` | Foundation | Workspace, kernel, HTTP transport, routing, context, handlers, JSON, errors | ✅ Done |
| `v0.2.0` | Core developer experience | Middleware engine, route groups, configuration, structured logging, request ID | ✅ Done |
| `v0.3.0` | Application layer | Controllers, dependency injection, request validation, centralized errors | ✅ Done |
| `v0.4.0` | Database | PostgreSQL adapter, pooling, transactions, query builder, migrations | 🚧 Next |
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
