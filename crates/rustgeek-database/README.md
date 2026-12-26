# rustgeek-database

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["database"] }
rustgeek-database = "=1.2.0"
```

A SQL driver also pins its own crate, for example `rustgeek-mysql = "=1.2.0"`.

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

The driver-agnostic SQL layer of the
[RustGeek](https://github.com/brothergiez/rustgeek) framework.

- `Database`: a pooled handle with `query`/`sql` builders (`bind`, `fetch_one`,
  `fetch_all`, `fetch_optional`, `execute`), batches and transactions.
- `Pool` and `PoolOptions`: bounded pooling with acquire timeouts, health
  checks before reuse, idle timeouts and connection recycling.
- `Select`, `Insert`, `Update`, `Delete`, `col` and `Expr`: a query builder that
  renders parameterized SQL for PostgreSQL, MySQL, SQLite or SQL Server.
- `Row` and `FromRow`: result rows that decode into any `serde::Deserialize`
  type, by column name, by position or as a single scalar.
- `migrate`: versioned SQL migrations with checksums, locking, rollback and
  status.
- `DbError`: database failures, mapped to HTTP errors without leaking values.
- `driver`: the `Driver` and `Connection` traits implemented by
  [`rustgeek-postgres`](../rustgeek-postgres),
  [`rustgeek-mysql`](../rustgeek-mysql) and
  [`rustgeek-mssql`](../rustgeek-mssql).

```rust,ignore
#[derive(Deserialize)]
struct User {
    id: i64,
    email: String,
}

let user: User = db
    .query(Select::from("users").filter(col("email").eq(email)))
    .fetch_one()
    .await?;

let id: i64 = db
    .transaction(|tx| Box::pin(async move {
        let id: i64 = tx.query("INSERT INTO users (email) VALUES ($1) RETURNING id")
            .bind(email)
            .fetch_one()
            .await?;
        tx.sql("INSERT INTO audit (user_id) VALUES ($1)").bind(id).execute().await?;
        Ok::<_, DbError>(id)
    }))
    .await?;

Migrator::from_dir("migrations")?.run(&db).await?;
Seeder::from_dir("seeds")?.run(&db).await?;
```

Most applications should enable the `postgres`, `mysql`, `mssql` or `sqlite` feature of
the [`rustgeek`](../rustgeek) facade instead of depending on this crate directly.
