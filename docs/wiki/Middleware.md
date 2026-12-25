# Middleware

Middleware wraps request handling. It can run code before the handler, answer
early with its own response, and inspect or change the response on the way out.
The place of middleware in the full request is in
[Design philosophy](Design-Philosophy.md).

## Writing middleware

The shortest form is a closure with `from_fn`:

```rust
use std::time::Instant;

app.middleware(from_fn(|ctx: RequestContext, next: Next| async move {
    let started = Instant::now();
    let mut response = next.run(ctx).await;
    let elapsed = started.elapsed().as_millis().to_string();
    response.headers_mut().insert("x-response-time-ms", elapsed.parse().unwrap());
    response
}));
```

Answering early means returning a response without calling `next.run`:

```rust
app.middleware(from_fn(|ctx: RequestContext, next: Next| async move {
    if ctx.header("x-maintenance").is_some() {
        return GeekError::new(StatusCode::SERVICE_UNAVAILABLE, "MAINTENANCE", "Back soon")
            .into_response();
    }
    next.run(ctx).await
}));
```

For reusable middleware with options, implement the `Middleware` trait; the
built-in middleware does the same.

## Where middleware can be registered

```rust
app.middleware(Logger::new());                              // every request
app.group("/admin", |admin| admin.middleware(require_admin())); // a group
app.get("/reports", reports).middleware(cache_reports());   // one route
```

## Order

Global middleware runs first, then group middleware from the outermost group
inwards, then route middleware, in registration order at each level. Global
middleware also runs for requests that match no route, so it sees `404` and
`405` responses. Register `Metrics` first so that it measures everything,
including the time other middleware takes.

```mermaid
flowchart LR
    Request --> Metrics --> RequestId --> Logger --> Group[Group middleware] --> Route[Route middleware] --> Handler
    Handler --> Route
    Route --> Group
    Group --> Logger
    Logger --> RequestId
    RequestId --> Metrics
    Metrics --> Response
```

## Passing data to handlers

Middleware stores values for the current request in the context; handlers read
them with `Extension<T>`:

```rust
app.middleware(from_fn(|mut ctx: RequestContext, next: Next| async move {
    ctx.extensions_mut().insert(Tenant::from_host(&ctx));
    next.run(ctx).await
}));

app.get("/dashboard", |Extension(tenant): Extension<Tenant>| async move {
    tenant.name().to_owned()
});
```

For the matched route and the error behind an error response, read
`MatchedRoute` and `ErrorInfo` from the response extensions.

## Built-in middleware

| Middleware | What it does |
|---|---|
| `RequestIdMiddleware` | Reuses a well-formed incoming `x-request-id`, or generates a UUID; returns it in the response and makes it available as `RequestId` |
| `Logger` | One structured log event per request; `.skip_path("/health")` leaves noisy paths out |
| `SecurityHeaders` | Adds `X-Content-Type-Options`, `X-Frame-Options`, `Referrer-Policy`, `Content-Security-Policy` and cross-origin policies; HSTS is opt-in |
| `Cors` | Answers preflight requests and adds CORS headers; see [Security](Security.md#cors) |
| `RateLimit` | Limits requests per client; see [Security](Security.md#rate-limiting) |
| `CrossOriginProtection` | Rejects cross-site state changes made by browsers |
| `Metrics` | Counts requests, durations and errors; see [Observability](Observability.md) |
| `BodyLimit` | A different body size limit for some routes |
| `CacheResponses` | Answers repeated `GET` requests from the cache; see [Caching](Caching.md) |
| `Authenticate`, `Require` | Authentication and authorization; see [Security](Security.md) |

A typical setup:

```rust
use rustgeek::middleware::{Logger, RequestIdMiddleware, SecurityHeaders};

app.middleware(RequestIdMiddleware::new())
    .middleware(Logger::new().skip_path("/health"))
    .middleware(SecurityHeaders::new());
```

The default body limit is 2 MiB. Raise it for one route only:

```rust
app.post("/avatar", upload).middleware(BodyLimit::new(10 * 1024 * 1024));
```
