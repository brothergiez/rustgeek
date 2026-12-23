# Changelog

All notable changes to ForgeApi are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and
this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.7.0] - 2026-12-23

The *Advanced features* milestone.

### Added

- `forgeapi-cache` (`cache` feature): the `CacheStore` contract, an in-memory LRU
  store, a typed `Cache` with namespaces and TTLs, and the `CacheResponses`
  middleware.
- `forgeapi-jobs` (`jobs` feature): typed jobs with retries, backoff, timeouts,
  delayed dispatch and failed job storage; `Worker`; `Scheduler` with interval and
  UTC cron tasks; an in-memory queue and, with `database`, a PostgreSQL and MySQL
  queue.
- `forgeapi-redis` (`redis` feature): a Redis cache store and job queue.
- `forgeapi-realtime` (`realtime` feature): server-sent events and WebSockets with
  origin checks, message limits and clean shutdown.
- `forgeapi-multipart` (`multipart` feature): streaming `multipart/form-data`.
- `forgeapi-storage` (`storage` feature): a file storage trait with local disk and
  in-memory implementations.
- `BodyLimit` middleware, to change the request body limit of some routes.
- `ConnectionHandle` in request extensions and the `EndOnShutdown` response marker.
- `ForgeService::container`.
- The `media-api` example.

### Changed

- On shutdown the server now waits for upgraded connections and other holders of a
  `ConnectionHandle`, within the shutdown timeout.
- Upgraded connections now count towards `max_connections`.

### Known limitations

- Redis and PostgreSQL connections are not encrypted.

## [0.6.0] - 2026-12-23

The *Developer tooling* milestone.

### Added

- `forgeapi-cli`: the `forge` command line tool.
  - `forge new` scaffolds a layered project with a passing test.
  - `make:controller`, `make:service`, `make:model`, `make:middleware` and
    `make:migration`.
  - `migrate`, `migrate:status` and `migrate:rollback` (also
    `migrate create|up|status|rollback`) for PostgreSQL and MySQL.
  - `serve`, `build`, `test`, `check`, `routes` and `openapi:generate`.
- `forgeapi-macros`: `#[derive(Validate)]`, `#[derive(Injectable)]`,
  `#[derive(ApiSchema)]`, `#[controller]` and `#[routes]` (`macros` feature, on by
  default).
- `forgeapi-openapi`: OpenAPI 3.1 documents and Swagger UI at `/openapi.json` and
  `/docs` (`openapi` feature).
- `forgeapi-testing`: `TestClient`, an in-process client (`testing` feature), and
  `ForgeApp::into_test_client`.
- `Middleware::requires_authentication`, which marks protected routes in
  documentation and `forge routes`.
- `FORGEAPI_INTROSPECT`: serving writes the routes and OpenAPI document to the
  named file instead of listening.

### Changed

- The `layered-api` example uses the macros, OpenAPI and the test client.

## [0.5.0] - 2026-12-23

The *Security* milestone.

### Added

- `forgeapi-auth`: authentication and authorization.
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
- `forgeapi` feature `auth` (off by default), the `forgeapi::auth` module with
  `AuthSettings` for the `[auth]` section, and `CorsSettings` for `[cors]`.
- `authentication` example: a secured REST API.

### Changed

- The minimum supported Rust version is now 1.88 (was 1.85). Dependencies of
  the `auth` feature require it, and the `mysql_async` version pin is no longer
  needed.

## [0.4.0] - 2026-12-22

The *Database* milestone.

### Added

- `forgeapi-database`: the driver-agnostic SQL layer.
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
- `forgeapi-postgres`: a PostgreSQL driver on `tokio-postgres`, with
  per-connection statement caching, re-preparation after schema changes, text
  binding for typed parameters (uuid, numeric, dates, enums) and decoding of
  numeric, uuid, date/time, interval, inet, JSON and array columns.
- `forgeapi-mysql`: a MySQL driver on `mysql_async`, with decoding of `DECIMAL`,
  date/time, `JSON`, `BIT` and binary columns and `last_insert_id`.
- `forgeapi-mongodb`: a MongoDB adapter with typed collections, a `find` builder,
  transactions and error mapping (duplicate keys become `409`).
- `forgeapi` features `database`, `postgres`, `mysql` and `mongodb` (off by
  default), the `forgeapi::database` module, `DatabaseSettings` for the
  `[database]` configuration section and `database::connect`, which picks the
  driver from the URL scheme.
- `tasks-api` example: a PostgreSQL-backed REST API with migrations, the query
  builder, a transaction, constraint errors and a docker-compose file.
- CI runs the database integration tests against PostgreSQL, MySQL and MongoDB,
  and checks the `forgeapi` feature combinations.

### Changed

- `ForgeError` stores its details boxed, so its size no longer depends on
  `serde_json` features.
- `Cargo.lock` tracks the newest dependency releases. On Rust 1.85, regenerate it
  with `cargo update` (and pin `mysql_async` to 0.36 with the `mysql` feature).

## [0.3.0] - 2026-12-22

The *Application layer* milestone.

### Added

