# rustgeek-serializer

## Install

`rustgeek` already depends on this crate. Applications should pin the facade:

```toml
[dependencies]
rustgeek = "=1.2.4"
```

Depend on this crate directly only when the application uses it without the facade:

```toml
[dependencies]
rustgeek-serializer = "=1.2.0"
```

See [Install each crate](../../docs/wiki/Install.md).

JSON support for the [RustGeek](https://github.com/brothergiez/rustgeek) framework.

- `Json<T>` response wrapper with `Content-Type: application/json`.
- Strict JSON decoding that maps malformed payloads to `400 Bad Request` and
  structurally invalid payloads to `422 Unprocessable Entity`.
- `Content-Type` checks for JSON media types, including `+json` suffixes.

Most applications should depend on the [`rustgeek`](../rustgeek) facade instead.
