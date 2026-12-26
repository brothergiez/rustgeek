# rustgeek-mssql

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["mssql"] }
rustgeek-database = "=1.2.0"
rustgeek-mssql = "=1.2.0"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

The SQL Server driver of the [RustGeek](https://github.com/brothergiez/rustgeek)
framework, built on [`tiberius`](https://crates.io/crates/tiberius). Pooling,
transactions, the query builder and migrations come from
[`rustgeek-database`](../rustgeek-database).

```rust,ignore
let db = rustgeek_mssql::connect(
    "mssql://sa:secret@localhost:1433/app",
    PoolOptions::new().max_connections(20),
)
.await?;

let user: User = db
    .query("SELECT id, email FROM users WHERE id = @P1")
    .bind(1)
    .fetch_one()
    .await?;

let id: i64 = db
    .sql(Insert::into("users").value("email", "ana@example.com").returning(["id"]))
    .fetch_one()
    .await?;
```

- Statements use `@P1`, `@P2`, … placeholders.
- `INSERT`, `UPDATE` and `DELETE` return rows with `OUTPUT`, through the query
  builder's `returning`.
- `DECIMAL`, `UNIQUEIDENTIFIER`, date and time values decode to text.
  `DATETIMEOFFSET` keeps its offset.
- Unique, foreign key, not-null and check violations map to
  `DbError::Constraint`.
- The database job queue is not implemented for SQL Server. Use PostgreSQL,
  MySQL, Redis or the memory queue.

## TLS

Connections encrypt by default and check the server certificate against the
public root authorities. A local Docker server presents a self-signed
certificate, so add `trust_server_certificate=true`. Set `encrypt=false` only
on a network you fully trust.

```text
mssql://sa:secret@localhost:1433/app?trust_server_certificate=true
```

`sqlserver://` is accepted as well as `mssql://`.

## Testing

The integration tests run against a real server when `RUSTGEEK_TEST_MSSQL_URL`
is set. The official image is amd64:

```sh
docker run -d --name geek-mssql --platform linux/amd64 \
    -e ACCEPT_EULA=Y -e MSSQL_SA_PASSWORD='Geek_test1' \
    -p 51433:1433 mcr.microsoft.com/mssql/server:2022-latest
RUSTGEEK_TEST_MSSQL_URL='mssql://sa:Geek_test1@localhost:51433/master?trust_server_certificate=true' \
    cargo test -p rustgeek-mssql
```

Most applications should enable the `mssql` feature of the
[`rustgeek`](../rustgeek) facade instead of depending on this crate directly.
