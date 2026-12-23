# forgeapi-redis

Redis for the [ForgeApi](https://github.com/brothergiez/forge-api) framework: a
`CacheStore` and a background job `QueueStore` sharing one reconnecting
connection. Use it through the facade's `redis` feature.

`rediss://` URLs connect over TLS and check the server's certificate and host
name. For a private authority, use `Redis::connect_with_root_cert`. `redis://`
URLs are not encrypted.
