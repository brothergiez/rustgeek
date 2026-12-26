# rustgeek-router

## Install

`rustgeek` already depends on this crate. Applications should pin the facade:

```toml
[dependencies]
rustgeek = "=1.2.4"
```

Depend on this crate directly only when the application uses it without the facade:

```toml
[dependencies]
rustgeek-router = "=1.2.0"
```

See [Install each crate](../../docs/wiki/Install.md).

The routing engine of the [RustGeek](https://github.com/brothergiez/rustgeek) framework.

- Segment trie with `O(segments)` static lookups.
- Static, parameter (`:id`), constrained parameter (`:id<int>`) and wildcard (`*path`) segments.
- Deterministic precedence: static > parameter > wildcard, with backtracking.
- `404 Not Found` vs `405 Method Not Allowed` detection with the allowed method list.
- Automatic `HEAD` support for `GET` routes.
- Named routes and URL generation.

The router is generic over the endpoint type, so it can be used independently of the
rest of the framework. Most applications should depend on the [`rustgeek`](../rustgeek)
facade instead.
