# forgeapi-mysql

The MySQL driver of the [ForgeApi](https://github.com/brothergiez/forge-api)
framework, built on [`mysql_async`](https://crates.io/crates/mysql_async).
Pooling, transactions, the query builder and migrations come from
[`forgeapi-database`](../forgeapi-database).

```rust,ignore
let db = forgeapi_mysql::connect(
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
  `DbError::Constraint`, which ForgeApi turns into `409 Conflict` where relevant.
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

The integration tests run against a real server when `FORGEAPI_TEST_MYSQL_URL`
is set:

```sh
docker run -d --name forgeapi-mysql -e MYSQL_ROOT_PASSWORD=forge \
    -e MYSQL_DATABASE=forge_test -p 53306:3306 mysql:8.4
FORGEAPI_TEST_MYSQL_URL=mysql://root:forge@localhost:53306/forge_test \
    cargo test -p forgeapi-mysql
```

Most applications should enable the `mysql` feature of the
[`forgeapi`](../forgeapi) facade instead of depending on this crate directly.
