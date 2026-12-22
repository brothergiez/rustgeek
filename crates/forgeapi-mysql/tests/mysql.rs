//! Integration tests against a real MySQL server.
//!
//! They run when `FORGEAPI_TEST_MYSQL_URL` is set, for example:
//!
//! ```text
//! docker run -d --name forgeapi-mysql -e MYSQL_ROOT_PASSWORD=forge -e MYSQL_DATABASE=forge_test -p 53306:3306 mysql:8.4
//! FORGEAPI_TEST_MYSQL_URL=mysql://root:forge@localhost:53306/forge_test cargo test -p forgeapi-mysql
//! ```

use std::sync::atomic::{AtomicUsize, Ordering};

use forgeapi_database::{
    ConstraintKind, Database, DbError, Delete, Insert, Json, Migration, Migrator, Order,
    PoolOptions, Select, Update, col, migrate::MigrationState,
};
use serde::{Deserialize, Serialize};

async fn database() -> Option<Database> {
    let Ok(url) = std::env::var("FORGEAPI_TEST_MYSQL_URL") else {
        eprintln!("FORGEAPI_TEST_MYSQL_URL is not set; skipping");
        return None;
    };
    let options = PoolOptions::new().max_connections(4);
    Some(forgeapi_mysql::connect(&url, options).await.unwrap())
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
    id: u64,
    price: String,
    active: bool,
    ratio: f32,
    born: String,
    seen: String,
    duration: String,
    profile: Profile,
    tags: Vec<String>,
    avatar: Vec<u8>,
    mood: String,
    flags: u8,
    note: Option<String>,
}

#[tokio::test]
async fn round_trips_column_types() {
    let Some(db) = database().await else { return };
    let table = unique("types");
    db.batch(&format!(
        "CREATE TABLE {table} (
             id BIGINT UNSIGNED AUTO_INCREMENT PRIMARY KEY,
             price DECIMAL(10, 2) NOT NULL,
             active TINYINT(1) NOT NULL,
             ratio FLOAT NOT NULL,
             born DATE NOT NULL,
             seen DATETIME(6) NOT NULL,
             duration TIME NOT NULL,
             profile JSON NOT NULL,
             tags JSON NOT NULL,
             avatar VARBINARY(16) NOT NULL,
             mood ENUM('happy', 'sad') NOT NULL,
             flags BIT(8) NOT NULL,
             note TEXT NULL
         )"
    ))
    .await
    .unwrap();

    let inserted = db
        .sql(
            Insert::into(&table)
                .value("price", "19.99")
                .value("active", true)
                .value("ratio", 0.5)
                .value("born", "1990-05-17")
                .value("seen", "2026-12-22T14:00:26.5")
                .value("duration", "26:03:04")
                .value(
                    "profile",
                    Json(Profile {
                        theme: "dark".into(),
                        beta: true,
                    }),
                )
                .value("tags", vec!["rust", "web \"api\""])
                .value("avatar", vec![0u8, 1, 255])
                .value("mood", "happy")
                .value("flags", 5)
                .value("note", None::<String>),
        )
        .execute()
        .await
        .unwrap();
    assert_eq!(inserted.rows_affected(), 1);
    let id = inserted.last_insert_id().unwrap();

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
            duration: "26:03:04".into(),
            profile: Profile {
                theme: "dark".into(),
                beta: true,
            },
            tags: vec!["rust".into(), "web \"api\"".into()],
            avatar: vec![0, 1, 255],
            mood: "happy".into(),
            flags: 5,
            note: None,
        }
    );

    db.batch(&format!("DROP TABLE {table}")).await.unwrap();
}

#[derive(Debug, Deserialize, PartialEq)]
struct User {
    id: u64,
    email: String,
    age: Option<i32>,
}

async fn users_table(db: &Database) -> String {
    let table = unique("users");
    db.batch(&format!(
        "CREATE TABLE {table} (
             id BIGINT UNSIGNED AUTO_INCREMENT PRIMARY KEY,
             email VARCHAR(255) NOT NULL UNIQUE,
             age INT NULL CHECK (age >= 0)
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
    let DbError::Constraint { constraint, .. } = &duplicate else {
        unreachable!()
    };
    assert_eq!(constraint.as_deref(), Some(&*format!("{table}.email")));

    let negative = insert(Some("budi@example.com"), -1)
        .execute()
        .await
        .unwrap_err();
    assert_eq!(negative.constraint_kind(), Some(ConstraintKind::Check));

    let null = insert(None, 1).execute().await.unwrap_err();
    assert_eq!(null.constraint_kind(), Some(ConstraintKind::NotNull));

    let syntax = db.sql("SELEC 1").execute().await.unwrap_err();
    assert!(
        matches!(&syntax, DbError::Query { code: Some(code), .. } if code == "1064"),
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
                format!("ALTER TABLE {items} ADD COLUMN name TEXT"),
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

    db.sql(format!("INSERT INTO {items} (id, name) VALUES (?, ?)"))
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
