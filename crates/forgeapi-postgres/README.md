# forgeapi-postgres

The PostgreSQL driver of the [ForgeApi](https://github.com/brothergiez/forge-api)
framework, built on [`tokio-postgres`](https://crates.io/crates/tokio-postgres).
Pooling, transactions, the query builder and migrations come from
[`forgeapi-database`](../forgeapi-database).

```rust,ignore
let db = forgeapi_postgres::connect(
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
  `DbError::Constraint`, which ForgeApi turns into `409 Conflict` where relevant.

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
`FORGEAPI_TEST_POSTGRES_URL` is set:

```sh
docker run -d --name forgeapi-pg -e POSTGRES_PASSWORD=forge -p 55432:5432 postgres:17-alpine
FORGEAPI_TEST_POSTGRES_URL=postgres://postgres:forge@localhost:55432/postgres \
    cargo test -p forgeapi-postgres
```

Most applications should enable the `postgres` feature of the
[`forgeapi`](../forgeapi) facade instead of depending on this crate directly.
