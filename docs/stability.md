# Stability

ForgeApi follows [Semantic Versioning](https://semver.org) from `1.0.0`. Code
written for a `1.x` release compiles and behaves the same with later `1.x`
releases. CI compares the public API with the previous release using
`cargo-semver-checks`.

## What is covered

- The public API of the `forgeapi` facade and of the component crates, with all
  their features.
- Behaviour that applications depend on: routing rules, the JSON error format
  and error codes, configuration keys, metric names and the health endpoints.
- The `forge` command line: its commands and options. The code it generates may
  improve in any release.

## What may change in a minor release

- **Items hidden from the documentation** (`#[doc(hidden)]`). They exist for the
  macros and for ForgeApi's own crates.
- **The `mongodb` feature's driver types.** `forgeapi::database::mongodb`
  re-exports the `mongodb` and `bson` crates; a new major version of either may
  be adopted in a minor release of ForgeApi.
- **The minimum supported Rust version**, currently 1.88.
- **Log messages** and their fields, and the text of error messages.
- **Defaults that protect a server**, such as limits and timeouts, when a safer
  value is needed. The changelog says so.

Security fixes may change behaviour in any release, when that is the only way to
close a hole.

## How the API can grow

- Enums and structs that may gain variants or fields are `#[non_exhaustive]`:
  match them with a wildcard arm and build them with their constructors.
- Traits you implement, such as `Middleware`, `CacheStore`, `QueueStore`,
  `TokenStore`, `Storage` and the database `Driver`, only gain methods that have
  default implementations.
- `Handler`, `Dependency`, `Dependencies` and `MongoResultExt` are sealed.

## Deprecation

An item is marked `#[deprecated]`, with its replacement, for at least one minor
release before the next major version removes it.

## Using the component crates

All ForgeApi crates are released together with the same version and depend on
each other exactly. Prefer the `forgeapi` facade, which selects components with
features.
