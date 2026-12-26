# rustgeek-sqlite

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["sqlite"] }
rustgeek-database = "=1.2.0"
rustgeek-sqlite = "=1.2.1"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

The SQLite driver of the [RustGeek](https://github.com/brothergiez/rustgeek)
framework, built on [`rusqlite`](https://crates.io/crates/rusqlite). Pooling,
transactions, the query builder and migrations come from
[`rustgeek-database`](../rustgeek-database).

```rust,ignore
let db = rustgeek_sqlite::connect(
    "sqlite:app.db",
    PoolOptions::new().max_connections(4),
)
.await?;

let user: User = db
    .query("SELECT id, email FROM users WHERE id = ?")
    .bind(user_id)
    .fetch_one()
    .await?;
```

- URLs are `sqlite:app.db`, `sqlite:///var/lib/app.db` or `sqlite::memory:`.
- Each connection turns on foreign keys and waits up to five seconds when the
  database is busy.
- A `:memory:` database belongs to one connection. Use `max_connections(1)`,
  or a file, when the pool would otherwise open several.
- Integers decode as `i64`, reals as `f64`, and blobs as bytes. JSON stored as
  text stays text unless the application parses it.
- The database job queue stays on PostgreSQL and MySQL. SQLite does not
  support `FOR UPDATE SKIP LOCKED`.

Most applications should enable the `sqlite` feature of the
[`rustgeek`](../rustgeek) facade instead of depending on this crate directly.
