# Changelog

All notable changes to RustGeek are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and
this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Documentation

- The wiki describes how to run the queue worker in production, including
  systemd units and `RUSTGEEK_QUEUE_WORK`.
- The wiki and each crate README show how to install that crate, including its
  version pin.
- The README and wiki describe the design philosophy and the request, error,
  startup and dependency flows with Mermaid diagrams.
- The README and wiki link to
  [rustgeek-api-sample](https://github.com/brothergiez/rustgeek-api-sample), a
  standalone application built with the framework.
- The README roadmap includes `v1.1.0` and `v1.2.0`.
- The wiki says the application `Cargo.toml` pins each framework crate version.

## [1.2.5] - 2026-12-26

### Changed

- `geek new` pins each enabled framework crate in the application `Cargo.toml`,
  such as `rustgeek-mysql = "=1.2.0"` and `rustgeek-graphql = "=1.2.2"`. Those
  crate versions can differ from the `rustgeek` version.

## [1.2.4] - 2026-12-26

### Fixed

- The GraphQL playground sets its own content security policy, so
  `SecurityHeaders` leaves its style, script, and query request allowed.

## [1.2.3] - 2026-12-26

### Added

- `rustgeek-http-client` (`http-client` feature): send outbound HTTP requests,
  including JSON and form `POST`, with a timeout. A status outside `2xx` is an
  error unless the caller asks to keep that response.

## [1.2.2] - 2026-12-26

### Fixed

- `rustgeek-sqlite` bundles a patched SQLite, closing CVE-2026-119375.
- `geek make:seed` and `geek make:migration` print generated paths with
  forward slashes on Windows.
- `rustgeek-cloud` builds with warnings denied when no queue feature is enabled.

## [1.2.1] - 2026-12-25

### Fixed

- Pretty request logs show the method, path and request id on a terminal
  that uses ANSI colors.
- Request latency is recorded in milliseconds, so a local request shows
  its duration.

## [1.2.0] - 2026-12-25

### Changed

- The minimum supported Rust version is now 1.100.0 (was 1.88).
- `async-graphql` is 7.2.1, and `object_store` is 0.14.3. Both needed a newer
  compiler than 1.88.
- The `pretty` log format writes one line per event. Request logs show the
  method, path, status and latency, without source paths or span dumps.

### Added

- `rustgeek-graphql` (`graphql` feature): an Apollo-compatible GraphQL server.
  Queries and mutations use `GET` and `POST`, and subscriptions use the same
  path over `graphql-transport-ws` or `graphql-ws`. Resolvers can read the
  request scope and the headers.
- Queue connections follow the Laravel layout: `sync` runs a job during
  dispatch, `[queue]` in `geek.toml` selects `sync`, `memory`, `database`,
  `redis` or `sqs`, and `geek make:job`, `geek queue:work`, `geek queue:failed`,
  `geek queue:retry` and `geek queue:forget` manage jobs. SQS failed jobs are
  kept in `geek_failed_jobs` when a PostgreSQL or MySQL URL is set.
- `rustgeek-mssql` (`mssql` feature): a SQL Server driver. Statements use
  `@P1` placeholders, and `returning` renders `OUTPUT`. The database job
  queue stays on PostgreSQL and MySQL.
- `rustgeek-rabbitmq` (`rabbitmq` feature): declare a queue, publish, and
  consume with acknowledgement. Background jobs stay on the memory,
  database and Redis queues.
- `rustgeek-objects` (`s3`, `azure` and `gcs` features): S3-compatible
  storage, Azure Blob Storage and Google Cloud Storage. The S3 client also
  talks to MinIO, DigitalOcean Spaces and Aliyun OSS. Uploads are buffered;
  downloads stream.
- `rustgeek-sqlite` (`sqlite` feature): a SQLite driver. `database::connect`
  and `geek migrate` accept `sqlite:` URLs. The database job queue stays on
  PostgreSQL and MySQL.
- `rustgeek-mail` (`mail` feature): send email over SMTP, or keep it in
  memory while testing.
- `rustgeek-search` (`meilisearch` and `elasticsearch` features): index
  documents and search them. OpenSearch uses the Elasticsearch client.
- `rustgeek-oauth` (`oauth` feature): Google and GitHub authorization-code
  login. The application still creates its own session.
- `rustgeek-cloud` (`sqs`, `pubsub` and `servicebus` features): send and
  receive one message on SQS, Pub/Sub or Service Bus.
- `rustgeek-push` (`push` feature): send a Firebase Cloud Messaging
  notification to one device token.
- `rustgeek-pay` (`stripe` and `xendit` features): create a Stripe payment
  intent or a Xendit invoice, and check the provider callback.
- `rustgeek-telemetry` (`telemetry` feature): export Prometheus metrics as
  OTLP JSON for Datadog, New Relic and other collectors.
- `rustgeek-session` (`session` feature): cookie sessions with file, cookie
  and memory stores. Database and Redis stores turn on with those features.
  `memcached` and `dynamodb` add those stores. Cookies are `HttpOnly` and
  signed.
- Database seeds: `Seeder` runs SQL files from `seeds/` in file-name order.
  `geek make:seed` creates a script, and `geek seed` runs every seed or one
  named seed.
- Registering a controller also registers missing concrete `Injectable`
  services that the controller depends on.
- `geek new` writes `.geek/manifest.toml`, with the template version and a hash
  of each generated file. `geek make:*` keeps that record up to date.
- `geek upgrade` updates generated files that still match that manifest.
  `--dry-run` shows the plan, and `--adopt` records a project created before
  the manifest existed.

## [1.1.0] - 2026-12-24

### Added

- `rustgeek-kafka` (`kafka` feature): a Kafka producer and consumer for one
  topic partition. The client does not join consumer groups or store offsets.

## [1.0.1] - 2026-12-24

### Fixed

- `geek new` creates projects that depend on the matching crates.io release,
  instead of the Git repository.

## [1.0.0] - 2026-12-23

Published on [crates.io](https://crates.io/crates/rustgeek).

The *Production release* milestone. The public API is now stable; see
[stability](docs/stability.md).

### Upgrading from 0.7

The framework was called ForgeApi until 0.7. It is now RustGeek, and nothing is
read under the old names:

| 0.7 | 1.0 |
|---|---|
| crates `forgeapi`, `forgeapi-*` | `rustgeek`, `rustgeek-*` |
| `ForgeApp`, `ForgeError`, `ForgeResult`, `ForgeService` | `GeekApp`, `GeekError`, `GeekResult`, `GeekService` |
| the `forge` command and `// forge:` markers | `geek` and `// geek:` |
| `forge.toml`, `forge.{profile}.toml` | `geek.toml`, `geek.{profile}.toml` |
| `FORGE_*` variables | `GEEK_*` |
| `-- forge:no-transaction` | `-- geek:no-transaction` |
| tables `forge_migrations`, `forge_jobs` | `geek_migrations`, `geek_jobs` |
| Redis key prefix `forge` | `geek` |

Before the first start of an existing application, rename its migrations table
(`ALTER TABLE forge_migrations RENAME TO geek_migrations`), or every migration
runs again. So that waiting jobs are not left behind, rename the `forge_jobs`
table of a database queue, and set the prefix of a Redis queue to `forge`.

Other changes:

- `rustgeek-postgres` no longer re-exports `PgConfig` or offers `from_config()`
  and `config()`; `rustgeek-mysql` no longer re-exports `MySqlOpts` or offers
  `from_opts()` and `opts()`. Configure connections through the URL.
- `rustgeek-redis` `connect()` and `ping()` return `CacheError`, and
  `RedisError` is no longer re-exported.
- The error enums, job, token and file records, `Lookup`, `Match`, `Constraint`,
  `Number`, `ErrorBody`, `ErrorInfo` and `RouteDoc` are `#[non_exhaustive]`.
  Match them with `..` or a wildcard arm and build them with their constructors.
- `Handler`, `Dependency`, `Dependencies` and `MongoResultExt` are sealed.
- `QueueStore` has a new required method, `postpone()`.
- `ServerConfig` and `[server]` have new defaults: at most 10,000 connections,
  60 seconds idle, 30 seconds for a client that stops reading and 100 HTTP/2
  streams per connection.
- Request paths are canonicalized before routing: empty segments are removed and
  unreserved characters decoded; dot segments and broken escapes get `400`.
- The memory cache is limited to 64 MiB by default.
- `verify_ca` and `verify_identity` without `require_ssl=true` are errors.

### Added

- HTTPS in the server (`tls` feature and `[server.tls]`), and TLS connections to
  PostgreSQL, MySQL (`require_ssl`, `ssl_ca`) and Redis (`rediss://`).
- `CrossOriginProtection` middleware against cross-site request forgery.
- `Metrics` middleware and `app.metrics`, serving Prometheus metrics at
  `/metrics`, with database statistics through `rustgeek::database::observe`.
- `Health` checks and `app.health`, serving `/health`, `/health/live` and
  `/health/ready`.
- The `trace_id` of a W3C `traceparent` header in request logs.
- `Database::statistics`.
- Criterion benchmarks and a load comparison with Axum, Actix Web, Fastify and
  ASP.NET Core; see [benchmarks](benchmarks/README.md).
- Security policy, deployment and stability documentation.
- CI checks for TLS, benchmark regressions, API compatibility and packaging, and
  a release workflow for version tags.

### Security

- Request paths could bypass path checks with `//admin` or `/%61dmin`, and skip
  route middleware with encoded characters.
- Responses to requests authenticated by a custom header could be cached and
  served to others.
- A client could hold connections open forever, and a large invalid array could
  produce hundreds of thousands of validation messages.
- Cancelled or failed database operations could leave a pooled connection inside
  a transaction; PostgreSQL silently rolled back commits of aborted
  transactions, and MySQL ran statements outside a transaction after a deadlock.
- An empty `Expr::all` or `not_in` let `UPDATE` and `DELETE` match every row.
- Rate limit keys, the memory cache and uploads of the media example were
  unbounded; error messages could forge log lines.
- PostgreSQL and MySQL connections were always unencrypted.

### Fixed

- Timeouts and panics now pass through global middleware, so their responses get
  CORS and security headers and are logged.
- Single-instance scheduled tasks could overlap across instances.
- Workers could use up the attempts of jobs they did not know during a rolling
  deploy.
- Redis queue commands timed out too early.
- `count()` with `group_by` counted rows of the first group only.
- A MongoDB limit of zero returned everything.
- Abandoned uploads left temporary files behind.
- Enabling several TLS features could panic for lack of a rustls provider.
- Introspection could overwrite files.

## [0.7.0] - 2026-12-23

The *Advanced features* milestone.

### Added

- `rustgeek-cache` (`cache` feature): the `CacheStore` contract, an in-memory LRU
  store, a typed `Cache` with namespaces and TTLs, and the `CacheResponses`
  middleware.
- `rustgeek-jobs` (`jobs` feature): typed jobs with retries, backoff, timeouts,
  delayed dispatch and failed job storage; `Worker`; `Scheduler` with interval and
  UTC cron tasks; an in-memory queue and, with `database`, a PostgreSQL and MySQL
  queue.
- `rustgeek-redis` (`redis` feature): a Redis cache store and job queue.
- `rustgeek-realtime` (`realtime` feature): server-sent events and WebSockets with
  origin checks, message limits and clean shutdown.
- `rustgeek-multipart` (`multipart` feature): streaming `multipart/form-data`.
- `rustgeek-storage` (`storage` feature): a file storage trait with local disk and
  in-memory implementations.
- `BodyLimit` middleware, to change the request body limit of some routes.
- `ConnectionHandle` in request extensions and the `EndOnShutdown` response marker.
- `GeekService::container`.
- The `media-api` example.

### Changed

- On shutdown the server now waits for upgraded connections and other holders of a
  `ConnectionHandle`, within the shutdown timeout.
- Upgraded connections now count towards `max_connections`.

### Known limitations

- Redis, PostgreSQL and MySQL connections are not encrypted.

## [0.6.0] - 2026-12-23

The *Developer tooling* milestone.

### Added

- `rustgeek-cli`: the `geek` command line tool.
  - `geek new` scaffolds a layered project with a passing test.
  - `make:controller`, `make:service`, `make:model`, `make:middleware` and
    `make:migration`.
  - `migrate`, `migrate:status` and `migrate:rollback` (also
    `migrate create|up|status|rollback`) for PostgreSQL and MySQL.
  - `serve`, `build`, `test`, `check`, `routes` and `openapi:generate`.
- `rustgeek-macros`: `#[derive(Validate)]`, `#[derive(Injectable)]`,
  `#[derive(ApiSchema)]`, `#[controller]` and `#[routes]` (`macros` feature, on by
  default).
- `rustgeek-openapi`: OpenAPI 3.1 documents and Swagger UI at `/openapi.json` and
  `/docs` (`openapi` feature).
- `rustgeek-testing`: `TestClient`, an in-process client (`testing` feature), and
  `GeekApp::into_test_client`.
- `Middleware::requires_authentication`, which marks protected routes in
  documentation and `geek routes`.
- `RUSTGEEK_INTROSPECT`: serving writes the routes and OpenAPI document to the
  named file instead of listening.

### Changed

- The `layered-api` example uses the macros, OpenAPI and the test client.

## [0.5.0] - 2026-12-23

The *Security* milestone.

### Added

- `rustgeek-auth`: authentication and authorization.
  - `PasswordHasher`: Argon2id hashing on the blocking pool with bounded
    concurrency, constant-effort checks for unknown accounts and `needs_rehash`.
  - `Jwt` and `Claims`: HS256, RS256 and EdDSA access tokens with a single
    accepted algorithm per key and expiry, issuer and audience checks.
  - `TokenService`: sessions with rotating refresh tokens, reuse detection,
    immediate revocation, idle and absolute lifetimes and a pluggable
    `TokenStore` (in memory by default).
  - `Authenticate` middleware, the `Authenticator` trait and the `Identity`
    extractor.
  - `Require` guards for roles, permissions (with wildcards) and custom policies,
    and `Rbac` role definitions with inheritance.
  - `ApiKeys`: `x-api-key` authentication compared in constant time.
  - `AuthError`, mapped to `401`, `403` and sanitized `500` responses.
- `Cors` middleware: preflight handling and origin lists or predicates. No origin
  is allowed by default, and credentials cannot be combined with `*`.
- `RateLimit` middleware: per-client limits with `429`, `retry-after`,
  `ratelimit-*` headers and bounded memory.
- `rustgeek` feature `auth` (off by default), the `rustgeek::auth` module with
  `AuthSettings` for the `[auth]` section, and `CorsSettings` for `[cors]`.
- `authentication` example: a secured REST API.

### Changed

- The minimum supported Rust version is now 1.88 (was 1.85). Dependencies of
  the `auth` feature require it, and the `mysql_async` version pin is no longer
  needed.

## [0.4.0] - 2026-12-22

The *Database* milestone.

### Added

- `rustgeek-database`: the driver-agnostic SQL layer.
  - `Database` with `query`/`sql` builders (`bind`, `fetch_one`, `fetch_all`,
    `fetch_optional`, `execute`), batches, pings and slow query logging.
  - `Pool` and `PoolOptions`: bounded connection pooling with acquire timeouts,
    health checks before reuse, idle timeouts, maximum lifetimes and warm-up.
  - Transactions through `Database::transaction` (commit on `Ok`, rollback on
    `Err`) or `Database::begin`; dropped transactions roll back.
  - A query builder (`Select`, `Insert`, `Update`, `Delete`, `col`, `Expr`) with
    joins, grouping, ordering, pagination, `RETURNING`, quoted identifiers and
    dialect-specific placeholders. Unfiltered updates and deletes are refused.
  - `Row` and `FromRow`: rows decode into any `serde::Deserialize` type by column
    name, into tuples by position, or into scalars.
  - Migrations: versioned SQL files or embedded migrations, checksums that detect
    edited or missing migrations, database locks, per-migration transactions,
    rollback, status and timestamped templates.
  - `DbError`, mapped to `404 NOT_FOUND`, `409 CONFLICT` (unique and foreign key
    violations), `503 DATABASE_UNAVAILABLE` and sanitized `500 DATABASE_ERROR`.
  - The `Driver` and `Connection` traits for database drivers.
- `rustgeek-postgres`: a PostgreSQL driver on `tokio-postgres`, with
  per-connection statement caching, re-preparation after schema changes, text
  binding for typed parameters (uuid, numeric, dates, enums) and decoding of
  numeric, uuid, date/time, interval, inet, JSON and array columns.
- `rustgeek-mysql`: a MySQL driver on `mysql_async`, with decoding of `DECIMAL`,
  date/time, `JSON`, `BIT` and binary columns and `last_insert_id`.
- `rustgeek-mongodb`: a MongoDB adapter with typed collections, a `find` builder,
  transactions and error mapping (duplicate keys become `409`).
- `rustgeek` features `database`, `postgres`, `mysql` and `mongodb` (off by
  default), the `rustgeek::database` module, `DatabaseSettings` for the
  `[database]` configuration section and `database::connect`, which picks the
  driver from the URL scheme.
- `tasks-api` example: a PostgreSQL-backed REST API with migrations, the query
  builder, a transaction, constraint errors and a docker-compose file.
- CI runs the database integration tests against PostgreSQL, MySQL and MongoDB,
  and checks the `rustgeek` feature combinations.

### Changed

- `GeekError` stores its details boxed, so its size no longer depends on
  `serde_json` features.
- `Cargo.lock` tracks the newest dependency releases. On Rust 1.85, regenerate it
  with `cargo update` (and pin `mysql_async` to 0.36 with the `mysql` feature).

## [0.3.0] - 2026-12-22

The *Application layer* milestone.

### Added

- `rustgeek-validation`: the `Validate` trait and a fluent `Validator` with
  `required`, length, numeric range, `email`, `url`, `one_of`, `matches`, `custom`
  and nested rules, per-element collection rules, cross-field checks and custom
  messages. Failures render as `422 VALIDATION_ERROR` with per-field messages.
- `Valid<E>` extractor, which validates `Json`, `Query` and `Path` payloads before
  the handler runs.
- `rustgeek-di`: a typed dependency injection container with singleton, scoped and
  transient lifetimes, trait-object bindings, optional and fallible dependencies, the
  `Injectable` trait, and startup validation of missing dependencies, cycles and
  singletons capturing request-scoped services.
- `Inject<T>` extractor and per-request scopes shared by every resolution within a
  request.
- Controllers: the `Controller` trait groups routes under a prefix with shared and
  per-route middleware, and is constructed per request through the container.
- `GeekApp::services`, `GeekApp::controller` and `GeekApp::try_into_service`; the
  configuration loaded by `GeekApp::from_config` is injectable.
- `GeekApp::error_handler` and `ErrorResponse`: one hook that every error response
  passes through, including `404`, `405`, timeouts, panics and middleware errors.
- `ErrorInfo` carries the error details and exposes the sanitized
  `public_message`.
- `DEPENDENCY_ERROR` code for unregistered services and failing factories.
- `layered-api` example: repositories, services and controllers wired by dependency
  injection, with validated DTOs, domain errors and a centralized error handler.
- `rustgeek::di` and `rustgeek::validation` modules, and the corresponding prelude
  items.

### Changed

- `ErrorInfo` implements `PartialEq` but no longer `Eq`.
- The `crud-api` example validates requests with `Valid`.

## [0.2.0] - 2026-12-22

The *Core developer experience* milestone.

### Added

- `rustgeek-middleware`: the `Middleware` trait, `Next`, `from_fn` closures and a
  deterministic onion pipeline of global, group and route middleware.
- Built-in middleware: `RequestIdMiddleware` (`x-request-id` generation and
  propagation), `Logger` (structured `tracing` request logging with status-based
  levels) and `SecurityHeaders` (secure default response headers, opt-in HSTS).
- Route groups with shared prefixes and middleware, nestable to any depth.
- `RequestId` extractor.
- `MatchedRoute` and `ErrorInfo` response extensions, which let middleware see the
  matched route pattern and the error behind an error response.
- `rustgeek-config`: layered configuration from defaults, TOML, YAML and JSON files,
  `.env` files, `GEEK_`-prefixed environment variables and overrides, with profiles
  (`GEEK_PROFILE`, `geek.{profile}.toml`), required keys, validation rules,
  `${VAR}` / `${VAR:-default}` secret injection, lenient typed extraction and the
  redacting `Secret<T>` wrapper. Errors and `Debug` output never include values.
- `GeekApp::from_config` and `GeekApp::run`, driven by the typed `ServerSettings`.
- `rustgeek::logging`, which configures `tracing-subscriber` from `LoggingSettings`
  in pretty, compact or JSON format, with `RUST_LOG` taking precedence.
- `logging` and `yaml` cargo features on the `rustgeek` facade, enabled by default.

### Changed

- The `crud-api` example serves `/api/v1/users`, loads `geek.toml` with a production
  profile, protects writes with an injected API key and uses the built-in middleware.

## [0.1.0] - 2026-12-22

The *Foundation* milestone.

### Added

- Cargo workspace with shared metadata, lints and a pinned stable toolchain.
- `rustgeek-error`: unified `GeekError` with stable codes, structured details and a
  consistent JSON error format; server errors are sanitized.
- `rustgeek-core`: buffered and streaming `Body`, `IntoResponse`, `Html`, typed
  `AppState`, the `Service` contract, `PathParams`, `RemoteAddr`, shutdown signals and
  panic isolation.
- `rustgeek-router`: trie-based router with static, parameter, constrained parameter
  and wildcard segments, deterministic precedence with backtracking, 404/405
  detection, automatic `HEAD`, named routes and URL generation.
- `rustgeek-context`: request-scoped `RequestContext` with body limits, query parsing,
  extensions and shared state access.
- `rustgeek-serializer`: `Json<T>` responses and JSON decoding with 400/422 error
  classification.
- `rustgeek-controller`: async `Handler` abstraction and the `Path`, `Query`, `Json`,
  `State`, `Extension` and raw-request extractors.
- `rustgeek-http`: Hyper-based HTTP/1.1 and HTTP/2 transport with graceful shutdown,
  connection limits and header read timeouts.
- `rustgeek`: `GeekApp` application kernel with request timeouts, automatic
  `OPTIONS`, fallbacks, in-process testing through `GeekService`, and the prelude.
- `hello-world` and `crud-api` examples.
- GitHub Actions CI: formatting, clippy, cross-platform tests, MSRV, security audit
  and documentation.

[Unreleased]: https://github.com/brothergiez/rustgeek/compare/v1.2.5...HEAD
[1.2.5]: https://github.com/brothergiez/rustgeek/compare/v1.2.4...v1.2.5
[1.2.4]: https://github.com/brothergiez/rustgeek/compare/v1.2.3...v1.2.4
[1.2.3]: https://github.com/brothergiez/rustgeek/compare/v1.2.2...v1.2.3
[1.2.2]: https://github.com/brothergiez/rustgeek/compare/v1.2.1...v1.2.2
[1.2.1]: https://github.com/brothergiez/rustgeek/compare/v1.2.0...v1.2.1
[1.2.0]: https://github.com/brothergiez/rustgeek/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/brothergiez/rustgeek/compare/v1.0.1...v1.1.0
[1.0.1]: https://github.com/brothergiez/rustgeek/compare/v1.0.0...v1.0.1
[1.0.0]: https://github.com/brothergiez/rustgeek/compare/508873c...v1.0.0
[0.7.0]: https://github.com/brothergiez/rustgeek/compare/83cc79d...508873c
[0.6.0]: https://github.com/brothergiez/rustgeek/compare/8104cdc...83cc79d
[0.5.0]: https://github.com/brothergiez/rustgeek/compare/dca687c...8104cdc
[0.4.0]: https://github.com/brothergiez/rustgeek/compare/680a34c...dca687c
[0.3.0]: https://github.com/brothergiez/rustgeek/compare/e39c458...680a34c
[0.2.0]: https://github.com/brothergiez/rustgeek/compare/7a833d3...e39c458
[0.1.0]: https://github.com/brothergiez/rustgeek/commits/7a833d3
