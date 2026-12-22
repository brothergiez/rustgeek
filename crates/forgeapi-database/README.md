# forgeapi-database

The driver-agnostic SQL database layer of the
[ForgeApi](https://github.com/brothergiez/forge-api) framework.

- `Value`: database values exchanged with drivers.
- `Row` and `FromRow`: result rows that decode into any `serde::Deserialize` type,
  by column name, by position or as a single scalar.
- `DbError`: database failures, mapped to HTTP errors without leaking values.

```rust,ignore
#[derive(Deserialize)]
struct User {
    id: i64,
    email: String,
}

let user = User::from_row(row)?;
let count: i64 = i64::from_row(count_row)?;
```

Most applications should depend on the [`forgeapi`](../forgeapi) facade instead.
