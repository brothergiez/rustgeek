# Deployment

## Build

```console
$ cargo build --release --locked
```

The result is a single binary. It needs no certificate store for database TLS,
which uses the bundled Mozilla roots, and reads its configuration from files and
environment variables next to it.

## Container

```dockerfile
FROM rust:1-slim-trixie AS build
WORKDIR /app
COPY . .
RUN cargo build --release --locked

FROM debian:trixie-slim
WORKDIR /app
COPY --from=build /app/target/release/my-app /usr/local/bin/my-app
COPY forge*.toml ./
COPY migrations ./migrations
USER 65532
ENV FORGE_PROFILE=production
ENV FORGE_SERVER__HOST=0.0.0.0
EXPOSE 3000
CMD ["my-app"]
```

Build and run on the same Debian release, so that the C library matches. Listen
on `0.0.0.0` inside a container: the default, `127.0.0.1`, is reachable only from
within it. The `FORGE_` variables apply to applications built with
`ForgeApp::from_config`.

## Configuration

Keep secrets out of files and refer to them as `${DATABASE_URL}`. A missing
variable without a default stops the application at startup.

```toml
# forge.production.toml
[server]
host = "0.0.0.0"
request_timeout = 30
shutdown_timeout = 30
idle_timeout = 75        # longer than the proxy keeps idle connections

[logging]
level = "info"
format = "json"
```

## TLS and reverse proxies

Terminate TLS in a proxy or load balancer, or in ForgeApi with the `tls` feature
and `[server.tls]`.

Behind a proxy:

- Keep `idle_timeout` longer than the time the proxy keeps upstream connections
  open. Otherwise the server can close a connection just as the proxy reuses it,
  which the client sees as a `502`.
- Identify clients for rate limiting by a header the proxy sets:

  ```rust
  app.middleware(
      RateLimit::per_minute(300)
          .key_by(|ctx| ctx.header("x-real-ip").map(str::to_owned)),
  );
  ```

  Requests for which `key_by` returns `None` are not limited, so the proxy must
  set the header on every request and overwrite what clients send.
- Block `/metrics` and `/health*` from the outside, or protect them.

## Health, metrics and logs

With [`app.health`](../README.md#observability), point liveness probes at
`/health/live` and readiness probes at `/health/ready`:

```yaml
livenessProbe:
  httpGet: { path: /health/live, port: 3000 }
readinessProbe:
  httpGet: { path: /health/ready, port: 3000 }
```

Checks that reach a database belong to readiness only: restarting the process
does not repair a database. `app.metrics` serves Prometheus metrics at
`/metrics`. Use `format = "json"` for logs that a collector parses.

## Shutdown

On `SIGTERM` or `Ctrl+C` the server stops accepting connections, waits for
requests in progress for `shutdown_timeout` seconds and then closes what is left.
Give the orchestrator more time than that, for example
`terminationGracePeriodSeconds: 40`.

## Database migrations

Run migrations once per release, before the new version serves traffic, with
`forge migrate` or in code:

```rust
Migrator::from_dir("migrations")?.run(&db).await?;
```

A lock keeps instances that start together from running them twice. During a
rolling update the old version runs against the new schema, so make each
migration compatible with the release before it.