- `forgeapi-validation`: the `Validate` trait and a fluent `Validator` with
  `required`, length, numeric range, `email`, `url`, `one_of`, `matches`, `custom`
  and nested rules, per-element collection rules, cross-field checks and custom
  messages. Failures render as `422 VALIDATION_ERROR` with per-field messages.
- `Valid<E>` extractor, which validates `Json`, `Query` and `Path` payloads before
  the handler runs.
- `forgeapi-di`: a typed dependency injection container with singleton, scoped and
  transient lifetimes, trait-object bindings, optional and fallible dependencies, the
  `Injectable` trait, and startup validation of missing dependencies, cycles and
  singletons capturing request-scoped services.
- `Inject<T>` extractor and per-request scopes shared by every resolution within a
  request.
- Controllers: the `Controller` trait groups routes under a prefix with shared and
  per-route middleware, and is constructed per request through the container.
- `ForgeApp::services`, `ForgeApp::controller` and `ForgeApp::try_into_service`; the
  configuration loaded by `ForgeApp::from_config` is injectable.
- `ForgeApp::error_handler` and `ErrorResponse`: one hook that every error response
  passes through, including `404`, `405`, timeouts, panics and middleware errors.
- `ErrorInfo` carries the error details and exposes the sanitized
  `public_message`.
- `DEPENDENCY_ERROR` code for unregistered services and failing factories.
- `layered-api` example: repositories, services and controllers wired by dependency
  injection, with validated DTOs, domain errors and a centralized error handler.
- `forgeapi::di` and `forgeapi::validation` modules, and the corresponding prelude
  items.

### Changed

- `ErrorInfo` implements `PartialEq` but no longer `Eq`.
- The `crud-api` example validates requests with `Valid`.

## [0.2.0] - 2026-12-22

The *Core developer experience* milestone.

### Added

- `forgeapi-middleware`: the `Middleware` trait, `Next`, `from_fn` closures and a
  deterministic onion pipeline of global, group and route middleware.
- Built-in middleware: `RequestIdMiddleware` (`x-request-id` generation and
  propagation), `Logger` (structured `tracing` request logging with status-based
  levels) and `SecurityHeaders` (secure default response headers, opt-in HSTS).
- Route groups with shared prefixes and middleware, nestable to any depth.
- `RequestId` extractor.
- `MatchedRoute` and `ErrorInfo` response extensions, which let middleware see the
  matched route pattern and the error behind an error response.
- `forgeapi-config`: layered configuration from defaults, TOML, YAML and JSON files,
  `.env` files, `FORGE_`-prefixed environment variables and overrides, with profiles
  (`FORGE_PROFILE`, `forge.{profile}.toml`), required keys, validation rules,
  `${VAR}` / `${VAR:-default}` secret injection, lenient typed extraction and the
  redacting `Secret<T>` wrapper. Errors and `Debug` output never include values.
- `ForgeApp::from_config` and `ForgeApp::run`, driven by the typed `ServerSettings`.
- `forgeapi::logging`, which configures `tracing-subscriber` from `LoggingSettings`
  in pretty, compact or JSON format, with `RUST_LOG` taking precedence.
- `logging` and `yaml` cargo features on the `forgeapi` facade, enabled by default.

### Changed

- The `crud-api` example serves `/api/v1/users`, loads `forge.toml` with a production
  profile, protects writes with an injected API key and uses the built-in middleware.

## [0.1.0] - 2026-12-22

The *Foundation* milestone.

### Added

- Cargo workspace with shared metadata, lints and a pinned stable toolchain.
- `forgeapi-error`: unified `ForgeError` with stable codes, structured details and a
  consistent JSON error format; server errors are sanitized.
- `forgeapi-core`: buffered and streaming `Body`, `IntoResponse`, `Html`, typed
  `AppState`, the `Service` contract, `PathParams`, `RemoteAddr`, shutdown signals and
  panic isolation.
- `forgeapi-router`: trie-based router with static, parameter, constrained parameter
  and wildcard segments, deterministic precedence with backtracking, 404/405
  detection, automatic `HEAD`, named routes and URL generation.
- `forgeapi-context`: request-scoped `RequestContext` with body limits, query parsing,
  extensions and shared state access.
- `forgeapi-serializer`: `Json<T>` responses and JSON decoding with 400/422 error
  classification.
- `forgeapi-controller`: async `Handler` abstraction and the `Path`, `Query`, `Json`,
  `State`, `Extension` and raw-request extractors.
- `forgeapi-http`: Hyper-based HTTP/1.1 and HTTP/2 transport with graceful shutdown,
  connection limits and header read timeouts.
- `forgeapi`: `ForgeApp` application kernel with request timeouts, automatic
  `OPTIONS`, fallbacks, in-process testing through `ForgeService`, and the prelude.
- `hello-world` and `crud-api` examples.
- GitHub Actions CI: formatting, clippy, cross-platform tests, MSRV, security audit
  and documentation.

[Unreleased]: https://github.com/brothergiez/forge-api/compare/v0.7.0...HEAD
[0.7.0]: https://github.com/brothergiez/forge-api/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/brothergiez/forge-api/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/brothergiez/forge-api/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/brothergiez/forge-api/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/brothergiez/forge-api/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/brothergiez/forge-api/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/brothergiez/forge-api/releases/tag/v0.1.0
