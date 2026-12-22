//! Integration tests against a real MongoDB server.
//!
//! They run when `FORGEAPI_TEST_MONGODB_URL` is set. Transactions need a replica
//! set, for example:
//!
//! ```text
//! docker run -d --name forgeapi-mongo -p 57017:27017 mongo:8 --replSet rs0 --bind_ip_all
//! docker exec forgeapi-mongo mongosh --eval 'rs.initiate()'
//! FORGEAPI_TEST_MONGODB_URL='mongodb://localhost:57017/forge_test?directConnection=true' cargo test -p forgeapi-mongodb
//! ```

use std::sync::atomic::{AtomicUsize, Ordering};

use forgeapi_database::{DbError, PoolOptions};
use forgeapi_mongodb::bson::{Bson, doc, oid::ObjectId};
use forgeapi_mongodb::mongodb::IndexModel;
use forgeapi_mongodb::mongodb::options::IndexOptions;
use forgeapi_mongodb::{Collection, Mongo, MongoResultExt};
use serde::{Deserialize, Serialize};

async fn mongo() -> Option<Mongo> {
    let Ok(url) = std::env::var("FORGEAPI_TEST_MONGODB_URL") else {
        eprintln!("FORGEAPI_TEST_MONGODB_URL is not set; skipping");
        return None;
    };
    Some(Mongo::connect(&url, PoolOptions::new()).await.unwrap())
}

