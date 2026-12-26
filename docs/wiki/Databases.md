# Databases

RustGeek is SQL-first: you write SQL, or build it with a query builder, and rows
decode into your own serde types. PostgreSQL, MySQL, SQL Server and SQLite use
native drivers with RustGeek's own pool and transactions; MongoDB has an adapter.

## Enabling a driver

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["postgres"] }
rustgeek-database = "=1.2.0"
rustgeek-postgres = "=1.2.0"
# mysql, mssql, sqlite, and mongodb pin their own driver crate the same way.
```

Start local servers with Docker, as in the
[README](../../README.md#development), or use the `docker-compose.yml` of the
[`tasks-api`](../../examples/tasks-api) example.

## Configuring the pool

```toml
# geek.toml
[database]
url = "${DATABASE_URL}"        # postgres://…, mysql://…, mssql://…, sqlite:… or mongodb://…
max_connections = 10
min_connections = 1
acquire_timeout = 30           # seconds
idle_timeout = 600             # seconds, 0 keeps idle connections
max_lifetime = 1800            # seconds, 0 never recycles connections
slow_query_threshold = 1000    # milliseconds; slower queries are logged as warnings
```

The URL is a secret and never appears in logs.

```rust
use rustgeek::database::{self, Database, DatabaseSettings};

let settings: DatabaseSettings = config.get_or_default("database")?;
let db = database::connect(&settings).await?; // the driver follows the URL scheme

app.services().instance(db.clone()); // services receive Inject<Database>
app.state(db);                       // or handlers receive State<Database>
```

`Database` is cheap to clone. Connections are checked before reuse. A request
that waits longer than `acquire_timeout` for a connection receives
`503 DATABASE_UNAVAILABLE`.

## TLS to the database

| Database | Require TLS | Private certificate authority |
|---|---|---|
| PostgreSQL | `?sslmode=require` | `?sslrootcert=/path/to/ca.pem` |
| MySQL | `?require_ssl=true` | `?ssl_ca=/path/to/ca.pem` |
| SQL Server | encrypted by default | `?trust_server_certificate=true` for a self-signed certificate |
| MongoDB | `?tls=true` | `?tlsCAFile=/path/to/ca.pem` |

PostgreSQL encrypts by default when the server offers it, without checking the
certificate; MySQL does not encrypt by default. Require TLS whenever the
database is reached over a network you do not fully trust.

## Queries

Placeholders are `$1`, `$2`, … for PostgreSQL, `?` for MySQL and SQLite, and `@P1`, `@P2`, … for SQL Server. Rows decode by
column name into any `Deserialize` type, by position into tuples, or into a
single value:

```rust
#[derive(Deserialize, Serialize)]
struct User {
    id: i64,
    email: String,
    created_at: String,
}

let user: User = db
    .query("SELECT id, email, created_at FROM users WHERE id = $1")
    .bind(id)
    .fetch_one()            // DbError::NotFound when there is no row
    .await?;

let users: Vec<User> = db.query("SELECT * FROM users").fetch_all().await?;
let maybe: Option<User> = db.query("SELECT * FROM users WHERE id = $1").bind(id).fetch_optional().await?;
let count: i64 = db.query("SELECT count(*) FROM users").fetch_one().await?;

let result = db
    .sql("UPDATE users SET active = false WHERE last_seen < $1")
    .bind("2026-01-01")
    .execute()
    .await?;
println!("{} rows deactivated", result.rows_affected());
```

- Use `query` when you read rows and `sql` when you only need the result of the
  statement.
- Values are always bound, never pasted into the SQL, so queries are safe from
  injection.
- With PostgreSQL, a string binds to `uuid`, `numeric`, `date`, `timestamptz`,
  `inet` and enum parameters, and these types decode to text
  (`2026-12-22T14:00:26.5Z`). `json` and `jsonb` columns decode into structs,
  and arrays into `Vec`s.

## Query builder

The builder writes parameterized SQL for the database in use and quotes
identifiers:

```rust
use rustgeek::database::{Delete, Insert, Order, Select, Update, col};

let page: Vec<User> = db
    .query(
        Select::from("users")
            .columns(["id", "email", "created_at"])
            .filter(col("active").eq(true).and(col("email").like("%@example.com")))
            .order_by("created_at", Order::Desc)
            .limit(20)
            .offset(40),
    )
    .fetch_all()
    .await?;

let user: User = db
    .query(Insert::into("users").value("email", email).returning(["id", "email", "created_at"]))
    .fetch_one()
    .await?;

db.sql(Update::table("users").set("email", new_email).set_raw("updated_at", "now()").filter(col("id").eq(id)))
    .execute()
    .await?;

db.sql(Delete::from("sessions").filter(col("expires_at").lt("2026-12-22")))
    .execute()
    .await?;
