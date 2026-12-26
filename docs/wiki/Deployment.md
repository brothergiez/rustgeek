# Deployment

The short version is also in [docs/deployment.md](../deployment.md).

## Build

```bash
geek build --release      # or: cargo build --release --locked
```

The result is a single binary in `target/release`. Put `geek.toml`, the profile
overlays and `migrations/` next to where it runs, or embed migrations in the
binary.

## Container

```dockerfile
FROM rust:1-slim-trixie AS build
WORKDIR /app
COPY . .
RUN cargo build --release --locked

FROM debian:trixie-slim
WORKDIR /app
COPY --from=build /app/target/release/my-api /usr/local/bin/my-api
COPY geek*.toml ./
COPY migrations ./migrations
USER 65532
ENV GEEK_PROFILE=production
ENV GEEK_SERVER__HOST=0.0.0.0
EXPOSE 3000
CMD ["my-api"]
```

- Build and run on the same Debian release, so the C library matches.
- Listen on `0.0.0.0` inside a container. The default `127.0.0.1` is reachable
  only from inside it.
- While the repository is private, the build needs access to GitHub; build
  outside the image and copy the binary, or mount a credential.

## Production configuration

```toml
# geek.production.toml
[server]
host = "0.0.0.0"
request_timeout = 30
shutdown_timeout = 30
idle_timeout = 75        # longer than the proxy keeps idle connections

[logging]
level = "info"
format = "json"
```

Keep secrets out of files: `secret = "${JWT_SECRET}"`, and set the variables in
the deployment environment. A missing variable without a default stops the
application at startup, which is what you want.

## TLS

With the `tls` feature the server speaks HTTPS itself (TLS 1.2 and 1.3, HTTP/2):

```toml
rustgeek = { version = "=1.2.4", features = ["tls"] }
```

```toml
[server.tls]
cert = "certs/fullchain.pem"   # the server's certificate first
key = "certs/privkey.pem"
```

Certificates are read at startup; restart after renewing them. An application
whose configuration asks for TLS does not start without the feature.

Alternatively, terminate TLS in a reverse proxy or load balancer.

## Behind a reverse proxy

- Keep `idle_timeout` longer than the proxy keeps upstream connections open.
  Otherwise the server may close a connection just as the proxy reuses it, and
  the client sees a `502`.
- Rate limiting sees the proxy's address. Set the real client address in a
  header and use it with `key_by`, as described in
  [Security](Security.md#rate-limiting).
- Forward `Upgrade` and `Connection` headers for WebSockets, and disable
  response buffering for server-sent events.
- Block `/metrics` and `/health*` from the outside, or protect them.

## Health, metrics and logs

```yaml
livenessProbe:
  httpGet: { path: /health/live, port: 3000 }
readinessProbe:
  httpGet: { path: /health/ready, port: 3000 }
```

Point Prometheus at `/metrics`. See [Observability](Observability.md).

## Shutdown

On `SIGTERM` or `Ctrl+C`, the server stops accepting connections, waits up to
`shutdown_timeout` seconds for requests in progress, and then closes what is
left. Give the orchestrator more time than that:

```yaml
terminationGracePeriodSeconds: 40
```

## Queue worker

`geek queue:work` runs `cargo run` and is the command for development. In
production, build the release binary and start that binary as a second process
with `RUSTGEEK_QUEUE_WORK=1`. The generated `main` then runs the worker instead
of the HTTP server.

The queue connection must be `database`, `redis` or `sqs`. `sync` runs jobs
during the request, and `memory` keeps jobs inside the process that dispatched
them. The API and the worker load the same `[queue]` settings from the working
directory.

```bash
geek build --release
GEEK_PROFILE=production ./target/release/my-api
GEEK_PROFILE=production RUSTGEEK_QUEUE_WORK=1 ./target/release/my-api
```

Run the worker under its own service manager or container. On `SIGTERM` it
stops taking jobs and waits up to 30 seconds for jobs already running. Set the
stop timeout above that, for example `TimeoutStopSec=40` in systemd or
`terminationGracePeriodSeconds: 40` in Kubernetes.

The unit files, the queue settings and the development command are in
[Background jobs and scheduling](Jobs.md#running-the-worker-in-production).

## Migrations

Run migrations once per release, before the new version serves traffic:

```bash
geek migrate
```

or in code with `Migrator::from_dir("migrations")?.run(&db).await?`. A lock keeps
instances that start together from migrating twice. During a rolling update the
old version runs against the new schema, so make each migration compatible with
the release before it: add columns as nullable or with defaults, and remove
columns only after no running version reads them.

## Scaling

- Run several instances behind a load balancer; the application itself keeps no
  request state.
- Things kept in memory are per instance: the memory cache, the memory job
  queue, token sessions (unless you implement `TokenStore`), memory cookie
  sessions and rate limit counters. Use Redis, the database, Memcached or
  DynamoDB for anything that must be shared.
- Scheduled tasks on several instances need `single_instance(..)` with a shared
  cache.
