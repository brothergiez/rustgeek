# rustgeek-cache

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["cache"] }
rustgeek-cache = "=1.2.1"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

Caching for the [RustGeek](https://github.com/brothergiez/rustgeek) framework:
a `CacheStore` contract, a bounded in-memory store, a typed `Cache` handle with
namespaces and expiry, and a response caching middleware. The Redis store is in
`rustgeek-redis`. Use it through the facade's `cache` feature.
