# Caching

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["cache"] }
rustgeek-cache = "=1.2.1"
# add feature "redis" and rustgeek-redis = "=1.2.1" to share the cache
```

## A cache

```rust
use std::time::Duration;
use rustgeek::cache::Cache;

let cache = Cache::memory();          // in this process, up to 10,000 entries and 64 MiB
let users = cache.namespaced("users"); // keys become users:…

users.set_for("42", &user, Duration::from_secs(60)).await?;
let found: Option<User> = users.get("42").await?;
users.delete("42").await?;
```

Values are serialized, so any `Serialize + DeserializeOwned` type can be cached.

## Computing once

`remember` returns the cached value, or computes it, stores it and returns it.
Errors are not cached.

```rust
let report = cache
    .remember("daily-report", Duration::from_secs(300), || build_report(&db))
    .await?;
```

## Redis

```rust
use rustgeek::redis::Redis;

let redis = Redis::connect("redis://127.0.0.1:6379").await?.prefix("my-api");
let cache = redis.cache();
```

- `prefix` keeps the keys of several applications apart in one Redis; the
  default prefix is `geek`.
- A `rediss://` URL connects over TLS.
- Store the `Cache` in the container or as state, like any service.

## Caching responses

`CacheResponses` answers repeated `GET` requests without running the handler:

```rust
use rustgeek::cache::CacheResponses;

let pages = CacheResponses::new(cache.clone(), Duration::from_secs(30));

app.group("/products", |products| {
    products.middleware(pages.clone());
    products.get("/", list_products);
    products.get("/:id<uint>", show_product);
});
```

After a write, remove the cached responses of the affected paths:

```rust
async fn update_product(pages: State<CacheResponses>, /* … */) -> GeekResult<StatusCode> {
    // … save the change …
    pages.invalidate("/products").await?; // every path starting with /products
    Ok(StatusCode::NO_CONTENT)
}
```

It errs on the side of correctness:

- Requests with `Authorization`, `Cookie` or `x-api-key` are never answered from
  the cache, so one user's data is not served to another.
- Only `200` responses are stored, and not those with cookies or a private
  `Cache-Control`.

## Choosing what to cache

| Cache | Good for |
|---|---|
| `remember` around a query or computation | Expensive results shared by all users |
| `CacheResponses` on a route | Public, read-heavy endpoints whose data changes slowly |

Always set a time to live, and invalidate explicitly when users expect to see
their own change immediately.
