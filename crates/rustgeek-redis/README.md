# rustgeek-redis

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["redis"] }
rustgeek-cache = "=1.2.1"
rustgeek-jobs = "=1.2.1"
rustgeek-redis = "=1.2.1"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

Redis for the [RustGeek](https://github.com/brothergiez/rustgeek) framework: a
`CacheStore` and a background job `QueueStore` sharing one reconnecting
connection. Use it through the facade's `redis` feature.

`rediss://` URLs connect over TLS and check the server's certificate and host
name. For a private authority, use `Redis::connect_with_root_cert`. `redis://`
URLs are not encrypted.
