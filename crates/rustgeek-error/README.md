# rustgeek-error

## Install

`rustgeek` already depends on this crate. Applications should pin the facade:

```toml
[dependencies]
rustgeek = "=1.2.4"
```

Depend on this crate directly only when the application uses it without the facade:

```toml
[dependencies]
rustgeek-error = "=1.2.0"
```

See [Install each crate](../../docs/wiki/Install.md).

Unified error type for the [RustGeek](https://github.com/brothergiez/rustgeek) framework.

`GeekError` carries an HTTP status, a stable machine-readable code, a human-readable
message and optional structured details. Every error is rendered as a consistent JSON
document, and server errors never leak their internal cause to clients.

This crate is an internal building block. Most applications should depend on the
[`rustgeek`](../rustgeek) facade instead.
