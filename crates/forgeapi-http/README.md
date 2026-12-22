# forgeapi-http

The HTTP transport of the [ForgeApi](https://github.com/brothergiez/forge-api) framework.

Built on [Hyper](https://hyper.rs) and [Tokio](https://tokio.rs), it accepts TCP
connections, speaks HTTP/1.1 and HTTP/2, and forwards every request to a
`forgeapi_core::Service`.

- Graceful shutdown with a configurable drain timeout.
- Optional bound on concurrent connections (back-pressure on `accept`).
- Header read timeout against slow-loris clients.
- The peer address is exposed as a `RemoteAddr` request extension.

Most applications should depend on the [`forgeapi`](../forgeapi) facade instead.
