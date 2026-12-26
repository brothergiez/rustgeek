# rustgeek-http

## Install

`rustgeek` already depends on this crate. Applications should pin the facade:

```toml
[dependencies]
rustgeek = "=1.2.4"
```

Depend on this crate directly only when the application uses it without the facade:

```toml
[dependencies]
rustgeek-http = "=1.2.0"
```

HTTPS needs the facade feature `tls`. That feature uses this crate; the application does not list it separately.

See [Install each crate](../../docs/wiki/Install.md).

The HTTP transport of the [RustGeek](https://github.com/brothergiez/rustgeek) framework.

Built on [Hyper](https://hyper.rs) and [Tokio](https://tokio.rs), it accepts TCP
connections, speaks HTTP/1.1 and HTTP/2, and forwards every request to a
`rustgeek_core::Service`.

- Graceful shutdown with a configurable drain timeout.
- Optional bound on concurrent connections (back-pressure on `accept`).
- Header read timeout against slow-loris clients.
- The peer address is exposed as a `RemoteAddr` request extension.

Most applications should depend on the [`rustgeek`](../rustgeek) facade instead.
