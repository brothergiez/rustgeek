# forgeapi-cache

Caching for the [ForgeApi](https://github.com/brothergiez/forge-api) framework:
a `CacheStore` contract, a bounded in-memory store, a typed `Cache` handle with
namespaces and expiry, and a response caching middleware. The Redis store is in
`forgeapi-redis`. Use it through the facade's `cache` feature.
