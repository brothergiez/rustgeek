//! Integration tests against a real SQL Server.
//!
//! They run when `RUSTGEEK_TEST_MSSQL_URL` is set, for example:
//!
//! ```text
//! docker run -d --name geek-mssql --platform linux/amd64 -e ACCEPT_EULA=Y -e MSSQL_SA_PASSWORD='Geek_test1' -p 51433:1433 mcr.microsoft.com/mssql/server:2022-latest
//! RUSTGEEK_TEST_MSSQL_URL='mssql://sa:Geek_test1@localhost:51433/master?trust_server_certificate=true' cargo test -p rustgeek-mssql
//! ```

use std::sync::atomic::{AtomicUsize, Ordering};

use rustgeek_database::{
    ConstraintKind, Database, DbError, Delete, Insert, Migration, Migrator, Order, PoolOptions,
    Select, Update, col, migrate::MigrationState,
};
use serde::Deserialize;

async fn database() -> Option<Database> {
    let Ok(url) = std::env::var("RUSTGEEK_TEST_MSSQL_URL") else {
        eprintln!("RUSTGEEK_TEST_MSSQL_URL is not set; skipping");
        return None;
    };
    let options = PoolOptions::new().max_connections(4);
    Some(rustgeek_mssql::connect(&url, options).await.unwrap())
}

fn unique(prefix: &str) -> String {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    format!(
        "{prefix}_{}_{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    )
}

#[derive(Debug, Deserialize, PartialEq)]
struct Record {
    id: i64,
    price: String,
    active: bool,
    ratio: f64,
    born: String,
    seen: String,
    avatar: Vec<u8>,
    note: Option<String>,
}

#[tokio::test]
async fn round_trips_column_types() {
    let Some(db) = database().await else { return };
    let table = unique("types");
    db.batch(&format!(
        "CREATE TABLE {table} (
             id BIGINT IDENTITY(1,1) PRIMARY KEY,
             price DECIMAL(10, 2) NOT NULL,
             active BIT NOT NULL,
             ratio FLOAT NOT NULL,
             born DATE NOT NULL,
             seen DATETIME2(1) NOT NULL,
             avatar VARBINARY(16) NOT NULL,
             note NVARCHAR(40) NULL
         )"
    ))
    .await
    .unwrap();

    let id: i64 = db
        .query(
            Insert::into(&table)
                .value("price", "19.99")
                .value("active", true)
                .value("ratio", 0.5)
                .value("born", "1990-05-17")
                .value("seen", "2026-12-22T14:00:26.5")
                .value("avatar", vec![0u8, 1, 255])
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
            price: "19.99".into(),
            active: true,
            ratio: 0.5,
            born: "1990-05-17".into(),
            seen: "2026-12-22T14:00:26.5".into(),
            avatar: vec![0, 1, 255],
            note: None,
        }
    );

    db.batch(&format!("DROP TABLE {table}")).await.unwrap();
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
             id BIGINT IDENTITY(1,1) PRIMARY KEY,
             email NVARCHAR(255) NOT NULL CONSTRAINT {table}_email UNIQUE,
             age INT NULL CONSTRAINT {table}_age CHECK (age >= 0)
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
        db.sql(Insert::into(&table).value("email", email).value("age", age))
            .execute()
            .await
            .unwrap();
    }

    let users: Vec<User> = db
        .query(
            Select::from(&table)
                .order_by("email", Order::Desc)
                .offset(0),
        )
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
                .filter(col("email").is_in(["ana@example.com", "nobody@example.com"])),
        )
        .execute()
        .await
        .unwrap();
    assert_eq!(updated.rows_affected(), 1);

    let missing = db
        .query::<User>(Select::from(&table).filter(col("id").eq(0)))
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
    let insert = |email: Option<&str>, age: i32| {
        db.sql(
            Insert::into(&table)
                .value("email", email.map(str::to_owned))
                .value("age", age),
        )
    };

    insert(Some("ana@example.com"), 1).execute().await.unwrap();
    let duplicate = insert(Some("ana@example.com"), 1)
        .execute()
        .await
        .unwrap_err();
    assert!(duplicate.is_unique_violation(), "{duplicate:?}");

    let negative = insert(Some("budi@example.com"), -1)
        .execute()
        .await
        .unwrap_err();
    assert_eq!(negative.constraint_kind(), Some(ConstraintKind::Check));

    let null = insert(None, 1).execute().await.unwrap_err();
    assert_eq!(null.constraint_kind(), Some(ConstraintKind::NotNull));

    let syntax = db.sql("SELEC 1").execute().await.unwrap_err();
    assert!(
        matches!(&syntax, DbError::Query { code: Some(_), .. }),
        "{syntax:?}"
    );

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
                format!("ALTER TABLE {items} ADD name NVARCHAR(40)"),
            )
            .down(format!("ALTER TABLE {items} DROP COLUMN name")),
        );

    assert_eq!(migrator.run(&db).await.unwrap().len(), 2);
    assert!(migrator.run(&db).await.unwrap().is_empty());

    let status = migrator.status(&db).await.unwrap();
    assert!(
        status
            .iter()
            .all(|status| status.state() == MigrationState::Applied)
    );
    assert!(status[0].applied_at().is_some());

    db.sql(format!("INSERT INTO {items} (id, name) VALUES (@P1, @P2)"))
        .bind(1)
        .bind("a")
        .execute()
        .await
        .unwrap();

    let reverted = migrator.rollback(&db, 1).await.unwrap();
    assert_eq!(reverted[0].name(), "add_name");
    let status = migrator.status(&db).await.unwrap();
    assert_eq!(status[1].state(), MigrationState::Pending);

    migrator.rollback(&db, 10).await.unwrap();
    db.batch(&format!("DROP TABLE {history}")).await.unwrap();
}
