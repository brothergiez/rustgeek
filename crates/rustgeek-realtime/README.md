# rustgeek-realtime

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["realtime"] }
rustgeek-realtime = "=1.2.1"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

Server-sent events and WebSockets for the
[RustGeek](https://github.com/brothergiez/rustgeek) framework. Both end cleanly
when the server shuts down. Use it through the facade's `realtime` feature.