fn unique(prefix: &str) -> String {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    format!(
        "{prefix}_{}_{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    )
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct User {
    #[serde(rename = "_id", skip_serializing_if = "Option::is_none")]
    id: Option<ObjectId>,
    email: String,
    name: String,
    age: u32,
}

fn user(email: &str, name: &str, age: u32) -> User {
    User {
        id: None,
        email: email.into(),
        name: name.into(),
        age,
    }
}

async fn users(mongo: &Mongo) -> Collection<User> {
    let users = mongo.collection::<User>(&unique("users"));
    users
        .inner()
        .create_index(
            IndexModel::builder()
                .keys(doc! { "email": 1 })
                .options(IndexOptions::builder().unique(true).build())
                .build(),
        )
        .await
        .into_db()
        .unwrap();
    users
}

#[tokio::test]
async fn performs_crud_operations() {
    let Some(mongo) = mongo().await else { return };
    let users = users(&mongo).await;

    let id = users
        .insert_one(&user("ana@example.com", "Ana", 31))
        .await
        .unwrap();
    assert!(matches!(id, Bson::ObjectId(_)));
    let ids = users
        .insert_many(&[
            user("budi@example.com", "Budi", 25),
            user("citra@example.com", "Citra", 40),
        ])
        .await
        .unwrap();
    assert_eq!(ids.len(), 2);

    let ana = users
        .get(doc! { "email": "ana@example.com" })
        .await
        .unwrap();
    assert_eq!(ana.id.map(Bson::ObjectId), Some(id));

    let page = users
        .find(doc! { "age": { "$gte": 30 } })
        .sort(doc! { "age": -1 })
        .limit(1)
        .fetch_all()
        .await
        .unwrap();
    assert_eq!(page[0].name, "Citra");
    let rest = users
        .find(doc! {})
        .sort(doc! { "age": 1 })
        .skip(1)
        .fetch_all()
        .await
        .unwrap();
    assert_eq!(
        rest.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(),
        ["Ana", "Citra"]
    );
    assert_eq!(users.count(doc! {}).await.unwrap(), 3);

    assert!(
        users
            .update_one(doc! { "name": "Ana" }, doc! { "$set": { "age": 32 } })
            .await
            .unwrap()
    );
    assert_eq!(
        users
            .update_many(doc! {}, doc! { "$inc": { "age": 1 } })
            .await
            .unwrap(),
        3
    );
    let mut budi = users.get(doc! { "name": "Budi" }).await.unwrap();
    budi.name = "Budi S.".into();
    assert!(
        users
            .replace_one(doc! { "_id": budi.id }, &budi)
            .await
            .unwrap()
    );

    #[derive(Debug, Deserialize, PartialEq)]
    struct Total {
        total: i64,
    }
    let totals: Vec<Total> = users
        .aggregate([doc! { "$group": { "_id": null, "total": { "$sum": "$age" } } }])
        .await
        .unwrap();
    assert_eq!(
        totals,
        [Total {
            total: 33 + 26 + 41
        }]
    );

    assert!(users.delete_one(doc! { "name": "Budi S." }).await.unwrap());
    assert!(!users.delete_one(doc! { "name": "Budi S." }).await.unwrap());
    assert_eq!(users.delete_many(doc! {}).await.unwrap(), 2);

    let missing = users.get(doc! { "name": "Ana" }).await.unwrap_err();
    assert!(missing.is_not_found());
    assert_eq!(users.find_one(doc! {}).await.unwrap(), None);

    users.inner().drop().await.unwrap();
}

#[tokio::test]
async fn maps_duplicate_keys_and_decode_errors() {
    let Some(mongo) = mongo().await else { return };
    let users = users(&mongo).await;

    users
        .insert_one(&user("ana@example.com", "Ana", 31))
        .await
        .unwrap();
    let duplicate = users
        .insert_one(&user("ana@example.com", "Ana", 31))
        .await
        .unwrap_err();
    assert!(duplicate.is_unique_violation(), "{duplicate:?}");
    let DbError::Constraint { constraint, .. } = &duplicate else {
        unreachable!()
    };
    assert_eq!(constraint.as_deref(), Some("email_1"));

    let many = users
        .insert_many(&[
            user("budi@example.com", "Budi", 1),
            user("ana@example.com", "Ana", 1),
        ])
        .await
        .unwrap_err();
    assert!(many.is_unique_violation(), "{many:?}");

    mongo
        .collection::<forgeapi_mongodb::bson::Document>(users.name())
        .inner()
        .insert_one(doc! { "email": "odd@example.com", "name": 7 })
        .await
        .unwrap();
    let decode = users
        .get(doc! { "email": "odd@example.com" })
        .await
        .unwrap_err();
    assert!(matches!(decode, DbError::Decode { .. }), "{decode:?}");

    users.inner().drop().await.unwrap();
}

#[tokio::test]
async fn commits_and_aborts_transactions() {
    let Some(mongo) = mongo().await else { return };
    let users = users(&mongo).await;

    let inner = users.inner().clone();
    mongo
        .transaction(|session| {
            Box::pin(async move {
                inner
                    .insert_one(user("kept@example.com", "Kept", 1))
                    .session(&mut *session)
                    .await
                    .into_db()?;
                Ok::<_, DbError>(())
            })
        })
        .await
        .unwrap();

    let inner = users.inner().clone();
    let result = mongo
        .transaction(|session| {
            Box::pin(async move {
                inner
                    .insert_one(user("dropped@example.com", "Dropped", 1))
                    .session(&mut *session)
                    .await
                    .into_db()?;
                inner
                    .insert_one(user("kept@example.com", "Again", 1))
                    .session(&mut *session)
                    .await
                    .into_db()?;
                Ok::<_, DbError>(())
            })
        })
        .await;
    assert!(result.unwrap_err().is_unique_violation());

    let emails: Vec<String> = users
        .find(doc! {})
        .fetch_all()
        .await
        .unwrap()
        .into_iter()
        .map(|user| user.email)
        .collect();
    assert_eq!(emails, ["kept@example.com"]);

    users.inner().drop().await.unwrap();
}

#[tokio::test]
async fn fails_to_connect_to_unreachable_servers() {
    if std::env::var("FORGEAPI_TEST_MONGODB_URL").is_err() {
        return;
    }
    let options = PoolOptions::new().acquire_timeout(std::time::Duration::from_millis(200));
    let error = Mongo::connect("mongodb://localhost:1/app?connectTimeoutMS=100", options)
        .await
        .unwrap_err();
    assert!(matches!(error, DbError::Connect { .. }), "{error:?}");
    let source = std::error::Error::source(&error).unwrap().to_string();
    assert!(source.contains("timed out"), "{source}");
}
