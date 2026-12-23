# forgeapi-middleware

The middleware engine of the [ForgeApi](https://github.com/brothergiez/forge-api)
framework.

Middleware wraps request handling in a deterministic "onion": each middleware runs
code before the request reaches the next layer, can short-circuit with its own
response, and can inspect or modify the response on the way back out.

```rust,ignore
use forgeapi_middleware::{Next, from_fn};

let timing = from_fn(|ctx, next: Next| async move {
    let started = std::time::Instant::now();
    let mut response = next.run(ctx).await;
    let elapsed = started.elapsed().as_millis().to_string();
    response.headers_mut().insert("x-response-time-ms", elapsed.parse().unwrap());
    response
});
```

Built-in middleware:

| Middleware | Behaviour |
|---|---|
| `RequestIdMiddleware` | Assigns or propagates `x-request-id` |
| `Logger` | Structured request logging with `tracing` |
| `Metrics` | Request counts, durations and errors in the Prometheus format |
| `SecurityHeaders` | Secure default response headers |
| `Cors` | Cross-origin resource sharing with preflight handling; no origin allowed by default |
| `RateLimit` | Per-client request limits with `429`, `retry-after` and `ratelimit-*` headers |
| `CrossOriginProtection` | Rejects cross-site state-changing requests (CSRF) |
| `BodyLimit` | A different request body limit for some routes |

Most applications should depend on the [`forgeapi`](../forgeapi) facade instead.
