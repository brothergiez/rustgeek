//! Integration tests against a real PostgreSQL server.
//!
//! They run when `RUSTGEEK_TEST_POSTGRES_URL` is set, for example:
//!
//! ```text
//! docker run -d --name rustgeek-pg -e POSTGRES_PASSWORD=forge -p 55432:5432 postgres:17-alpine
//! RUSTGEEK_TEST_POSTGRES_URL=postgres://postgres:forge@localhost:55432/postgres cargo test -p rustgeek-postgres
//! ```

use std::sync::atomic::{AtomicUsize, Ordering};

use rustgeek_database::{
    ConstraintKind, Database, DbError, Delete, Insert, Json, Migration, Migrator, Order,
    PoolOptions, Select, Update, Value, col, migrate::MigrationState,
};
use serde::{Deserialize, Serialize};

async fn database() -> Option<Database> {
    let Ok(url) = std::env::var("RUSTGEEK_TEST_POSTGRES_URL") else {
        eprintln!("RUSTGEEK_TEST_POSTGRES_URL is not set; skipping");
        return None;
    };
    let options = PoolOptions::new().max_connections(4);
    Some(rustgeek_postgres::connect(&url, options).await.unwrap())
}

fn unique(prefix: &str) -> String {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    format!(
        "{prefix}_{}_{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    )
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct Profile {
    theme: String,
    beta: bool,
}

#[derive(Debug, Deserialize, PartialEq)]
struct Record {
    id: i64,
    uid: String,
    price: String,
    active: bool,
    small: i16,
    ratio: f32,
    born: String,
    seen: String,
    local: String,
    profile: Profile,
    tags: Vec<String>,
    scores: Vec<Option<i32>>,
    avatar: Vec<u8>,
    mood: String,
    ip: String,
    note: Option<String>,
}

#[tokio::test]
async fn round_trips_column_types() {
    let Some(db) = database().await else { return };
    let table = unique("types");
    let mood = unique("mood");
    db.batch(&format!(
        "CREATE TYPE {mood} AS ENUM ('happy', 'sad');
         CREATE TABLE {table} (
             id BIGSERIAL PRIMARY KEY,
             uid UUID NOT NULL,
             price NUMERIC(10, 2) NOT NULL,
             active BOOLEAN NOT NULL,
             small SMALLINT NOT NULL,
             ratio REAL NOT NULL,
             born DATE NOT NULL,
             seen TIMESTAMPTZ NOT NULL,
             local TIMESTAMP NOT NULL,
             profile JSONB NOT NULL,
             tags TEXT[] NOT NULL,
             scores INT[] NOT NULL,
             avatar BYTEA NOT NULL,
             mood {mood} NOT NULL,
             ip INET NOT NULL,
             note TEXT
         )"
    ))
    .await
    .unwrap();

    let (id,): (i64,) = db
        .query(
            Insert::into(&table)
                .value("uid", "2b4ee0cf-1b7a-4c4b-9a39-2c8d0e7f0a11")
                .value("price", "19.99")
                .value("active", true)
                .value("small", 7)
                .value("ratio", 0.5)
                .value("born", "1990-05-17")
                .value("seen", "2026-12-22T14:00:26.5+07:00")
                .value("local", "2026-12-22 08:30:00")
                .value(
                    "profile",
                    Json(Profile {
                        theme: "dark".into(),
                        beta: true,
                    }),
                )
                .value("tags", vec!["rust", "web \"api\""])
                .value(
                    "scores",
                    Value::Array(vec![Value::Int(1), Value::Null, Value::Int(3)]),
                )
                .value("avatar", vec![0u8, 1, 255])
                .value("mood", "happy")
                .value("ip", "10.1.2.3")
                .value("note", None::<String>)
                .returning(["id"]),
        )
        .fetch_one()
        .await
        .unwrap();

    let record: Record = db
        .query(Select::from(&table).filter(col("id").eq(id)))
        .fetch_one()
        .await
        .unwrap();
    assert_eq!(
        record,
        Record {
            id,
            uid: "2b4ee0cf-1b7a-4c4b-9a39-2c8d0e7f0a11".into(),
            price: "19.99".into(),
            active: true,
            small: 7,
            ratio: 0.5,
            born: "1990-05-17".into(),
            seen: "2026-12-22T07:00:26.5Z".into(),
            local: "2026-12-22T08:30:00".into(),
            profile: Profile {
                theme: "dark".into(),
                beta: true,
            },
            tags: vec!["rust".into(), "web \"api\"".into()],
            scores: vec![Some(1), None, Some(3)],
            avatar: vec![0, 1, 255],
            mood: "happy".into(),
            ip: "10.1.2.3".into(),
            note: None,
        }
    );

    // Strings bind to typed parameters in filters too.
    let count: i64 = db
        .query(format!(
            "SELECT count(*) FROM {table} WHERE uid = $1 AND price > $2 AND id = ANY($3)"
        ))
        .bind("2b4ee0cf-1b7a-4c4b-9a39-2c8d0e7f0a11")
        .bind(10)
        .bind(vec![id])
        .fetch_one()
        .await
        .unwrap();
    assert_eq!(count, 1);

    db.batch(&format!("DROP TABLE {table}; DROP TYPE {mood}"))
        .await
        .unwrap();
}

#[derive(Debug, Deserialize, PartialEq)]
struct User {
    id: i64,
    email: String,
    age: Option<i32>,
}

async fn users_table(db: &Database) -> String {
    let table = unique("users");
    db.batch(&format!(
        "CREATE TABLE {table} (
             id BIGSERIAL PRIMARY KEY,
             email TEXT NOT NULL UNIQUE,
             age INT CHECK (age >= 0)
         )"
    ))
    .await
    .unwrap();
    table
}

#[tokio::test]
async fn builds_crud_queries() {
    let Some(db) = database().await else { return };
    let table = users_table(&db).await;

    for (email, age) in [("ana@example.com", Some(31)), ("budi@example.com", None)] {
        db.query::<User>(
            Insert::into(&table)
                .value("email", email)
                .value("age", age)
                .returning(["id", "email", "age"]),
        )
        .fetch_one()
        .await
        .unwrap();
    }

    let users: Vec<User> = db
        .query(Select::from(&table).order_by("email", Order::Desc))
        .fetch_all()
        .await
        .unwrap();
    assert_eq!(
        users.iter().map(|u| u.email.as_str()).collect::<Vec<_>>(),
        ["budi@example.com", "ana@example.com"]
    );

    let count: i64 = db
        .query(Select::from(&table).filter(col("age").is_null()).count())
        .fetch_one()
        .await
        .unwrap();
    assert_eq!(count, 1);

    let updated = db
        .sql(
            Update::table(&table)
                .set("age", 32)
                .filter(col("email").eq("ana@example.com")),
        )
        .execute()
        .await
        .unwrap();
    assert_eq!(updated.rows_affected(), 1);

    let missing = db
        .query::<User>(Select::from(&table).filter(col("id").eq(-1)))
        .fetch_one()
        .await
        .unwrap_err();
    assert!(missing.is_not_found());

    let deleted = db
        .sql(Delete::from(&table).filter(col("age").gt(30)))
        .execute()
        .await
        .unwrap();
    assert_eq!(deleted.rows_affected(), 1);

    db.batch(&format!("DROP TABLE {table}")).await.unwrap();
}

#[tokio::test]
async fn maps_constraint_violations() {
    let Some(db) = database().await else { return };
    let table = users_table(&db).await;
    let insert = |email: &str, age: i32| {
        db.sql(
            Insert::into(&table)
                .value("email", email.to_owned())
                .value("age", age),
        )
    };

    insert("ana@example.com", 1).execute().await.unwrap();
    let duplicate = insert("ana@example.com", 1).execute().await.unwrap_err();
    assert!(duplicate.is_unique_violation(), "{duplicate:?}");
    let DbError::Constraint { constraint, .. } = &duplicate else {
        unreachable!()
    };
    assert_eq!(constraint.as_deref(), Some(&*format!("{table}_email_key")));

    let negative = insert("budi@example.com", -1).execute().await.unwrap_err();
    assert_eq!(negative.constraint_kind(), Some(ConstraintKind::Check));

    let syntax = db.sql("SELEC 1").execute().await.unwrap_err();
    assert!(
        matches!(&syntax, DbError::Query { code: Some(code), .. } if code == "42601"),
        "{syntax:?}"
    );

    let overflow = db
        .sql("SELECT $1::smallint")
        .bind(70_000)
        .execute()
        .await
        .unwrap_err();
    assert!(matches!(overflow, DbError::Encode { .. }), "{overflow:?}");

    db.batch(&format!("DROP TABLE {table}")).await.unwrap();
}

#[tokio::test]
async fn commits_and_rolls_back_transactions() {
    let Some(db) = database().await else { return };
    let table = users_table(&db).await;

    let mut tx = db.begin().await.unwrap();
    tx.sql(Insert::into(&table).value("email", "kept@example.com"))
        .execute()
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let mut tx = db.begin().await.unwrap();
    tx.sql(Insert::into(&table).value("email", "dropped@example.com"))
        .execute()
        .await
        .unwrap();
    tx.rollback().await.unwrap();

    let result: Result<(), DbError> = db
        .transaction(|tx| {
            let table = table.clone();
            Box::pin(async move {
                tx.sql(Insert::into(&table).value("email", "closure@example.com"))
                    .execute()
                    .await?;
                tx.sql(Insert::into(&table).value("email", "kept@example.com"))
                    .execute()
                    .await?;
                Ok(())
            })
        })
        .await;
    assert!(result.unwrap_err().is_unique_violation());

    let emails: Vec<String> = db
        .query(Select::from(&table).column("email"))
        .fetch_all()
        .await
        .unwrap();
    assert_eq!(emails, ["kept@example.com"]);

    db.batch(&format!("DROP TABLE {table}")).await.unwrap();
}

#[tokio::test]
async fn reprepares_statements_after_schema_changes() {
    let Some(db) = database().await else { return };
    let table = unique("schema");
    db.batch(&format!(
        "CREATE TABLE {table} (id INT); INSERT INTO {table} VALUES (1)"
    ))
    .await
    .unwrap();

    let sql = format!("SELECT * FROM {table}");
    let before = db.sql(sql.as_str()).fetch_one().await.unwrap();
    assert_eq!(before.len(), 1);

    db.batch(&format!(
        "ALTER TABLE {table} ADD COLUMN name TEXT DEFAULT 'x'"
    ))
    .await
    .unwrap();
    // Every pooled connection may hold the stale statement.
    for _ in 0..8 {
        let after = db.sql(sql.as_str()).fetch_one().await.unwrap();
        assert_eq!(after.get::<String>("name").unwrap(), "x");
    }

    db.batch(&format!("DROP TABLE {table}")).await.unwrap();
}

#[tokio::test]
async fn runs_migrations() {
    let Some(db) = database().await else { return };
    let history = unique("history");
    let items = unique("items");
    let migrator = Migrator::new()
        .table(&history)
        .migration(
            Migration::new(1, "create_items", format!("CREATE TABLE {items} (id INT)"))
                .down(format!("DROP TABLE {items}")),
        )
        .migration(
            Migration::new(
                2,
                "add_name",
                format!("ALTER TABLE {items} ADD COLUMN name TEXT"),
            )
            .down(format!("ALTER TABLE {items} DROP COLUMN name")),
        );

    let applied = migrator.run(&db).await.unwrap();
    assert_eq!(applied.len(), 2);
    assert!(migrator.run(&db).await.unwrap().is_empty());

    let status = migrator.status(&db).await.unwrap();
    assert!(
        status
            .iter()
            .all(|status| status.state() == MigrationState::Applied)
    );
    assert!(status[0].applied_at().unwrap().ends_with('Z'));

    db.sql(format!("INSERT INTO {items} (id, name) VALUES (1, 'a')"))
        .execute()
        .await
        .unwrap();

    let reverted = migrator.rollback(&db, 1).await.unwrap();
    assert_eq!(reverted[0].name(), "add_name");
    let status = migrator.status(&db).await.unwrap();
    assert_eq!(status[1].state(), MigrationState::Pending);

    // A failing migration leaves neither its changes nor a history record.
    let broken = migrator.clone().migration(Migration::new(
        3,
        "broken",
        format!("ALTER TABLE {items} ADD COLUMN extra INT; SELECT nope"),
    ));
    assert!(broken.run(&db).await.is_err());
    let columns: i64 = db
        .query(
            "SELECT count(*) FROM information_schema.columns \
             WHERE table_name = $1 AND column_name = 'extra'",
        )
        .bind(items.as_str())
        .fetch_one()
        .await
        .unwrap();
    assert_eq!(columns, 0);
    let status = broken.status(&db).await.unwrap();
    assert_eq!(status[2].state(), MigrationState::Pending);

    migrator.rollback(&db, 10).await.unwrap();
    db.batch(&format!("DROP TABLE {history}")).await.unwrap();
}

#[tokio::test]
async fn reports_commits_of_aborted_transactions() {
    let Some(db) = database().await else { return };
    let table = unique("aborted");
    db.batch(&format!("CREATE TABLE {table} (id INT PRIMARY KEY)"))
        .await
        .unwrap();
    let insert = format!("INSERT INTO {table} VALUES (1)");

    // The duplicate is ignored by the caller, but it aborts the transaction.
    let mut tx = db.begin().await.unwrap();
    tx.sql(&insert).execute().await.unwrap();
    assert!(tx.sql(&insert).execute().await.is_err());
    assert!(tx.commit().await.is_err());

    // Behind a savepoint it does not.
    let mut tx = db.begin().await.unwrap();
    tx.sql(&insert).execute().await.unwrap();
    tx.batch("SAVEPOINT retry").await.unwrap();
    assert!(tx.sql(&insert).execute().await.is_err());
    tx.batch("ROLLBACK TO SAVEPOINT retry").await.unwrap();
    tx.commit().await.unwrap();

    let count: i64 = db
        .query(Select::from(&table).count())
        .fetch_one()
        .await
        .unwrap();
    assert_eq!(count, 1);
    db.batch(&format!("DROP TABLE {table}")).await.unwrap();
}
