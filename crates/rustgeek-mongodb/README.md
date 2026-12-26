# rustgeek-mongodb

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["mongodb"] }
rustgeek-database = "=1.2.0"
rustgeek-mongodb = "=1.2.0"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

The MongoDB adapter of the [RustGeek](https://github.com/brothergiez/rustgeek)
framework. It wraps the official [`mongodb`](https://crates.io/crates/mongodb)
driver with the conventions of RustGeek's SQL layer:

- `Mongo::connect(url, PoolOptions)` connects to the database named in the URL
  and checks that it is reachable. The driver pools connections; the pool
  options bound its size and server selection time.
- `Collection<T>` offers typed `find_one`, `get` (or `NotFound`), `find` with
  `sort`/`skip`/`limit`, `count`, `insert_one`, `insert_many`, `update_one`,
  `update_many`, `replace_one`, `delete_one`, `delete_many` and `aggregate`.
- Failures are `DbError`s: duplicate keys become unique violations
  (`409 Conflict`), missing documents `404 Not Found` and unreachable servers
  `503 Service Unavailable`.
- `Mongo::transaction` commits or aborts a multi-document transaction (replica
  sets and sharded clusters only).

```rust,ignore
let mongo = Mongo::connect("mongodb://localhost:27017/app", PoolOptions::new()).await?;
let users = mongo.collection::<User>("users");

users.insert_one(&user).await?;
let ana = users.get(doc! { "email": "ana@example.com" }).await?;
let page = users
    .find(doc! { "active": true })
    .sort(doc! { "created_at": -1 })
    .limit(20)
    .fetch_all()
    .await?;
```

For operations without a wrapper, use `Collection::inner` and convert errors
with `MongoResultExt::into_db`:

```rust,ignore
users.inner().create_index(index).await.into_db()?;
```

## Testing

The integration tests run against a real server when
`RUSTGEEK_TEST_MONGODB_URL` is set. Transactions need a replica set:

```sh
docker run -d --name rustgeek-mongo -p 57017:27017 mongo:8 --replSet rs0 --bind_ip_all
docker exec rustgeek-mongo mongosh --eval 'rs.initiate()'
RUSTGEEK_TEST_MONGODB_URL='mongodb://localhost:57017/geek_test?directConnection=true' \
    cargo test -p rustgeek-mongodb
```

Most applications should enable the `mongodb` feature of the
[`rustgeek`](../rustgeek) facade instead of depending on this crate directly.
