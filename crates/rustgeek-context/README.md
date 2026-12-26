# rustgeek-context

## Install

`rustgeek` already depends on this crate. Applications should pin the facade:

```toml
[dependencies]
rustgeek = "=1.2.4"
```

Depend on this crate directly only when the application uses it without the facade:

```toml
[dependencies]
rustgeek-context = "=1.2.0"
```

See [Install each crate](../../docs/wiki/Install.md).

The request-scoped `RequestContext` of the [RustGeek](https://github.com/brothergiez/rustgeek)
framework.

A context owns everything known about a single request: method, URI, headers, path
parameters, the (lazily buffered) body, the matched route, request-scoped extensions and
a shared handle to the read-only application state. Contexts are never global and are
owned by exactly one request at a time.

Most applications should depend on the [`rustgeek`](../rustgeek) facade instead.
