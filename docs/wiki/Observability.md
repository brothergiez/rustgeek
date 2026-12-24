# Logging and observability

## Logging

```toml
# geek.toml
[logging]
level = "info,my_api=debug"   # any tracing filter
format = "pretty"             # pretty, compact or json
```

```rust
let config = Config::load()?;
rustgeek::logging::init_from_config(&config)?;
```

- `RUST_LOG` takes precedence over `level`.
- Use `pretty` during development and `json` in production, where a log
  collector parses each line.
- Without the `logging` feature, install your own `tracing` subscriber.

`pretty` writes one line per event. A request looks like this:

```text
17:37:35 INFO  GET /docs  200  0.17ms  500c2dec-6e2b-4049-867f-447b4bca9203
17:37:44 WARN  GET /  404  NOT_FOUND  0.12ms  381799b7-ee2d-48c5-a5b1-181ff2874afc
```

The time is UTC. `compact` keeps the structured fields on one line, and `json`
keeps every field for a log collector.

Add `RequestIdMiddleware` and `Logger` to get one event per request:

```json
{"timestamp":"2026-12-22T13:36:25.613Z","level":"INFO","message":"request completed","status":201,"route":"/api/v1/users","latency_ms":0.5,"remote_addr":"127.0.0.1:51701","error_code":"-","target":"rustgeek_middleware::logger","span":{"method":"POST","path":"/api/v1/users","request_id":"fa6dac75-a2da-46f8-89be-4397962d2667","name":"request"}}
```

- Every log line written while handling a request carries its `request_id`, so
  you can find all lines of one request.
- A request with a W3C `traceparent` header also carries its `trace_id`.
- The level is `INFO`, `WARN` for `4xx` and `ERROR` for `5xx`.
- `Logger::new().skip_path("/health")` leaves frequent probes out of the log.

Log from your own code with `tracing`:

```rust
tracing::info!(user_id = %user.id, "user registered");
tracing::warn!(order_id, "payment retry");
```

Never log passwords, tokens or secrets.

## Health checks

```rust
use rustgeek::health::Health;

let database = db.clone();
app.health(
    Health::new()
        .check("database", move || {
            let database = database.clone();
            async move { database.ping().await }
        })
        .timeout(Duration::from_secs(2)),
);
```

| Endpoint | Answers |
|---|---|
| `GET /health/live` | `200` while the process serves requests |
| `GET /health/ready` | `200` when every check passes, `503` otherwise |
| `GET /health` | Same as `/health/ready` |

The response names the checks that failed; the reason is only written to the
log, so the endpoint reveals nothing about your infrastructure.

Use `/health/live` for liveness probes and `/health/ready` for readiness
probes. Checks that reach a database or another service belong to readiness:
restarting the process does not repair a database.

## Metrics

```rust
use rustgeek::middleware::Metrics;

let carts = carts.clone();
let metrics = Metrics::new()
    .gauge("cart_items", "Items in all carts.", move || carts.len() as f64);
let metrics = rustgeek::database::observe(metrics, &db); // optional, with a database

app.metrics(metrics); // register first, so it measures all middleware
```

`GET /metrics` returns the Prometheus text format with:

| Metric | Labels |
|---|---|
| `http_requests_total` | `method`, `route`, `status` |
| `http_request_duration_seconds` | histogram |
| `http_errors_total` | `code` |
| `http_requests_in_flight` | |
| `http_requests_aborted_total` | |
| `database_queries_total`, `database_query_errors_total`, `database_query_seconds_total` | with `observe` |
| Database pool connection gauges | with `observe` |

The `route` label is the route pattern (`/users/:id`), not the concrete path, so
the number of time series stays bounded.

`counter(name, help, fn)` adds a value that only increases. Metric names must be
unique.

The `telemetry` feature exports that same text as OTLP JSON:

```rust
use rustgeek::telemetry::OtlpExporter;

let exporter = OtlpExporter::datadog(api_key)?;
// or OtlpExporter::new_relic(license_key)
exporter.export("orders-api", &metrics.render()).await?;
```

See [Adapters](Adapters.md#metrics-export).

## Protecting the endpoints

Health and metrics are ordinary routes: global middleware applies to them, and
they are public. `app.metrics` returns the route builder, so `.middleware(..)`
can guard it. Otherwise block `/metrics` and `/health*` at your reverse proxy,
or serve them on an internal port.
