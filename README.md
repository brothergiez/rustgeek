<div align="center">

# RustGeek

**A native, modular, async-first REST API framework for Rust.**

*Build fast. Build safe. Build with Rust.*

[![CI](https://github.com/brothergiez/rustgeek/actions/workflows/ci.yml/badge.svg)](https://github.com/brothergiez/rustgeek/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/rustgeek.svg)](https://crates.io/crates/rustgeek)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust 1.100+](https://img.shields.io/badge/rust-1.100%2B-orange.svg)](https://www.rust-lang.org)
[![Edition 2024](https://img.shields.io/badge/edition-2024-informational.svg)](https://doc.rust-lang.org/edition-guide/rust-2024/)

</div>

---

RustGeek combines the productivity of full-featured backend frameworks such as Laravel,
NestJS and ASP.NET Core with Rust's memory safety, type system and performance.

The routing engine, request context, handler system, middleware and application kernel
are implemented natively. RustGeek is **not** built on Axum, Actix Web, Rocket, Warp or
Tower. It relies only on mature low-level infrastructure: [Tokio](https://tokio.rs) for
async I/O, [Hyper](https://hyper.rs) for the HTTP protocol and
[Serde](https://serde.rs) for serialization.

> **Status:** `v1.2.4`. The public API is [stable](docs/stability.md): upgrading
> within `1.x` does not break your code.

## Design philosophy

RustGeek is a full-featured REST framework whose core stays small, explicit and
independent of optional services. The same rules shape the public API and the
request path.

| Principle | What it means in RustGeek |
|---|---|
| Native | Routing, request context, handlers, middleware and the kernel are RustGeek's own. Tokio, Hyper and Serde are the low-level infrastructure. |
| Async first | Request handling is non-blocking. Handlers are `async fn`s, and the server drains in-flight requests on shutdown. |
| Type safety | Extractors, validation and dependency injection fail from types, before or as the handler runs. |
| Modular | Databases, auth, jobs and adapters are optional features. The core crates do not depend on them. |
| Secure by default | Server errors hide internals. Passwords, tokens, CORS and rate limits have safe defaults. |
| Observable | Each request can carry a request id, structured logs and metrics. |
| Explicit ownership | Shared state and services are registered with a lifetime: instance, singleton, request scope or transient. |
| Stable surface | The public API follows Semantic Versioning from `1.0.0`. |

```mermaid
flowchart TB
    Client[HTTP client]

    subgraph Core["Core"]
        Transport[rustgeek-http]
        Kernel[GeekApp kernel]
        Router[Router]
        Middleware[Middleware]
        Handler[Handler and extractors]
    end

    subgraph App["Application layer"]
        Controller[Controllers]
        DI[Dependency injection]
        Validation[Validation]
        Service[Your services]
    end

    subgraph Optional["Optional features"]
        Auth[Auth and sessions]
        Database[Database]
        Jobs[Jobs and cache]
        Adapters[Mail, search, cloud and others]
    end

    Client --> Transport --> Kernel --> Middleware --> Router --> Handler
    Handler --> Controller
    Controller --> DI
    Controller --> Validation
    Controller --> Service
    Service --> Database
    Service --> Jobs
    Service --> Adapters
    Middleware --> Auth
```

The same split appears in a generated project:

```mermaid
flowchart TD
    Controller["Controller: HTTP, extraction, validation, status codes"]
    Service["Service: business rules and domain errors"]
    Repository["Repository: data access behind a trait"]

    Controller --> Service --> Repository
```

### Technical flow

`GeekApp::listen` binds the address, finalizes the application, and then
accepts connections. Finalizing builds the dependency container. A missing
dependency or a cycle fails startup. Singletons are created at that point.

```mermaid
flowchart TD
    Start[GeekApp::new] --> Register[Register state, services, middleware and routes]
    Register --> Bind[Bind the listen address]
    Bind --> Finalize[Build and validate the container]
    Finalize --> Graph{Dependency graph valid?}
    Graph -->|No| Fail[Startup error]
    Graph -->|Yes| Serve[Accept connections]
    Serve --> Shutdown[Shutdown signal]
    Shutdown --> Drain[Finish in-flight requests]
```

A request then moves through the transport and the kernel:

```mermaid
sequenceDiagram
    participant Client
    participant Transport as rustgeek-http
    participant Kernel as GeekService
    participant Global as Global middleware
    participant Router
    participant Route as Group and route middleware
    participant Handler

    Client->>Transport: HTTP request
    Transport->>Kernel: Request and RemoteAddr
    Kernel->>Kernel: Canonicalize the path
    alt Path contains ., .. or bad encoding
        Kernel->>Kernel: 400 INVALID_PATH, no global middleware
    else Path is usable
        Kernel->>Kernel: RequestContext, body limit and deadline
        Kernel->>Global: Outer pipeline with timeout and panic isolation
        Global->>Router: lookup(method, path)
        alt No route
            Router-->>Global: 404, or the fallback handler
        else Path matches, method does not
            Router-->>Global: 405 and Allow, or automatic OPTIONS
        else Route matches
            Router->>Route: Path params and matched route
            Route->>Handler: RequestContext
            Handler->>Handler: Extractors in argument order
            Handler->>Handler: Inject creates the request scope on first use
            Handler->>Handler: Valid runs validation rules
            Handler-->>Route: IntoResponse
            Route-->>Global: Response
        end
        Global-->>Kernel: Response
    end
    Kernel->>Kernel: Error handler, if the response carries ErrorInfo
    Kernel-->>Transport: Response
    Transport-->>Client: HTTP response
```

1. The transport accepts the connection and calls the kernel. It does not route.
2. The kernel rewrites the path into one spelling. `.`, `..` and broken
   encoding become `400 INVALID_PATH` before global middleware runs.
3. Global middleware wraps every request with a usable path, including `404`
   and `405`. The default request timeout is 30 seconds. The route is held to
   that deadline, and global middleware gets one extra second so it still sees
   the timeout response.
4. A matched route runs group middleware, then route middleware, then the
   handler. Extractors run in argument order. The first `Inject` creates the
   request scope.
5. After middleware returns, every error response passes through the error
   handler once. A `5xx` body shows only the generic status text.

```mermaid
flowchart TD
    Failure[Framework, extractor, database or handler failure] --> GeekError[GeekError]
    GeekError --> Kind{Status}
    Kind -->|4xx| ClientError[JSON with status, code and message]
    Kind -->|5xx| Sanitize[Generic message only, details stay in the logs]
    ClientError --> HandlerHook{Error handler registered?}
    Sanitize --> HandlerHook
    HandlerHook -->|Yes| Custom[Application shapes the response]
    HandlerHook -->|No| Response[Default JSON error response]
    Custom --> Response
```

```mermaid
flowchart TD
    Controller[Controller or handler] --> Inject[Inject service]
    Inject --> Scope[Request scope, created on first use]
    Scope --> Lifetime{Lifetime}
    Lifetime -->|Instance or singleton| App[Shared for the process]
    Lifetime -->|Scoped| Request[Created once for this request]
    Lifetime -->|Transient| Fresh[Created on every resolve]
    App --> Ready[Service ready for the handler]
    Request --> Ready
    Fresh --> Ready
```

The longer walkthrough, including the error-code table and what the core
refuses to own, is in [Design philosophy](docs/wiki/Design-Philosophy.md).

## Table of contents

- [Design philosophy](#design-philosophy)
- [Features](#features)
- [Quick start](#quick-start)
- [Command line tool](#command-line-tool)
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
- [OpenAPI](#openapi)
- [Databases](#databases)
- [Caching](#caching)
- [Background jobs](#background-jobs)
- [Kafka](#kafka)
- [RabbitMQ](#rabbitmq)
- [Mail, search, login and other services](#mail-search-login-and-other-services)
- [Server-sent events and WebSockets](#server-sent-events-and-websockets)
- [Uploads and file storage](#uploads-and-file-storage)
- [Security](#security)
- [Configuration](#configuration)
- [Logging](#logging)
- [Observability](#observability)
- [Testing](#testing)
- [Architecture](#architecture)
- [Performance](#performance)
- [Deployment and documentation](#deployment-and-documentation)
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
- **Consistent errors**: one `GeekError` type, a stable JSON error format, and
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
- **Databases**: SQL-first access to PostgreSQL, MySQL, SQL Server and SQLite
  with native drivers, connection pooling, a query builder, transactions and
  versioned migrations, plus a MongoDB adapter. Constraint violations become
  `409`/`404` responses.
- **Security**: Argon2id passwords, JWT, rotating refresh tokens, route guards,
  role-based access control, API keys, CORS and rate limiting.
- **Layered configuration**: TOML, YAML, JSON, `.env` files and environment
  variables, with profiles, validation, `${VAR}` secret injection and redacted secrets.
- **Structured logging**: `tracing` spans per request, in pretty, compact or JSON format.
- **Observability**: Prometheus metrics and liveness and readiness endpoints.
- **Production safeguards**: request body limits, request timeouts, panic
  isolation, connection limits, header read timeouts and graceful shutdown.
- **HTTP/1.1 and HTTP/2** through Hyper, over TLS if wanted, with automatic `HEAD`
  and `OPTIONS` handling.
- **Developer tooling**: the `geek` CLI scaffolds projects, generates code and runs
  migrations; derive and attribute macros remove boilerplate.
- **OpenAPI 3.1**: documents generated from your types, served with Swagger UI.
- **Caching**: in memory or Redis, with TTLs, namespaces, invalidation and response
  caching middleware.
- **Background jobs**: typed jobs with retries, delays, timeouts and failed job
  storage on memory, database or Redis queues, and interval or cron scheduling.
- **Kafka**: an optional producer and consumer for events on one topic partition.
- **RabbitMQ**: an optional publisher and consumer for one queue.
- **Services**: outbound HTTP, SMTP mail, Meilisearch and Elasticsearch, Google
  and GitHub login, SQS, Pub/Sub and Service Bus, Firebase push, Stripe, Xendit,
  and OTLP export for Datadog, New Relic and similar collectors.
- **Realtime**: server-sent events and WebSockets that end cleanly on shutdown.
- **GraphQL**: queries, mutations and subscriptions that Apollo Client can call.
- **Uploads and files**: streaming multipart and file storage on disk, S3,
  Azure Blob or Google Cloud Storage.
- **Testable by design**: drive the full application in-process, without a TCP socket.
- **Modular workspace**: each concern lives in its own crate behind a single facade.

## Quick start

Add RustGeek from crates.io:

```toml
[dependencies]
rustgeek = "=1.2.4"
serde = { version = "1", features = ["derive"] }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

Write your first API:

```rust
use rustgeek::prelude::*;

#[derive(Serialize)]
struct HelloResponse {
    message: String,
}

async fn health() -> &'static str {
    "RustGeek is running"
}

async fn hello(Path(name): Path<String>) -> GeekResult<Json<HelloResponse>> {
    Ok(Json(HelloResponse {
        message: format!("Hello, {}!", name),
    }))
}

#[tokio::main]
async fn main() -> GeekResult<()> {
    let mut app = GeekApp::new();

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

## Command line tool

`geek` creates projects and works on them:

```bash
cargo install rustgeek-cli --version 1.2.5

geek new my-api
cd my-api
geek serve                        # http://127.0.0.1:3000/health and /docs

geek make:controller UserController
geek make:service UserService
geek make:migration create_users
DATABASE_URL=postgres://app:secret@localhost/app geek migrate
geek routes
geek test
```

A new project is laid out in layers, with a test that runs the application in
process:

```text
my-api/
├── Cargo.toml  geek.toml  .env.example  README.md
├── migrations/
├── tests/api.rs
└── src/
    ├── main.rs  lib.rs  app.rs  routes.rs
    ├── controllers/  services/  repositories/
    ├── models/  requests/  middleware/
    └── config/
```

| Command | What it does |
|---|---|
| `geek new <name>` | Creates a project; `--path <checkout>` depends on a local RustGeek |
| `geek serve`, `build`, `test`, `check` | Runs the matching cargo command; extra arguments are passed on |
| `geek make:controller`, `make:service`, `make:model`, `make:middleware` | Creates the file and registers it above the `// geek:...` comments |
| `geek make:migration <name>` | Creates the up and down scripts of a migration |
| `geek migrate`, `migrate:status`, `migrate:rollback` | Applies, lists and reverts migrations (PostgreSQL, MySQL) |
| `geek make:seed <name>` | Creates `seeds/<name>.sql` |
| `geek seed` | Runs every seed; `geek seed users` runs one seed |
| `geek make:job <name>` | Creates a job and registers it with the worker |
| `geek queue:work` | Runs the application worker |
| `geek queue:failed`, `queue:retry`, `queue:forget` | Lists, retries and deletes failed jobs |
| `geek routes` | Lists every route with its name and whether it needs authentication |
| `geek openapi:generate` | Writes `openapi.json` |

The migration commands are also available as `geek migrate create|up|status|rollback`.
`routes` and `openapi:generate` build the application and run it with
`RUSTGEEK_INTROSPECT` set, so `run()` reports the routes instead of listening.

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
- Paths are canonicalized before anything sees them: `//%61dmin/` reaches
  middleware and handlers as `/admin`. Paths with `.` or `..` segments or broken
  percent-encoding are rejected with `400`.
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
) -> GeekResult<Json<Vec<Post>>> {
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
| `Result<T, GeekError>` | any extractor, with the error | never fails |

### Custom extractors

```rust
struct ApiKey(String);

impl FromContext for ApiKey {
    async fn from_context(ctx: &mut RequestContext) -> GeekResult<Self> {
        ctx.header("x-api-key")
            .map(|key| ApiKey(key.to_owned()))
            .ok_or_else(|| GeekError::unauthorized("Missing API key"))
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
| `GeekError` | a JSON error document |

```rust
async fn create_user(Json(input): Json<NewUser>) -> GeekResult<(StatusCode, Json<User>)> {
    let user = users::create(input).await?;
    Ok((StatusCode::CREATED, Json(user)))
}
```

## Error handling

All failures, whether raised by the framework, extractors or your own code, are
`GeekError`s and render the same way:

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
GeekError::not_found("User 42 does not exist");
GeekError::validation("Request validation failed").with_details(field_errors);
GeekError::new(StatusCode::IM_A_TEAPOT, "TEAPOT", "Short and stout");
GeekError::from_error(io_error); // 500 that keeps the cause for logs only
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

Map your own error types into `GeekError` with `From`, so `?` works everywhere:

```rust
impl From<OrderError> for GeekError {
    fn from(error: OrderError) -> Self {
        match error {
            OrderError::NotFound(id) => GeekError::not_found(format!("Order {id} not found")),
            OrderError::AlreadyPaid => GeekError::conflict("The order is already paid"),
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
use rustgeek::middleware::{Logger, RequestIdMiddleware, SecurityHeaders};

app.middleware(RequestIdMiddleware::new())          // x-request-id in and out
    .middleware(Logger::new().skip_path("/health")) // one structured event per request
    .middleware(SecurityHeaders::new());            // nosniff, frame denial, CSP, ...
```

| Middleware | Behaviour |
|---|---|
| `RequestIdMiddleware` | Reuses a well-formed incoming `x-request-id` or generates a UUID v4, exposes it through the `RequestId` extractor and echoes it in the response. |
| `Logger` | Runs each request in a `tracing` span with method, path and request ID, then logs status, route, latency, client address and error code: `ERROR` for `5xx`, `WARN` for `4xx`, `INFO` otherwise. |
| `SecurityHeaders` | Adds `X-Content-Type-Options`, `X-Frame-Options`, `Referrer-Policy`, `Content-Security-Policy` and cross-origin policies without overriding handler headers; HSTS is opt-in. |
| `Cors` | Answers preflight requests and adds CORS headers for the origins you list. See [Security](#cors). |
| `RateLimit` | Limits requests per client, answering `429`. See [Security](#rate-limiting). |
| `CrossOriginProtection` | Rejects cross-site state changes made by browsers. See [Security](#security). |
| `Metrics` | Counts requests, durations and errors. See [Observability](#observability). |
| `BodyLimit` | Gives some routes a different request body limit. |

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

async fn create_user(Valid(Json(input)): Valid<Json<CreateUser>>) -> GeekResult<Json<User>> {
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

The same rules can be derived from attributes. Error keys follow serde's `rename`
and `rename_all`:

```rust
#[derive(Deserialize, Validate)]
struct CreateUser {
    #[validate(required, length(min = 3, max = 50))]
    name: String,
    #[validate(required, email)]
    email: String,
    #[validate(range(min = 18, max = 120))]
    age: u8,
    #[validate(url)]
    website: Option<String>,
    #[validate(length(max = 5), each(required, length(max = 20)))]
    tags: Vec<String>,
}
```

Also available: `one_of("a", "b")`, `matches(predicate, message = "..")`,
`custom = function`, `nested`, `message = ".."` after any rule, and
`#[validate(custom = function)]` on the struct for cross-field rules.

## Dependency injection

Register services on the application's container. Factories declare their
dependencies as arguments, and the container builds them in the right order:

```rust
use std::sync::Arc;

let mut app = GeekApp::new();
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

`#[derive(Injectable)]` writes that implementation for you, resolving every field
from the container (fields marked `#[inject(default)]` use `Default`):

```rust
#[derive(Injectable)]
struct UserService {
    users: Arc<dyn UserRepository>,
    mailer: Arc<Mailer>,
}
```

The container is validated when the application starts: missing dependencies,
circular dependencies (reported with the full cycle) and singletons that would capture
request-scoped services fail fast with a descriptive error. Use `Option<Arc<T>>` for
optional dependencies and `try_register` for fallible factories. With
`GeekApp::from_config`, the `Config` itself is injectable, so typed settings can be
registered as services.

## Controllers

A controller groups related routes under a prefix. It is constructed per request by
the container, so its fields are its services. `#[controller]` declares it and
`#[routes]` registers the methods of its `impl` block:

```rust
#[controller("/api/v1/users")]
struct UserController {
    users: Arc<UserService>,
}

#[routes]
impl UserController {
    #[get]
    async fn index(&self) -> Json<Vec<User>> {
        Json(self.users.list())
    }

    #[get("/:id<uint>", name = "users.show")]
    async fn show(&self, Path(id): Path<u64>) -> GeekResult<Json<User>> {
        Ok(Json(self.users.get(id)?))
    }

    #[post(middleware = require_api_key())]
    async fn store(
        &self,
        Valid(Json(input)): Valid<Json<CreateUser>>,
    ) -> GeekResult<(StatusCode, Json<User>)> {
        Ok((StatusCode::CREATED, Json(self.users.create(input)?)))
    }
}

app.controller::<UserController>();
```

Methods take `&self` or `self: Arc<Self>`. `#[controller(..., middleware = expr)]`
adds middleware to every route.

The macros are optional. They expand to the `Controller` trait, which can be written
by hand:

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

    async fn show(self: Arc<Self>, Path(id): Path<u64>) -> GeekResult<Json<User>> {
        Ok(Json(self.users.get(id)?))
    }

    async fn store(
        self: Arc<Self>,
        Valid(Json(input)): Valid<Json<CreateUser>>,
    ) -> GeekResult<(StatusCode, Json<User>)> {
        Ok((StatusCode::CREATED, Json(self.users.create(input)?)))
    }
}

app.controller::<UserController>();
```

Together with services and repositories this gives the layered architecture of the
[`layered-api`](examples/layered-api) example:

```mermaid
flowchart TD
    Controller["Controller: HTTP, extraction, validation, status codes"]
    Service["Service: business rules and domain errors"]
    Repository["Repository: data access behind a trait"]

    Controller --> Service --> Repository
```

## OpenAPI

Enable the `openapi` feature and describe the API once:

```toml
rustgeek = { version = "=1.2.4", features = ["openapi"] }
rustgeek-openapi = "=1.2.1"
```

```rust
#[derive(Deserialize, Validate, ApiSchema)]
struct CreateUser {
    /// Shown on the profile page.
    #[validate(required, length(max = 50))]
    name: String,
    #[validate(email)]
    email: String,
}

#[derive(Serialize, ApiSchema)]
struct User {
    id: u64,
    name: String,
}

#[controller("/api/v1/users", tag = "Users")]
struct UserController;

#[routes]
impl UserController {
    /// Register a user.
    #[post(status = 201, errors(409 = "The email is already registered"))]
    async fn store(
        &self,
        Valid(Json(input)): Valid<Json<CreateUser>>,
    ) -> GeekResult<(StatusCode, Json<User>)> {
        Ok((StatusCode::CREATED, Json(User { id: 1, name: input.name })))
    }
}

app.openapi(OpenApi::new("Users", "1.0.0").bearer_auth());
app.controller::<UserController>();
```

The document is served at `/openapi.json` and Swagger UI at `/docs`.

- **Schemas** follow serde attributes, `///` comments and `#[validate]` rules.
  `#[schema(description, format, example, with)]` refines a field.
- **Routes** declared with `#[routes]` are described by their argument and return
  types and doc comments, refined by `summary`, `description`, `status`, `tag`,
  `operation_id`, `errors(..)`, `deprecated`, `hidden`, `secured` and `public`.
- **Other routes** are listed too; add details with
  `.doc(OperationDoc::new().summary("..").output::<Json<User>>())`.
- **Security**: routes behind `Authenticate` or `Require` are marked as protected.
  Declare the scheme with `bearer_auth()` or `api_key("x-api-key")`, and use
  `secured` for custom authentication.

Swagger UI is loaded from a CDN with integrity hashes. Use `without_docs()` to serve
only the document, for example in production.

## Databases

RustGeek is SQL-first: you write SQL, or build it with a small query builder, and
rows decode into your own `serde` types. Drivers are native (`tokio-postgres`,
`mysql_async`, `tiberius` and `rusqlite`), pooling and transactions are
RustGeek's own, and the core framework never depends on them. Enable what you
need:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["postgres"] }
rustgeek-database = "=1.2.0"
rustgeek-postgres = "=1.2.0"
# mysql, mssql, sqlite, and mongodb pin their own driver crate the same way.
```

### Connecting

The `[database]` section configures the pool. The URL is a secret and never
appears in logs:

```toml
[database]
url = "${DATABASE_URL}"        # postgres://…, mysql://…, mssql://… or sqlite:…, see TLS below
max_connections = 10
min_connections = 1
acquire_timeout = 30           # seconds
idle_timeout = 600             # seconds, 0 keeps idle connections
max_lifetime = 1800            # seconds, 0 never recycles connections
slow_query_threshold = 1000    # milliseconds, slower queries are logged as warnings
```

```rust
use rustgeek::database::{self, Database, DatabaseSettings};

let settings: DatabaseSettings = config.get_or_default("database")?;
let db = database::connect(&settings).await?; // driver chosen by the URL scheme

app.services().instance(db); // inject Arc<Database> into services and handlers
```

`Database` is cheap to clone. Connections are checked before reuse, recycled
after `max_lifetime`, and a request waiting longer than `acquire_timeout` fails
with `503 Service Unavailable`.

**TLS to the database.** Over an untrusted network, require it in the URL, which
also verifies the server's certificate:

| Database | Require TLS | Private authority |
|---|---|---|
| PostgreSQL | `?sslmode=require` | `?sslrootcert=/path/to/ca.pem` |
| MySQL | `?require_ssl=true` | `?ssl_ca=/path/to/ca.pem` |
| SQL Server | encrypted by default | `?trust_server_certificate=true` for a self-signed certificate |
| MongoDB | `?tls=true` | `?tlsCAFile=/path/to/ca.pem` |

PostgreSQL encrypts by default when the server offers it, without verifying;
MySQL does not encrypt by default.

### Queries

Statements use the database's placeholders (`$1` for PostgreSQL, `?` for MySQL
and SQLite, `@P1` for SQL Server).
Rows decode by column name into any `Deserialize` type, by position into tuples,
or into a scalar:

```rust
#[derive(Deserialize, Serialize)]
struct User {
    id: i64,
    email: String,
    created_at: String,
}

let user: User = db
    .query("SELECT id, email, created_at FROM users WHERE id = $1")
    .bind(id)
    .fetch_one()          // DbError::NotFound when there is no row
    .await?;

let users: Vec<User> = db.query("SELECT * FROM users").fetch_all().await?;
let maybe: Option<User> = db.query("…").bind(id).fetch_optional().await?;
let count: i64 = db.query("SELECT count(*) FROM users").fetch_one().await?;

let result = db.sql("UPDATE users SET active = false WHERE last_seen < $1")
    .bind("2026-01-01")
    .execute()
    .await?;
println!("{} rows deactivated", result.rows_affected());
```

Values are bound, never interpolated. With PostgreSQL, a string binds to `uuid`,
`numeric`, `date`, `timestamptz`, `inet` or enum parameters, and those types decode
to their canonical text form (`2026-12-22T14:00:26.5Z`); `json`/`jsonb` columns
decode into nested structs and arrays into `Vec`s.

### Query builder

The builder renders parameterized SQL for the pool's dialect and quotes
identifiers:

```rust
use rustgeek::database::{Delete, Insert, Order, Select, Update, col};

let page: Vec<User> = db
    .query(
        Select::from("users")
            .columns(["id", "email", "created_at"])
            .filter(col("active").eq(true).and(col("email").like("%@example.com")))
            .order_by("created_at", Order::Desc)
            .limit(20)
            .offset(40),
    )
    .fetch_all()
    .await?;

let user: User = db
    .query(Insert::into("users").value("email", email).returning(["id", "email", "created_at"]))
    .fetch_one()
    .await?;

db.sql(Update::table("users").set("email", new_email).set_raw("updated_at", "now()")
        .filter(col("id").eq(id)))
    .execute()
    .await?;

db.sql(Delete::from("sessions").filter(col("expires_at").lt("2026-12-22")))
    .execute()
    .await?;
```

Conditions combine with `and`, `or`, `not`, `Expr::all` and `Expr::any`, and
include `ne`, `lt`, `lte`, `gt`, `gte`, `like`, `is_null`, `is_in`, `between`
and raw fragments (`Expr::raw("? = ANY(tags)", [tag.into()])`). `UPDATE` and
`DELETE` refuse to run without a filter unless you call `.all_rows()`.

### Transactions

```rust
let order_id: i64 = db
    .transaction(|tx| Box::pin(async move {
        let id: i64 = tx
            .query("INSERT INTO orders (user_id) VALUES ($1) RETURNING id")
            .bind(user_id)
            .fetch_one()
            .await?;
        tx.sql("DELETE FROM cart_items WHERE user_id = $1").bind(user_id).execute().await?;
        Ok::<_, DbError>(id)
    }))
    .await?;
```

The closure commits on `Ok` and rolls back on `Err`. `db.begin()` returns a
`Transaction` with explicit `commit()` and `rollback()`; dropping it without
committing rolls back.

### Errors

`DbError` converts into `GeekError`, so `?` works in handlers. Database
messages stay in the logs; clients get a stable error:

| `DbError` | Response |
|---|---|
| `NotFound` (from `fetch_one`) | `404 NOT_FOUND` |
| Unique violation | `409 CONFLICT` |
| Foreign key violation | `409 CONFLICT` |
| Pool timed out or closed | `503 DATABASE_UNAVAILABLE` |
| Anything else | `500 DATABASE_ERROR`, message hidden |

Inspect errors to answer more precisely, for example
`if error.is_unique_violation() { … }` or `error.constraint_kind()`.

### Migrations

Migrations are versioned SQL files:

```text
migrations/
├── 20261222090000_create_users.up.sql
├── 20261222090000_create_users.down.sql
└── 20261222093000_add_user_roles.up.sql
```

```rust
use rustgeek::database::Migrator;

let migrator = Migrator::from_dir("migrations")?;
migrator.run(&db).await?;               // apply pending migrations
migrator.rollback(&db, 1).await?;       // revert the latest one
for status in migrator.status(&db).await? {
    println!("{} {} {}", status.version(), status.name(), status.state());
}
Migrator::create("migrations", "add_user_roles")?; // new timestamped up/down pair
```

Applied migrations are recorded with a checksum in `geek_migrations`, so an
edited or deleted migration stops the run instead of drifting silently. A
database lock prevents two instances from migrating at once. On PostgreSQL each
migration runs in a transaction (opt out with a `-- geek:no-transaction` line,
for example for `CREATE INDEX CONCURRENTLY`); MySQL commits DDL implicitly.
Migrations can also be embedded with `Migration::new(version, name, include_str!(…))`.

### Seeds

Seeds are SQL files in `seeds/`, run in file-name order. A seed can run again,
so make the inserts safe to repeat.

```text
seeds/
├── 01_users.sql
└── 02_posts.sql
```

```bash
geek make:seed users
geek seed
geek seed users
```

```rust
use rustgeek::database::Seeder;

Seeder::from_dir("seeds")?.run(&db).await?;
```

Each seed runs in a transaction.

### MongoDB

The `mongodb` feature wraps the official driver with the same conventions:

```rust
use rustgeek::database::mongodb::{Mongo, bson::doc};

let mongo = Mongo::connect(settings.url.expose(), settings.pool_options()).await?;
let users = mongo.collection::<User>("users");

users.insert_one(&user).await?;                         // duplicate key → 409
let ana = users.get(doc! { "email": "ana@example.com" }).await?; // missing → 404
let page = users.find(doc! {}).sort(doc! { "name": 1 }).limit(20).fetch_all().await?;
```

See [`tasks-api`](examples/tasks-api) for a complete database-driven API.

## Caching

The `cache` feature adds a typed cache over a `CacheStore`: `Cache::memory()` needs
nothing, and the `redis` feature shares one between instances.

```rust
use std::time::Duration;
use rustgeek::cache::{Cache, CacheResponses};

let cache = Cache::memory();                    // LRU, 10,000 entries
let users = cache.namespaced("users");

users.set_for("42", &user, Duration::from_secs(60)).await?;
let found: Option<User> = users.get("42").await?;
users.delete("42").await?;

// Compute once, then answer from the cache. Errors are not cached.
let report = cache
    .remember("report", Duration::from_secs(300), || build_report(&db))
    .await?;
```

`CacheResponses` answers repeated `GET` requests without running the handler:

```rust
let pages = CacheResponses::new(cache.clone(), Duration::from_secs(30));

app.group("/products", |products| {
    products.middleware(pages.clone());
    products.get("/", list_products);
});

pages.invalidate("/products").await?;           // after a write
```

It is conservative: requests carrying credentials (`Authorization`, `Cookie`,
`x-api-key`) bypass it, and only `200` responses without cookies or a private
`Cache-Control` are stored.

With Redis:

```rust
use rustgeek::redis::Redis;

let redis = Redis::connect("redis://127.0.0.1:6379").await?.prefix("my-api");
let cache = redis.cache();
let queue = redis.queue();
```

A `rediss://` URL connects over TLS.

## Background jobs

With the `jobs` feature, a job is a serializable type that says what to do and how
often to try:

```rust
use std::time::Duration;
use rustgeek::jobs::{BoxError, Job, JobContext, Queue, Worker};

#[derive(Serialize, Deserialize)]
struct SendWelcome {
    user_id: u64,
}

impl Job for SendWelcome {
    const NAME: &'static str = "send_welcome";
    const MAX_ATTEMPTS: u32 = 5;

    async fn handle(self, ctx: JobContext) -> Result<(), BoxError> {
        let mailer = ctx.resolve::<Mailer>()?; // from the service container
        mailer.welcome(self.user_id).await?;
        Ok(())
    }
}

let queue = Queue::memory();
queue.dispatch(&SendWelcome { user_id: 42 }).await?;
queue.dispatch_in(&SendWelcome { user_id: 7 }, Duration::from_secs(3600)).await?;

let service = app.into_service();
let worker = Worker::new(queue.clone())
    .services(service.container())
    .register::<SendWelcome>()
    .concurrency(8);
worker.run(rustgeek::lifecycle::shutdown_signal()).await;
```

A failed, panicking or timed out job is retried with exponential backoff, then
kept: `queue.failed(50)`, `queue.retry(id)` and `queue.forget(id)` manage them.
Return `Permanent::new(error)` to fail without retrying. Delivery is **at least
once**, so make jobs safe to repeat.

| Queue | Create it with | Jobs survive restarts | Shared between processes |
|---|---|---|---|
| Sync | `Queue::sync()` | the job runs during dispatch | no |
| Memory | `Queue::memory()` | no | no |
| PostgreSQL, MySQL 8 | `Queue::new(DatabaseQueue::new(db))` | yes | yes |
| Redis | `redis.queue()` | as Redis is configured | yes |
| SQS | `Queue::new(rustgeek::cloud::SqsQueue::new(sqs))` | yes | yes |

`DatabaseQueue` needs the `jobs` and `database` features and a table, created by
`install()`. A generated project selects the connection with `[queue]` and runs
the worker with `geek queue:work`. Workers can also run in the server process,
as above, or in a binary of their own.

### Scheduled tasks

```rust
use rustgeek::jobs::Scheduler;

let scheduler = Scheduler::new()
    .single_instance(redis.cache()) // one instance runs each occurrence
    .every("heartbeat", Duration::from_secs(30), || async { Ok(()) })
    .cron("nightly-report", "0 2 * * mon-fri", move || {
        let queue = queue.clone();
        async move {
            queue.dispatch(&NightlyReport).await?;
            Ok(())
        }
    })?;
scheduler.run(rustgeek::lifecycle::shutdown_signal()).await;
```

Cron expressions have five fields and are in **UTC**. A task never overlaps with
itself. For work that must be retried, dispatch a job, as above.

## Kafka

The `kafka` feature adds a producer and a consumer for one topic partition.
Background jobs stay on the memory, database and Redis queues. Kafka is for
events that other services read.

```rust
use rustgeek::kafka::{Kafka, Outgoing, Start};

let kafka = Kafka::connect(["127.0.0.1:9092"]).await?;
let producer = kafka.producer("orders", 0).await?;
producer
    .send(Outgoing::json(&order)?.key(order.id.to_string()))
    .await?;

let mut consumer = kafka.consumer("orders", 0, Start::Earliest).await?;
while let Some(record) = consumer.next().await? {
    let order: Order = record.json()?;
    handle(order).await?;
    // Save `consumer.offset()` if a restart must continue after this record.
}
```

`Consumer::next` waits up to one second and returns `None` when no record
arrives. The client does not join consumer groups and does not store offsets in
Kafka. `Start::Latest` reads records written after the consumer starts, and
`Start::Offset` continues from an offset you saved. Broker errors become a
sanitized `500`; the details stay in the logs.

`Kafka::create_topic` creates a topic with replication factor 1, which suits a
single broker. On a cluster, create topics with the broker's own tools.

## RabbitMQ

The `rabbitmq` feature declares a queue, publishes a message and consumes it
with an acknowledgement. Background jobs stay on the memory, database and
Redis queues. RabbitMQ is for messages that another process reads.

```rust
use rustgeek::rabbitmq::{Outgoing, Rabbit};

let rabbit = Rabbit::connect("amqp://guest:guest@127.0.0.1:5672/%2f").await?;
rabbit.declare_queue("orders").await?;

let publisher = rabbit.publisher().await?;
publisher.publish("orders", Outgoing::json(&order)?).await?;

let mut consumer = rabbit.consumer("orders").await?;
while let Some(delivery) = consumer.next().await? {
    let order: Order = delivery.json()?;
    handle(order).await?;
    delivery.ack().await?;
}
```

Publishing uses the default exchange and the queue name as the routing key.
A delivery stays unacknowledged until `ack`. Broker errors become a sanitized
`500`; the details stay in the logs.

## Mail, search, login and other services

These adapters are optional features of the facade. Each one talks to one
service and returns a sanitized error when the call fails.

| Feature | Module | What it does |
|---|---|---|
| `graphql` | `rustgeek::graphql` | Serve GraphQL queries, mutations and subscriptions |
| `http-client` | `rustgeek::http_client` | Send outbound HTTP requests to another server |
| `mail` | `rustgeek::mail` | Send email over SMTP, or keep it in `MemoryMailer` |
| `meilisearch` | `rustgeek::search` | Index and search documents in Meilisearch |
| `elasticsearch` | `rustgeek::search` | Index and search documents in Elasticsearch or OpenSearch |
| `oauth` | `rustgeek::oauth` | Google and GitHub authorization-code login |
| `sqs` | `rustgeek::cloud` | Send and receive one SQS message |
| `pubsub` | `rustgeek::cloud` | Publish and pull one Pub/Sub message |
| `servicebus` | `rustgeek::cloud` | Send and receive one Service Bus message |
| `push` | `rustgeek::push` | Send one Firebase Cloud Messaging notification |
| `stripe` | `rustgeek::pay` | Create a payment intent and check the webhook signature |
| `xendit` | `rustgeek::pay` | Create an invoice and check the callback token |
| `telemetry` | `rustgeek::telemetry` | Export metrics as OTLP JSON |

```rust,ignore
let http = rustgeek::http_client::HttpClient::new()?;
let response = http
    .post("https://api.example.com/v1/charges")
    .bearer_auth("secret")
    .json(&serde_json::json!({ "amount": 15000 }))?
    .send()
    .await?;
let created: serde_json::Value = response.json()?;

let mailer = rustgeek::mail::SmtpMailer::starttls("smtp.example.com", 587, "apikey", "secret")?;
mailer.send(rustgeek::mail::Message::new(
    "noreply@example.com",
    "ana@example.com",
    "Welcome",
    "Thanks for signing up.",
)).await?;

let login = rustgeek::oauth::OAuthClient::google(client_id, client_secret, redirect_uri)?;
let url = login.authorize_url(&state);
let user = login.login(&code).await?;
```

OAuth returns the provider profile. Store `state` before the redirect and
create your own session after `login`. SQS can be the background job queue.
Pub/Sub and Service Bus stay message queues. SQLite URLs are `sqlite:app.db`, `sqlite:///var/lib/app.db` or
`sqlite::memory:`; a memory database needs `max_connections = 1`.

`OtlpExporter::datadog` and `OtlpExporter::new_relic` post the text from
`Metrics::render`. A custom collector uses `OtlpExporter::new`.

## Server-sent events and WebSockets

With the `realtime` feature:

```rust
use rustgeek::realtime::{Event, channel};

async fn progress() -> impl IntoResponse {
    let (events, stream) = channel(16);
    tokio::spawn(async move {
        for percent in [25, 50, 100] {
            let event = Event::new().name("progress").data(percent.to_string());
            if events.send(event).await.is_err() {
                break; // the client is gone
            }
        }
    });
    Sse::new(stream)
}

async fn echo(upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(|mut socket| async move {
        while let Some(Ok(message)) = socket.recv().await {
            if socket.send(message).await.is_err() {
                break;
            }
        }
    })
}

app.get("/progress", progress);
app.get("/ws", echo);
```

- **Origins:** any web page can open a WebSocket with the visitor's cookies, so
  only pages of the same host are accepted. Add others with `allow_origins`.
- **Limits:** messages are limited to 1 MiB, idle clients are pinged and dropped
  if they do not answer, and event streams send keep-alive comments.
- **Shutdown:** event streams are completed and WebSockets waiting in `recv` are
  closed with code `1001`, so a deployment does not hang on open connections.
  Upgraded connections still count towards `max_connections`.

WebSockets use HTTP/1.1.

## Uploads and file storage

With the `multipart` and `storage` features, uploads stream into a `Storage`
without being held in memory:

```rust
use rustgeek::middleware::BodyLimit;
use rustgeek::storage::{LocalStorage, Storage, unique_key};

async fn upload(
    State(storage): State<LocalStorage>,
    mut form: Multipart,
) -> GeekResult<String> {
    while let Some(field) = form.next_field().await? {
        if field.name() == Some("avatar") {
            // Never build the key from the client's file name.
            let name = field.safe_file_name().unwrap_or_default();
            let key = format!("avatars/{}", unique_key(&name));
            storage.put(&key, field.into_body()).await?;
            return Ok(key);
        }
    }
    Err(GeekError::bad_request("No avatar"))
}

app.state(LocalStorage::new("storage"));
// Larger than the default limit of 2 MiB, for this route only.
app.post("/avatar", upload).middleware(BodyLimit::new(10 * 1024 * 1024));
```

`storage.get(key)` returns the size and a streaming body, and can be returned from a
handler as a download. Keys that would leave the storage (`..`, absolute paths,
hidden files) are rejected, and a failed or cancelled upload leaves no partial
file. `MemoryStorage` suits tests. The `s3` feature stores files in Amazon S3
and in S3-compatible services such as MinIO, DigitalOcean Spaces and Aliyun OSS.
`azure` and `gcs` store files in Azure Blob Storage and Google Cloud Storage.
Each of those types implements `Storage`, so a handler does not change:

```rust
use rustgeek::storage::{S3Storage, Storage};

let storage = S3Storage::compatible(
    "http://127.0.0.1:9000",
    "uploads",
    "us-east-1",
    "minio",
    "minio-secret",
)?;
storage.put("avatars/42.png", body).await?;
```

## Security

CORS and rate limiting are built-in middleware. Authentication and authorization
come with the `auth` feature:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["auth"] }
rustgeek-auth = "=1.2.1"
```

### Passwords

```rust
use rustgeek::auth::PasswordHasher;

let passwords = PasswordHasher::new(); // Argon2id, 19 MiB, 2 iterations

let hash = passwords.hash(input.password).await?; // store this string

// Pass `None` for unknown accounts: it takes just as long and returns false.
let user = find_user(&input.email).await?;
let valid = passwords
    .verify(input.password, user.as_ref().map(|user| user.password_hash.as_str()))
    .await?;
```

Hashing runs on blocking threads, at most one per CPU core at a time, so login
bursts cannot exhaust memory or stall other requests. `needs_rehash` finds hashes
to upgrade when you raise the cost.

### Tokens and sessions

```toml
[auth]
secret = "${JWT_SECRET}"   # at least 32 bytes
issuer = "my-api"
access_ttl = 900           # seconds
refresh_ttl = 1209600      # idle lifetime of a session
session_ttl = 7776000      # maximum lifetime of a session
```

```rust
use rustgeek::auth::{AuthSettings, Claims};

let settings: AuthSettings = config.get_or_default("auth")?;
let tokens = settings.token_service()?;

// Login: a short-lived access token and a single-use refresh token.
let pair = tokens.issue(Claims::new(user.id.to_string()).role(&user.role)).await?;

// Refresh: rotates the refresh token and may reload the claims.
let pair = tokens
    .refresh_with(&request.refresh_token, |claims| async move { load_claims(&claims.sub).await })
    .await?;

tokens.revoke(&request.refresh_token).await?;  // log out
tokens.revoke_subject(&user_id).await?;        // log out everywhere
```

Refresh tokens are random and stored only as digests. Presenting a used one means
it was copied, so the whole session is revoked. Access tokens of revoked sessions
are rejected immediately. Sessions are kept in memory by default; implement
`TokenStore` to keep them in your database.

To verify tokens without sessions, use `Jwt` directly, with `Jwt::hs256`,
`Jwt::rs256` or `Jwt::eddsa`, or `rs256_verifier`/`eddsa_verifier` for tokens
issued elsewhere. Each `Jwt` accepts exactly one algorithm.

### Guards and roles

`Authenticate` identifies the caller; handlers receive the `Identity`; `Require`
guards routes:

```rust
use rustgeek::auth::{Authenticate, Identity, Rbac, Require};

let roles = Rbac::new()
    .role("viewer", ["posts:read"])
    .role("editor", ["posts:write"])
    .role("admin", ["posts:delete", "users:*"])
    .inherits("editor", "viewer")
    .inherits("admin", "editor");

app.group("/api", |api| {
    api.middleware(Authenticate::new(tokens.clone()).rbac(roles));
    api.get("/me", |user: Identity| async move { user.subject().to_owned() });
    api.post("/posts", create_post).middleware(Require::permission("posts:write"));
    api.group("/admin", |admin| {
        admin.middleware(Require::role("admin"));
        admin.get("/users", list_users);
    });
});
```

`Require` also offers `authenticated`, `any_role`, `all_permissions` and
`policy(|user, request| …)`. Checks that depend on data, such as ownership, go in
the handler:

```rust
if post.author_id != user.subject() {
    user.require_permission("posts:delete")?; // 403 Forbidden
}
```

`Authenticate::new(…).optional()` lets anonymous requests through (still rejecting
bad credentials), and `Option<Identity>` receives them. Implement
`Authenticator` to accept other credentials.

### API keys

Machine clients send `x-api-key`:

```rust
use rustgeek::auth::{ApiKeys, Authenticate, Identity};

let keys = ApiKeys::new().key(service_key, Identity::new("billing").role("service"))?;
let authenticate = Authenticate::new(keys); // or Authenticate::new(tokens).or(keys)
```

Keys are generated with `ApiKeys::generate()`, kept only as digests and compared in
constant time.

### CORS

```rust
use rustgeek::middleware::Cors;

app.middleware(
    Cors::new()
        .allow_origin("https://app.example.com")
        .allow_credentials(true),
);
```

Or configure it per environment with a `[cors]` section and
`rustgeek::settings::CorsSettings::build`. No origin is allowed by default, and
credentials can never be combined with `*`. Register CORS globally: preflight
requests match no route.

### Rate limiting

```rust
use std::time::Duration;
use rustgeek::middleware::RateLimit;

app.middleware(RateLimit::per_minute(300));                  // every request

app.post("/auth/login", login)                               // slow down guessing
    .middleware(RateLimit::new(10, Duration::from_secs(60)));
```

Clients are identified by IP address (IPv6 by `/64` network) and receive
`retry-after` and `ratelimit-*` headers. Behind a reverse proxy, use `key_by` with
a header the proxy sets. Counters are per process.

### Responses

| Situation | Response |
|---|---|
| No credentials | `401 UNAUTHORIZED` with `www-authenticate` |
| Invalid, expired or revoked token | `401 INVALID_TOKEN`, `TOKEN_EXPIRED`, `TOKEN_REVOKED` |
| Unknown API key | `401 INVALID_API_KEY` |
| Missing role or permission | `403 FORBIDDEN` |
| Rate limit exceeded | `429 TOO_MANY_REQUESTS` |

Serve it over HTTPS, either with the [`tls` feature](#https) or a reverse proxy
in front. The built-in authenticators read headers that browsers do not send on
their own, so forged cross-site requests carry no identity. If your browsers
authenticate with cookies or client certificates, add
`CrossOriginProtection`:

```rust
use rustgeek::middleware::CrossOriginProtection;

app.middleware(CrossOriginProtection::new().trust_origin("https://admin.example.com"));
```

It rejects state-changing requests and WebSocket handshakes from other sites,
using `Sec-Fetch-Site` and `Origin`, without tokens to manage. Cookie sessions
are available with the `session` feature: file, cookie, database, Redis,
Memcached and DynamoDB stores.

See [`authentication`](examples/authentication) for a complete secured API.

## Configuration

RustGeek loads layered configuration with `rustgeek::config`. `Config::load()` reads
the conventional sources, from lowest to highest precedence:

1. `geek.toml`, `geek.yaml`, `geek.yml` or `geek.json`,
2. the active profile's overlay, such as `geek.production.toml`,
3. environment variables prefixed with `GEEK_`, using `__` for nesting:
   `GEEK_SERVER__PORT=8080` sets `server.port`.

The profile comes from `GEEK_PROFILE` and defaults to `development`. A `.env` file is
read too, without modifying the process environment.

```toml
# geek.toml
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
async fn main() -> GeekResult<()> {
    let config = Config::load()?;
    rustgeek::logging::init_from_config(&config)?;
    let database: DatabaseSettings = config.get("database")?;

    let mut app = GeekApp::from_config(config)?; // applies [server]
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
use rustgeek::config::{Config, ConfigError};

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
use rustgeek::server::ServerConfig;

let mut app = GeekApp::new();
app.body_limit(10 * 1024 * 1024)                       // default: 2 MiB
    .request_timeout(Some(Duration::from_secs(10)))    // default: 30 s
    .server_config(
        ServerConfig::default()
            .max_connections(50_000)                   // default: 10,000
            .idle_timeout(Some(Duration::from_secs(30)))  // default: 60 s
            .write_timeout(Some(Duration::from_secs(10))) // default: 30 s
            .max_concurrent_streams(50)                // default: 100, HTTP/2
            .shutdown_timeout(Duration::from_secs(15)) // default: 30 s
            .header_read_timeout(Some(Duration::from_secs(5))),
    );

// Custom shutdown trigger or an existing listener:
app.listen_with_shutdown("0.0.0.0:8080", my_shutdown_signal()).await?;
```

### HTTPS

With the `tls` feature, the server speaks HTTPS itself, with TLS 1.2 and 1.3 and
HTTP/2:

```toml
[server.tls]
cert = "certs/fullchain.pem"   # the server's certificate first
key = "certs/privkey.pem"
```

Or in code, with `ServerConfig::default().tls(TlsConfig::from_pem_files(cert, key)?)`.
Certificates are read at startup, so restart after renewing them. An application
whose configuration asks for TLS does not start without the feature, rather than
serving plain text.

## Logging

RustGeek logs through [`tracing`](https://docs.rs/tracing).
`rustgeek::logging::init_from_config` installs a subscriber configured by the
`[logging]` section: `level` accepts any `tracing` filter such as
`info,my_app=debug`, `RUST_LOG` takes precedence, and `format` is `pretty`, `compact`
or `json`. `pretty` writes one line per event, such as
`17:37:35 INFO  GET /health  200  0.74ms`. Combined with `Logger` and
`RequestIdMiddleware`, every log line emitted while handling a request carries its
request ID. A request with a W3C
`traceparent` header also carries its `trace_id`:

```json
{"timestamp":"2026-12-22T13:36:25.613Z","level":"INFO","message":"request completed","status":201,"route":"/api/v1/users","latency_ms":0.5,"remote_addr":"127.0.0.1:51701","error_code":"-","target":"rustgeek_middleware::logger","span":{"method":"POST","path":"/api/v1/users","request_id":"fa6dac75-a2da-46f8-89be-4397962d2667","name":"request"}}
```

The `logging` and `yaml` features are enabled by default and can be disabled with
`default-features = false`.

## Observability

```rust
use rustgeek::health::Health;
use rustgeek::middleware::Metrics;

let metrics = Metrics::new()
    .gauge("cart_items", "Items in all carts.", move || carts.len() as f64);
let metrics = rustgeek::database::observe(metrics, &db); // with `database`
app.metrics(metrics); // first, so that it measures all middleware

let database = db.clone();
app.health(Health::new().check("database", move || {
    let database = database.clone();
    async move { database.ping().await }
}));
```

| Endpoint | Answers |
|---|---|
| `GET /metrics` | Prometheus text format |
| `GET /health/live` | `200` while the process serves requests |
| `GET /health/ready`, `GET /health` | `200` when every check passes, `503` otherwise |

Request metrics are `http_requests_total` (by method, route pattern and status),
the `http_request_duration_seconds` histogram, `http_errors_total` (by error
code), `http_requests_in_flight` and `http_requests_aborted_total`. `observe`
adds `database_queries_total`, `database_query_errors_total`,
`database_query_seconds_total` and the pool's connection gauges.

Health reports name the failing check, while the reason is only logged. These
endpoints are ordinary routes: global middleware applies to them, and they are
public unless you protect them. `app.metrics` returns the route, so
`.middleware(..)` can guard it; otherwise block `/metrics` at your proxy.

## Testing

The `testing` feature runs requests through the whole application, including
routing, middleware, extractors and dependency injection, without a TCP listener:

```toml
[dev-dependencies]
rustgeek = { version = "=1.2.4", features = ["testing"] }
rustgeek-testing = "=1.2.0"
```

```rust
#[tokio::test]
async fn returns_users() {
    let app = build_test_app().into_test_client();

    let response = app.get("/users").send().await;

    assert_eq!(response.status(), 200);
    assert_eq!(response.json::<Value>(), json!([]));
}
```

Requests accept `.json()`, `.form()`, `.query()`, `.header()`, `.bearer()` and
`.remote_addr()`; responses offer `.assert_status()`, `.header()`, `.text()` and
`.json()`. Register in-memory or fake implementations of your services to test
controllers in isolation.

## Architecture

RustGeek is a Cargo workspace. Every concern is an independent crate, and the
`rustgeek` facade re-exports them all:

| Crate | Responsibility |
|---|---|
| [`rustgeek`](crates/rustgeek) | Public facade: `GeekApp`, the application kernel and the prelude |
| [`rustgeek-core`](crates/rustgeek-core) | Bodies, responses, typed state, the service contract and lifecycle |
| [`rustgeek-error`](crates/rustgeek-error) | `GeekError`, `GeekResult` and the JSON error format |
| [`rustgeek-router`](crates/rustgeek-router) | Trie-based routing engine |
| [`rustgeek-context`](crates/rustgeek-context) | Request-scoped `RequestContext` |
| [`rustgeek-controller`](crates/rustgeek-controller) | Handlers, extractors and controllers |
| [`rustgeek-middleware`](crates/rustgeek-middleware) | Middleware engine and built-in middleware |
| [`rustgeek-di`](crates/rustgeek-di) | Dependency injection container |
| [`rustgeek-validation`](crates/rustgeek-validation) | Request validation rules |
| [`rustgeek-config`](crates/rustgeek-config) | Layered configuration management |
| [`rustgeek-serializer`](crates/rustgeek-serializer) | JSON serialization |
| [`rustgeek-http`](crates/rustgeek-http) | Hyper-based HTTP transport |
| [`rustgeek-http-client`](crates/rustgeek-http-client) | Outbound HTTP client (`http-client` feature) |
| [`rustgeek-database`](crates/rustgeek-database) | SQL layer: pool, queries, query builder, transactions, migrations |
| [`rustgeek-postgres`](crates/rustgeek-postgres) | PostgreSQL driver (`postgres` feature) |
| [`rustgeek-mysql`](crates/rustgeek-mysql) | MySQL driver (`mysql` feature) |
| [`rustgeek-mssql`](crates/rustgeek-mssql) | SQL Server driver (`mssql` feature) |
| [`rustgeek-sqlite`](crates/rustgeek-sqlite) | SQLite driver (`sqlite` feature) |
| [`rustgeek-mongodb`](crates/rustgeek-mongodb) | MongoDB adapter (`mongodb` feature) |
| [`rustgeek-auth`](crates/rustgeek-auth) | Passwords, JWT, sessions, guards, RBAC and API keys (`auth` feature) |
| [`rustgeek-macros`](crates/rustgeek-macros) | Derive and attribute macros (`macros` feature, on by default) |
| [`rustgeek-openapi`](crates/rustgeek-openapi) | OpenAPI 3.1 and Swagger UI (`openapi` feature) |
| [`rustgeek-testing`](crates/rustgeek-testing) | In-process test client (`testing` feature) |
| [`rustgeek-cache`](crates/rustgeek-cache) | Cache contract, memory store and response caching (`cache` feature) |
| [`rustgeek-jobs`](crates/rustgeek-jobs) | Jobs, queues, workers and scheduler (`jobs` feature) |
| [`rustgeek-redis`](crates/rustgeek-redis) | Redis cache and queue (`redis` feature) |
| [`rustgeek-kafka`](crates/rustgeek-kafka) | Kafka producer and consumer (`kafka` feature) |
| [`rustgeek-rabbitmq`](crates/rustgeek-rabbitmq) | RabbitMQ publisher and consumer (`rabbitmq` feature) |
| [`rustgeek-realtime`](crates/rustgeek-realtime) | Server-sent events and WebSockets (`realtime` feature) |
| [`rustgeek-multipart`](crates/rustgeek-multipart) | Multipart uploads (`multipart` feature) |
| [`rustgeek-storage`](crates/rustgeek-storage) | File storage (`storage` feature) |
| [`rustgeek-objects`](crates/rustgeek-objects) | S3, Azure Blob and Google Cloud Storage (`s3`, `azure`, `gcs`) |
| [`rustgeek-graphql`](crates/rustgeek-graphql) | GraphQL queries, mutations and subscriptions (`graphql` feature) |
| [`rustgeek-mail`](crates/rustgeek-mail) | SMTP email (`mail` feature) |
| [`rustgeek-search`](crates/rustgeek-search) | Meilisearch and Elasticsearch (`meilisearch`, `elasticsearch`) |
| [`rustgeek-oauth`](crates/rustgeek-oauth) | Google and GitHub login (`oauth` feature) |
| [`rustgeek-cloud`](crates/rustgeek-cloud) | SQS, Pub/Sub and Service Bus (`sqs`, `pubsub`, `servicebus`) |
| [`rustgeek-push`](crates/rustgeek-push) | Firebase Cloud Messaging (`push` feature) |
| [`rustgeek-pay`](crates/rustgeek-pay) | Stripe and Xendit (`stripe`, `xendit`) |
| [`rustgeek-telemetry`](crates/rustgeek-telemetry) | OTLP metric export (`telemetry` feature) |
| [`rustgeek-session`](crates/rustgeek-session) | Cookie sessions (`session` feature) |
| [`rustgeek-cli`](crates/rustgeek-cli) | The `geek` command line tool |

```mermaid
flowchart TD
    Facade[rustgeek] --> HTTP[rustgeek-http]
    Facade -. optional .-> HttpClient[rustgeek-http-client]
    Facade --> Router[rustgeek-router]
    Facade --> Controller[rustgeek-controller]
    Facade --> Middleware[rustgeek-middleware]
    Facade --> Config[rustgeek-config]
    Facade -. optional .-> Postgres[rustgeek-postgres]
    Facade -. optional .-> MySQL[rustgeek-mysql]
    Facade -. optional .-> MsSQL[rustgeek-mssql]
    Facade -. optional .-> SQLite[rustgeek-sqlite]
    Facade -. optional .-> Mongo[rustgeek-mongodb]
    Postgres --> Database[rustgeek-database]
    MySQL --> Database
    MsSQL --> Database
    SQLite --> Database
    Mongo --> Database
    Database --> Error
    Facade -. optional .-> Auth[rustgeek-auth]
    Auth --> Controller
    Auth --> Middleware
    Facade -. optional .-> Macros[rustgeek-macros]
    Facade -. optional .-> OpenAPI[rustgeek-openapi]
    Facade -. optional .-> Testing[rustgeek-testing]
    OpenAPI --> Core
    Testing --> Core
    CLI[rustgeek-cli] --> Facade
    Facade -. optional .-> Redis[rustgeek-redis]
    Facade -. optional .-> Kafka[rustgeek-kafka]
    Facade -. optional .-> RabbitMQ[rustgeek-rabbitmq]
    Facade -. optional .-> Jobs[rustgeek-jobs]
    Facade -. optional .-> Cache[rustgeek-cache]
    Facade -. optional .-> Realtime[rustgeek-realtime]
    Facade -. optional .-> Multipart[rustgeek-multipart]
    Facade -. optional .-> Storage[rustgeek-storage]
    Facade -. optional .-> Objects[rustgeek-objects]
    Facade -. optional .-> GraphQL[rustgeek-graphql]
    Facade -. optional .-> Mail[rustgeek-mail]
    Facade -. optional .-> Search[rustgeek-search]
    Facade -. optional .-> OAuth[rustgeek-oauth]
    Facade -. optional .-> Cloud[rustgeek-cloud]
    Facade -. optional .-> Push[rustgeek-push]
    Facade -. optional .-> Pay[rustgeek-pay]
    Facade -. optional .-> Telemetry[rustgeek-telemetry]
    Objects --> Storage
    Redis --> Jobs
    Redis --> Cache
    Jobs --> Cache
    Jobs -. optional .-> Database
    Jobs --> DI
    Cache --> Middleware
    Realtime --> Controller
    Multipart --> Controller
    Storage --> Core
    Middleware --> Context
    Config --> Error
    Controller --> Context[rustgeek-context]
    Controller --> Serializer[rustgeek-serializer]
    Controller --> Middleware
    Controller --> DI[rustgeek-di]
    Controller --> Validation[rustgeek-validation]
    DI --> Error
    Validation --> Error
    HTTP --> Core[rustgeek-core]
    Router --> Core
    Context --> Core
    Serializer --> Core
    Core --> Error[rustgeek-error]
```

### Request lifecycle

```mermaid
sequenceDiagram
    participant Client
    participant Transport as rustgeek-http
    participant Kernel as GeekApp kernel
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
each crate is tested independently. The principles behind that split, and the
full request flow, are in [Design philosophy](docs/wiki/Design-Philosophy.md).

## Performance

RustGeek spends a few microseconds on a request, and in a load comparison it was
in the same range as Axum, Actix Web and ASP.NET Core, ahead of Fastify. The
numbers, the hardware they come from and how to reproduce them are in
[benchmarks](benchmarks/README.md).

## Deployment and documentation

- [Wiki](docs/wiki/Home.md): step-by-step guides to every feature, and a FAQ.
- [Install each crate](docs/wiki/Install.md): the `Cargo.toml` pin for every crate.
- [Design philosophy](docs/wiki/Design-Philosophy.md): principles, layers and the
  request, error, startup and dependency flows.
- [rustgeek-api-sample](https://github.com/brothergiez/rustgeek-api-sample): a
  standalone application built with the framework.
- [Deployment](docs/deployment.md): containers, configuration, proxies, health
  checks, shutdown and migrations.
- [Stability](docs/stability.md): what Semantic Versioning covers.
- [Security](SECURITY.md): defaults, things to know and how to report a
  vulnerability.
- [Changelog](CHANGELOG.md).
- API documentation: `cargo doc --workspace --all-features --no-deps --open`.

## Examples

| Example | Description | Run |
|---|---|---|
| [`hello-world`](examples/hello-world) | The v0.1.0 milestone API | `cargo run -p hello-world` |
| [`crud-api`](examples/crud-api) | Users CRUD with route groups, built-in and custom middleware, validation, `geek.toml` configuration, profiles and an injected API key | `cargo run -p crud-api` |
| [`layered-api`](examples/layered-api) | A library catalog in layers: repositories behind traits, services, controllers declared with macros, dependency injection, derived validation, domain errors and OpenAPI documentation | `cargo run -p layered-api` |
| [`tasks-api`](examples/tasks-api) | Projects and tasks in PostgreSQL: migrations, the query builder and raw SQL, a transaction, constraint errors as `404`/`409`, a health check and docker-compose | `docker compose -f examples/tasks-api/docker-compose.yml up -d && cargo run -p tasks-api` |
| [`media-api`](examples/media-api) | Uploads stored on disk and processed by a background job, a scheduled cleanup, response caching, server-sent events and a WebSocket; Redis optional | `cargo run -p media-api` |
| [`authentication`](examples/authentication) | A secured API: registration, login, refresh token rotation, role and permission guards, ownership checks, API keys, CORS and rate limiting | `ADMIN_EMAIL=admin@example.com ADMIN_PASSWORD=change-me-please cargo run -p authentication` |

The examples above live in this repository. A standalone application that uses
the published framework is
[rustgeek-api-sample](https://github.com/brothergiez/rustgeek-api-sample):
a layered API with MySQL, migrations, seeds, registration, login, refresh
tokens, health checks, OpenAPI and in-process tests.

```bash
git clone https://github.com/brothergiez/rustgeek-api-sample.git
cd rustgeek-api-sample
# set DATABASE_URL and JWT_SECRET in .env
geek migrate
geek seed
geek serve
```

## Roadmap

| Version | Milestone | Highlights | Status |
|---|---|---|---|
| `v0.1.0` | Foundation | Workspace, kernel, HTTP transport, routing, context, handlers, JSON, errors | ✅ Done |
| `v0.2.0` | Core developer experience | Middleware engine, route groups, configuration, structured logging, request ID | ✅ Done |
| `v0.3.0` | Application layer | Controllers, dependency injection, request validation, centralized errors | ✅ Done |
| `v0.4.0` | Database | PostgreSQL, MySQL and MongoDB adapters, pooling, transactions, query builder, migrations | ✅ Done |
| `v0.5.0` | Security | JWT, Argon2id passwords, guards, RBAC, CORS, rate limiting | ✅ Done |
| `v0.6.0` | Developer tooling | `geek` CLI, scaffolding, procedural macros, OpenAPI, testing utilities | ✅ Done |
| `v0.7.0` | Advanced features | Redis, caching, background jobs, scheduler, SSE, WebSocket, multipart, file storage | ✅ Done |
| `v1.0.0` | Production release | Security review, TLS, observability, benchmarks, documentation, API stability | ✅ Done |
| `v1.1.0` | Messaging | Kafka producer and consumer | ✅ Done |
| `v1.2.0` | Integrations | GraphQL, SQLite, SQL Server, RabbitMQ, sessions, mail, search, OAuth, cloud queues, push, payments, object storage, seeds and `geek upgrade` | ✅ Done |

Patch releases after `v1.2.0`, including `v1.2.4`, are listed in the
[changelog](CHANGELOG.md).

## Development

```bash
cargo build --workspace                                       # build everything
cargo test --workspace                                        # run all tests
cargo clippy --workspace --all-targets -- -D warnings         # lint
cargo fmt --all                                               # format
cargo test -p rustgeek-cli -- --ignored                       # build a generated project
cargo bench -p rustgeek --features auth,postgres              # benchmarks
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --open  # API docs
```

The database, Redis, Kafka, RabbitMQ and object storage integration tests run
against real servers when their addresses are set; otherwise they are skipped:

```bash
docker run -d --name geek-pg -e POSTGRES_PASSWORD=geek -p 55432:5432 postgres:17-alpine
docker run -d --name geek-mysql -e MYSQL_ROOT_PASSWORD=geek -e MYSQL_DATABASE=geek_test \
    -p 53306:3306 mysql:8.4
docker run -d --name geek-mssql --platform linux/amd64 \
    -e ACCEPT_EULA=Y -e 'MSSQL_SA_PASSWORD=Geek_test1' \
    -p 51433:1433 mcr.microsoft.com/mssql/server:2022-latest
docker run -d --name geek-mongo -p 57017:27017 mongo:8 --replSet rs0 --bind_ip_all
docker exec geek-mongo mongosh --eval 'rs.initiate()'
docker run -d --name geek-redis -p 56379:6379 redis:8-alpine
docker run -d --name geek-kafka -p 127.0.0.1:19092:19092 \
    docker.redpanda.com/redpandadata/redpanda:v24.3.6 \
    redpanda start --overprovisioned --smp 1 --memory 512M --reserve-memory 0M \
    --node-id 0 --check=false \
    --kafka-addr PLAINTEXT://0.0.0.0:19092 \
    --advertise-kafka-addr PLAINTEXT://127.0.0.1:19092
docker run -d --name geek-rabbit -p 55672:5672 rabbitmq:4-alpine

export RUSTGEEK_TEST_POSTGRES_URL=postgres://postgres:geek@localhost:55432/postgres
export RUSTGEEK_TEST_MYSQL_URL=mysql://root:geek@localhost:53306/geek_test
export RUSTGEEK_TEST_MSSQL_URL='mssql://sa:Geek_test1@localhost:51433/master?trust_server_certificate=true'
export RUSTGEEK_TEST_MONGODB_URL='mongodb://localhost:57017/geek_test?directConnection=true'
export RUSTGEEK_TEST_REDIS_URL=redis://127.0.0.1:56379
export RUSTGEEK_TEST_KAFKA_BROKERS=127.0.0.1:19092
export RUSTGEEK_TEST_RABBITMQ_URL='amqp://guest:guest@127.0.0.1:55672/%2f'
eval "$(scripts/object-test-servers.sh)"
cargo test --workspace --all-features
scripts/object-test-servers.sh stop
```

The TLS tests use servers that accept only TLS:

```bash
eval "$(scripts/tls-test-servers.sh)"
cargo test -p rustgeek-postgres -p rustgeek-mysql -p rustgeek-redis --test tls
scripts/tls-test-servers.sh stop
```

The minimum supported Rust version is **1.100.0** (Rust 2024 edition). `Cargo.lock`
tracks the newest dependency releases.

## Contributing

Contributions are welcome. Please read [CONTRIBUTING.md](CONTRIBUTING.md) before
opening an issue or a pull request.

## License

RustGeek is released under the [MIT License](LICENSE).
