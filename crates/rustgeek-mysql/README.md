# rustgeek-mysql

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["mysql"] }
rustgeek-database = "=1.2.0"
rustgeek-mysql = "=1.2.0"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

The MySQL driver of the [RustGeek](https://github.com/brothergiez/rustgeek)
framework, built on [`mysql_async`](https://crates.io/crates/mysql_async).
Pooling, transactions, the query builder and migrations come from
[`rustgeek-database`](../rustgeek-database).

```rust,ignore
let db = rustgeek_mysql::connect(
    "mysql://app:secret@localhost:3306/app",
    PoolOptions::new().max_connections(20),
)
.await?;

let user: User = db
    .query("SELECT id, email FROM users WHERE id = ?")
    .bind(user_id)
    .fetch_one()
    .await?;

let result = db
    .sql(Insert::into("users").value("email", "ana@example.com"))
    .execute()
    .await?;
let id = result.last_insert_id();
```

- Statements run through the binary protocol and are cached per connection.
- `DECIMAL`, date and time values decode to their text form (`19.99`,
  `2026-12-22`, `2026-12-22T14:00:26.5`), `JSON` to JSON, `BIT` to integers and
  binary strings to bytes. `TINYINT(1)` decodes into `bool` fields.
- Arrays are sent as JSON, so they can be stored in `JSON` columns.
- Duplicate key, foreign key, not-null and check violations map to
  `DbError::Constraint`, which RustGeek turns into `409 Conflict` where relevant.
- MySQL commits DDL implicitly: migrations that change the schema cannot be
  rolled back if they fail halfway.

## TLS

Connections are **not encrypted** by default. Add `require_ssl=true` to require
TLS with a valid certificate for the host, or `ssl_ca=/path/to/ca.pem` for a
private authority:

```text
mysql://app:secret@db.internal/app?ssl_ca=/etc/ssl/db-ca.pem
```

## Testing

The integration tests run against a real server when `RUSTGEEK_TEST_MYSQL_URL`
is set:

```sh
docker run -d --name rustgeek-mysql -e MYSQL_ROOT_PASSWORD=geek \
    -e MYSQL_DATABASE=geek_test -p 53306:3306 mysql:8.4
RUSTGEEK_TEST_MYSQL_URL=mysql://root:geek@localhost:53306/geek_test \
    cargo test -p rustgeek-mysql
```

Most applications should enable the `mysql` feature of the
[`rustgeek`](../rustgeek) facade instead of depending on this crate directly.