```

Conditions: `eq`, `ne`, `lt`, `lte`, `gt`, `gte`, `like`, `is_null`, `is_in`,
`between`, combined with `and`, `or`, `not`, `Expr::all` and `Expr::any`.
`Expr::raw("? = ANY(tags)", [tag.into()])` adds a fragment with bound values.
`UPDATE` and `DELETE` refuse to run without a filter; call `.all_rows()` when
that is intended.

`returning(..)` needs PostgreSQL. MySQL does not support `RETURNING`; read the
inserted id from the result of `execute`, or select the row afterwards. The
examples on this page use PostgreSQL placeholders (`$1`); with MySQL write `?`.

## Transactions

```rust
let order_id: i64 = db
    .transaction(|tx| {
        Box::pin(async move {
            let id: i64 = tx
                .query("INSERT INTO orders (user_id) VALUES ($1) RETURNING id")
                .bind(user_id)
                .fetch_one()
                .await?;
            tx.sql("DELETE FROM cart_items WHERE user_id = $1").bind(user_id).execute().await?;
            Ok::<_, DbError>(id)
        })
    })
    .await?;
```

The transaction commits when the closure returns `Ok` and rolls back on `Err`.
For manual control, `db.begin()` returns a `Transaction` with `commit()` and
`rollback()`; dropping it without committing rolls back.

## Errors

`DbError` converts into `GeekError`, so `?` works in handlers. The database
message stays in the logs.

| `DbError` | Response |
|---|---|
| `NotFound` (from `fetch_one`) | `404 NOT_FOUND` |
| Unique violation | `409 CONFLICT` |
| Foreign key violation | `409 CONFLICT` |
| Pool timed out or closed | `503 DATABASE_UNAVAILABLE` |
| Anything else | `500 DATABASE_ERROR` |

For a more precise answer, inspect the error:

```rust
let insert = Insert::into("users").value("email", &email).returning(["id", "email", "created_at"]);
let user: User = match db.query(insert).fetch_one().await {
    Ok(user) => user,
    Err(error) if error.is_unique_violation() => {
        return Err(GeekError::conflict("The email is already registered"));
    }
    Err(error) => return Err(error.into()),
};
```

## Migrations

Migrations are timestamped SQL files with an up and a down script:

```text
migrations/
├── 20261222090000_create_users.up.sql
├── 20261222090000_create_users.down.sql
├── 20261222093000_add_user_roles.up.sql
└── 20261222093000_add_user_roles.down.sql
```

```bash
geek make:migration create_users   # creates the pair
# edit the .up.sql and .down.sql files
geek migrate                       # applies pending migrations
geek migrate:status
geek migrate:rollback              # reverts the latest one
geek migrate:rollback --steps 2
```

The same operations are available in code, for example to migrate when the
application starts:

```rust
use rustgeek::database::Migrator;

let migrator = Migrator::from_dir("migrations")?;
migrator.run(&db).await?;
migrator.rollback(&db, 1).await?;
for status in migrator.status(&db).await? {
    println!("{} {} {}", status.version(), status.name(), status.state());
}
```

- Applied migrations are recorded with a checksum in the `geek_migrations`
  table. Editing or deleting a migration that already ran stops the next run.
- A database lock stops two instances from migrating at the same time.
- On PostgreSQL, each migration runs in a transaction. Put
  `-- geek:no-transaction` on a line of the file for statements that cannot,
  such as `CREATE INDEX CONCURRENTLY`. MySQL commits schema changes implicitly.
  SQL Server migrations use T-SQL, without `GO` batch separators. SQLite
  migrations use SQLite SQL. A `sqlite::memory:` URL needs `max_connections = 1`.
- Migrations can be compiled into the binary with
  `Migration::new(version, name, include_str!("..."))`.
- During a rolling deployment the previous version runs against the new schema,
  so keep each migration compatible with the release before it.

## Seeds

```bash
geek make:seed users          # creates seeds/users.sql
geek seed                     # runs every seed in file-name order
geek seed users               # runs one seed
```

```rust
use rustgeek::database::Seeder;

Seeder::from_dir("seeds")?.run(&db).await?;
```

Name files so the order is obvious, such as `01_users.sql` and `02_posts.sql`.
A seed can run again. Write inserts that are safe to repeat, or delete the rows
first. Each file runs in a transaction.

## Database-backed job queue

With the `jobs` feature, `DatabaseQueue` stores jobs in PostgreSQL or MySQL. See
[Background jobs](Jobs.md).

## MongoDB

```toml
rustgeek = { version = "=1.2.4", features = ["mongodb"] }
rustgeek-database = "=1.2.0"
rustgeek-mongodb = "=1.2.0"
```

```rust
use rustgeek::database::mongodb::{Mongo, bson::doc};

let mongo = Mongo::connect(settings.url.expose(), settings.pool_options()).await?;
let users = mongo.collection::<User>("users");

users.insert_one(&user).await?;                                   // duplicate key → 409
let ana = users.get(doc! { "email": "ana@example.com" }).await?;  // missing → 404
let page = users.find(doc! {}).sort(doc! { "name": 1 }).limit(20).fetch_all().await?;
```

`rustgeek::database::mongodb` re-exports the `mongodb` and `bson` crates for
everything else.

## Health and metrics

`db.ping().await` suits a readiness check, and
`rustgeek::database::observe(metrics, &db)` adds database metrics. See
[Observability](Observability.md).
