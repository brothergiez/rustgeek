# rustgeek-postgres

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["postgres"] }
rustgeek-database = "=1.2.0"
rustgeek-postgres = "=1.2.0"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

The PostgreSQL driver of the [RustGeek](https://github.com/brothergiez/rustgeek)
framework, built on [`tokio-postgres`](https://crates.io/crates/tokio-postgres).
Pooling, transactions, the query builder and migrations come from
[`rustgeek-database`](../rustgeek-database).

```rust,ignore
let db = rustgeek_postgres::connect(
    "postgres://app:secret@localhost:5432/app",
    PoolOptions::new().max_connections(20),
)
.await?;

let user: User = db
    .query("SELECT id, email FROM users WHERE id = $1")
    .bind(user_id)
    .fetch_one()
    .await?;
```

- Statements are prepared once per connection and cached; a cached statement
  invalidated by a schema change is prepared again transparently.
- Parameters matching the column type are sent in binary. Other values are sent
  as text and converted by the server, so strings bind to `uuid`, `numeric`,
  `date`, `timestamptz`, `inet` and enum columns.
- `numeric`, `uuid`, date/time, interval and network values decode to their
  canonical text form, `json`/`jsonb` to JSON and arrays to arrays.
- Unique, foreign key, not-null and check violations map to
  `DbError::Constraint`, which RustGeek turns into `409 Conflict` where relevant.

## TLS

By default the connection is encrypted when the server offers it, without
checking who the server is. Add `sslmode=require` to require TLS with a valid
certificate for the host, and `sslrootcert=/path/to/ca.pem` for a private
authority:

```text
postgres://app:secret@db.internal/app?sslmode=require&sslrootcert=/etc/ssl/db-ca.pem
```

## Testing

The integration tests run against a real server when
`RUSTGEEK_TEST_POSTGRES_URL` is set:

```sh
docker run -d --name rustgeek-pg -e POSTGRES_PASSWORD=geek -p 55432:5432 postgres:17-alpine
RUSTGEEK_TEST_POSTGRES_URL=postgres://postgres:geek@localhost:55432/postgres \
    cargo test -p rustgeek-postgres
```

Most applications should enable the `postgres` feature of the
[`rustgeek`](../rustgeek) facade instead of depending on this crate directly.
