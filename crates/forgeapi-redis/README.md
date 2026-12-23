# forgeapi-redis

Redis for the [ForgeApi](https://github.com/brothergiez/forge-api) framework: a
`CacheStore` and a background job `QueueStore` sharing one reconnecting
connection. Use it through the facade's `redis` feature.

Connections are not encrypted: `rediss://` URLs are not supported yet.
