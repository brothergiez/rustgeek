# rustgeek-cache

Caching for the [RustGeek](https://github.com/brothergiez/rustgeek) framework:
a `CacheStore` contract, a bounded in-memory store, a typed `Cache` handle with
namespaces and expiry, and a response caching middleware. The Redis store is in
`rustgeek-redis`. Use it through the facade's `cache` feature.
