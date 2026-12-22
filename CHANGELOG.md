# Changelog

All notable changes to ForgeApi are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and
this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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

[Unreleased]: https://github.com/brothergiez/forge-api/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/brothergiez/forge-api/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/brothergiez/forge-api/releases/tag/v0.1.0
