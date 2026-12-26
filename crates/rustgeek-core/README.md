# rustgeek-core

## Install

`rustgeek` already depends on this crate. Applications should pin the facade:

```toml
[dependencies]
rustgeek = "=1.2.4"
```

Depend on this crate directly only when the application uses it without the facade:

```toml
[dependencies]
rustgeek-core = "=1.2.0"
```

See [Install each crate](../../docs/wiki/Install.md).

Core primitives of the [RustGeek](https://github.com/brothergiez/rustgeek) framework.

- `Body`: the request/response body (buffered or streaming).
- `IntoResponse`: conversion of handler return values into HTTP responses.
- `AppState`: typed, immutable, shared application state.
- `Service`: the contract between the HTTP transport and the application kernel.
- `PathParams`: decoded route parameters.
- `ErrorInfo` and `MatchedRoute`: response extensions describing the error and the
  route behind a response.
- Lifecycle utilities such as `shutdown_signal` and panic isolation.

The core does not depend on any optional framework module (database, auth, cache...).
Most applications should depend on the [`rustgeek`](../rustgeek) facade instead.
