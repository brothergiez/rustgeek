//! MongoDB adapter for the ForgeApi framework.
//!
//! `forgeapi-mongodb` wraps the official [`mongodb`] driver, which pools
//! connections itself, with the conventions of ForgeApi's SQL layer: the same
//! [`PoolOptions`], typed collections that report failures as [`DbError`] (so
//! duplicate keys become `409 Conflict` and missing documents `404 Not Found`)
//! and a transaction helper.
//!
//! ```no_run
//! use forgeapi_database::PoolOptions;
//! use forgeapi_mongodb::{Mongo, bson::doc};
//! use serde::{Deserialize, Serialize};
//!
//! #[derive(Serialize, Deserialize)]
//! struct User {
//!     email: String,
//!     name: String,
//! }
//!
//! # async fn run() -> Result<(), forgeapi_database::DbError> {
//! let mongo = Mongo::connect("mongodb://localhost:27017/app", PoolOptions::new()).await?;
//! let users = mongo.collection::<User>("users");
//!
//! users
//!     .insert_one(&User { email: "ana@example.com".into(), name: "Ana".into() })
//!     .await?;
//! let ana = users.get(doc! { "email": "ana@example.com" }).await?;
//! let page = users
//!     .find(doc! {})
//!     .sort(doc! { "name": 1 })
//!     .limit(20)
//!     .fetch_all()
//!     .await?;
//! # Ok(())
//! # }
//! ```
//!
//! For anything the wrapper does not cover, use [`Collection::inner`] and
//! convert errors with [`MongoResultExt::into_db`].

use std::time::Duration;

use forgeapi_database::driver::BoxFuture;
use forgeapi_database::{ConstraintKind, DbError, PoolOptions};
use mongodb::bson::{Bson, Document, doc};
use mongodb::error::{ErrorKind, WriteFailure};
use mongodb::options::ClientOptions;
use mongodb::{Client, ClientSession};
use serde::Serialize;
use serde::de::DeserializeOwned;

pub use mongodb;
pub use mongodb::bson;

/// The error code of a duplicate key.
const DUPLICATE_KEY: i32 = 11000;

/// A connection to one MongoDB database.
#[derive(Debug, Clone)]
pub struct Mongo {
    client: Client,
    database: mongodb::Database,
}

impl Mongo {
    /// Connects to the database named in the URL path, such as
    /// `mongodb://user:secret@localhost:27017/app`, and checks that the server
    /// is reachable.
    ///
    /// The pool options map to the driver: `max_connections` and
    /// `min_connections` bound the pool per server, and `acquire_timeout`
    /// bounds server selection.
    pub async fn connect(url: &str, options: PoolOptions) -> Result<Self, DbError> {
        let mut client_options = ClientOptions::parse(url)
            .await
            .map_err(|error| DbError::config(format!("invalid MongoDB URL: {error}")))?;
        let name = client_options.default_database.clone().ok_or_else(|| {
            DbError::config("the MongoDB URL must name a database, as in mongodb://host/app")
        })?;
        client_options.max_pool_size = Some(options.get_max_connections());
        client_options.min_pool_size = Some(options.get_min_connections());
        client_options.server_selection_timeout = Some(options.get_acquire_timeout());
        client_options
            .connect_timeout
            .get_or_insert(Duration::from_secs(10));
        client_options
            .app_name
            .get_or_insert_with(|| "forgeapi".to_owned());

        let client = Client::with_options(client_options)
            .map_err(|error| DbError::connect("cannot connect to MongoDB", error))?;
        let mongo = Self::new(client.clone(), client.database(&name));
        mongo
            .ping()
            .await
            .map_err(|error| DbError::connect("cannot connect to MongoDB", error))?;
        Ok(mongo)
    }

    /// Wraps an existing client and database.
    pub fn new(client: Client, database: mongodb::Database) -> Self {
        Self { client, database }
    }

    /// The driver client.
    pub fn client(&self) -> &Client {
        &self.client
    }

    /// The driver database.
    pub fn database(&self) -> &mongodb::Database {
        &self.database
    }

    /// A typed collection.
    pub fn collection<T: Send + Sync>(&self, name: &str) -> Collection<T> {
        Collection {
            inner: self.database.collection(name),
        }
    }

    /// Checks that the server is reachable.
    pub async fn ping(&self) -> Result<(), DbError> {
        self.database
            .run_command(doc! { "ping": 1 })
            .await
            .map(drop)
            .into_db()
    }

    /// Runs `work` in a multi-document transaction, committing when it returns
    /// `Ok` and aborting when it returns `Err`. Transactions require a replica
    /// set or a sharded cluster.
    ///
    /// ```ignore
    /// mongo.transaction(|session| Box::pin(async move {
    ///     orders.inner().insert_one(&order).session(&mut *session).await.into_db()?;
    ///     carts.inner().delete_one(doc! { "user": user }).session(&mut *session).await.into_db()?;
    ///     Ok::<_, DbError>(())
    /// })).await?;
    /// ```
    pub async fn transaction<R, E, F>(&self, work: F) -> Result<R, E>
    where
        F: for<'s> FnOnce(&'s mut ClientSession) -> BoxFuture<'s, Result<R, E>>,
        E: From<DbError>,
    {
        let mut session = self.client.start_session().await.into_db()?;
        session.start_transaction().await.into_db()?;
        match work(&mut session).await {
            Ok(value) => {
                session.commit_transaction().await.into_db()?;
                Ok(value)
            }
            Err(error) => {
                if let Err(abort) = session.abort_transaction().await {
                    tracing::warn!(error = %abort, "failed to abort a MongoDB transaction");
                }
                Err(error)
            }
        }
    }

    /// Closes the client, waiting for in-flight operations.
    pub async fn shutdown(self) {
        self.client.shutdown().await;
    }
}

/// A typed collection whose operations report [`DbError`]s.
#[derive(Debug, Clone)]
pub struct Collection<T: Send + Sync> {
    inner: mongodb::Collection<T>,
}

impl<T> Collection<T>
where
    T: Serialize + DeserializeOwned + Send + Sync,
{
    /// The driver collection, for operations without a wrapper.
    pub fn inner(&self) -> &mongodb::Collection<T> {
        &self.inner
    }

    /// The collection name.
    pub fn name(&self) -> &str {
        self.inner.name()
    }

    /// The first document matching `filter`, if any.
    pub async fn find_one(&self, filter: Document) -> Result<Option<T>, DbError> {
        self.inner.find_one(filter).await.into_db()
    }

    /// The first document matching `filter`, or [`DbError::NotFound`].
    pub async fn get(&self, filter: Document) -> Result<T, DbError> {
        self.find_one(filter).await?.ok_or(DbError::NotFound)
    }

    /// Starts a query for the documents matching `filter`.
    pub fn find(&self, filter: Document) -> Find<'_, T> {
        Find {
            collection: self,
            filter,
            sort: None,
            skip: None,
            limit: None,
        }
    }

    /// Counts the documents matching `filter`.
    pub async fn count(&self, filter: Document) -> Result<u64, DbError> {
        self.inner.count_documents(filter).await.into_db()
    }

    /// Inserts a document and returns its `_id`.
    pub async fn insert_one(&self, document: &T) -> Result<Bson, DbError> {
        self.inner
            .insert_one(document)
            .await
            .map(|result| result.inserted_id)
            .into_db()
    }

    /// Inserts documents and returns their `_id`s in order.
    pub async fn insert_many(&self, documents: &[T]) -> Result<Vec<Bson>, DbError> {
        let result = self.inner.insert_many(documents).await.into_db()?;
        let mut ids: Vec<(usize, Bson)> = result.inserted_ids.into_iter().collect();
        ids.sort_by_key(|(index, _)| *index);
        Ok(ids.into_iter().map(|(_, id)| id).collect())
    }

    /// Applies `update`, such as `doc! { "$set": { "name": "Ana" } }`, to the
    /// first matching document and returns whether one matched.
    pub async fn update_one(&self, filter: Document, update: Document) -> Result<bool, DbError> {
        self.inner
            .update_one(filter, update)
            .await
            .map(|result| result.matched_count > 0)
            .into_db()
    }

    /// Applies `update` to every matching document and returns how many
    /// matched.
    pub async fn update_many(&self, filter: Document, update: Document) -> Result<u64, DbError> {
        self.inner
            .update_many(filter, update)
            .await
            .map(|result| result.matched_count)
            .into_db()
    }

    /// Replaces the first matching document and returns whether one matched.
    pub async fn replace_one(&self, filter: Document, document: &T) -> Result<bool, DbError> {
        self.inner
            .replace_one(filter, document)
            .await
            .map(|result| result.matched_count > 0)
            .into_db()
    }

    /// Deletes the first matching document and returns whether one existed.
    pub async fn delete_one(&self, filter: Document) -> Result<bool, DbError> {
        self.inner
            .delete_one(filter)
            .await
            .map(|result| result.deleted_count > 0)
            .into_db()
    }

    /// Deletes every matching document and returns how many existed.
    pub async fn delete_many(&self, filter: Document) -> Result<u64, DbError> {
        self.inner
            .delete_many(filter)
            .await
            .map(|result| result.deleted_count)
            .into_db()
    }

    /// Runs an aggregation pipeline and decodes the resulting documents.
    pub async fn aggregate<R: DeserializeOwned + Send + Sync>(
        &self,
        pipeline: impl IntoIterator<Item = Document>,
    ) -> Result<Vec<R>, DbError> {
        let cursor = self
            .inner
            .aggregate(pipeline)
            .with_type::<R>()
            .await
            .into_db()?;
        collect(cursor).await
    }
}

/// A query built by [`Collection::find`].
#[must_use = "a query does nothing until it is fetched"]
#[derive(Debug)]
pub struct Find<'c, T: Send + Sync> {
    collection: &'c Collection<T>,
    filter: Document,
    sort: Option<Document>,
    skip: Option<u64>,
    limit: Option<i64>,
}

impl<T> Find<'_, T>
where
    T: Serialize + DeserializeOwned + Send + Sync,
{
    /// Orders the results, as in `doc! { "created_at": -1 }`.
    pub fn sort(mut self, sort: Document) -> Self {
        self.sort = Some(sort);
        self
    }

    /// Skips the first `skip` results.
    pub fn skip(mut self, skip: u64) -> Self {
        self.skip = Some(skip);
        self
    }

    /// Returns at most `limit` results.
    pub fn limit(mut self, limit: u64) -> Self {
        self.limit = Some(i64::try_from(limit).unwrap_or(i64::MAX));
        self
    }

    /// Fetches the matching documents.
    pub async fn fetch_all(self) -> Result<Vec<T>, DbError> {
        // To MongoDB a limit of zero means no limit.
        if self.limit == Some(0) {
            return Ok(Vec::new());
        }
        let mut find = self.collection.inner.find(self.filter);
        if let Some(sort) = self.sort {
            find = find.sort(sort);
        }
        if let Some(skip) = self.skip {
            find = find.skip(skip);
        }
        if let Some(limit) = self.limit {
            find = find.limit(limit);
        }
        collect(find.await.into_db()?).await
    }
}

async fn collect<T: DeserializeOwned + Send + Sync>(
    mut cursor: mongodb::Cursor<T>,
) -> Result<Vec<T>, DbError> {
    let mut documents = Vec::new();
    while cursor.advance().await.into_db()? {
        documents.push(cursor.deserialize_current().into_db()?);
    }
    Ok(documents)
}

/// Converts driver results into [`DbError`] results.
///
/// The trait is sealed.
pub trait MongoResultExt<T>: private::Sealed {
    /// Maps the error with [`map_error`].
    fn into_db(self) -> Result<T, DbError>;
}

mod private {
    pub trait Sealed {}
}

impl<T> private::Sealed for Result<T, mongodb::error::Error> {}

impl<T> MongoResultExt<T> for Result<T, mongodb::error::Error> {
    fn into_db(self) -> Result<T, DbError> {
        self.map_err(map_error)
    }
}

/// Converts a driver error. Duplicate keys become unique constraint
/// violations and unreachable servers [`DbError::PoolTimedOut`].
pub fn map_error(error: mongodb::error::Error) -> DbError {
    let write_error = match error.kind.as_ref() {
        ErrorKind::Write(WriteFailure::WriteError(write)) => Some((write.code, &write.message)),
        ErrorKind::InsertMany(insert) => insert
            .write_errors
            .as_ref()
            .and_then(|errors| errors.first())
            .map(|write| (write.code, &write.message)),
        ErrorKind::Command(command) => Some((command.code, &command.message)),
        _ => None,
    };
    if let Some((code, message)) = write_error {
        if code == DUPLICATE_KEY {
            return DbError::constraint(
                ConstraintKind::Unique,
                index_name(message),
                message.clone(),
            );
        }
        return DbError::query(Some(code.to_string()), message.clone());
    }
    match error.kind.as_ref() {
        ErrorKind::ServerSelection { .. } => {
            tracing::warn!(%error, "no MongoDB server available");
            DbError::PoolTimedOut
        }
        ErrorKind::BsonDeserialization(source) => DbError::decode(None, source.to_string()),
        ErrorKind::BsonSerialization(source) => DbError::encode(source.to_string()),
        ErrorKind::InvalidArgument { message, .. } => DbError::build(message.clone()),
        _ => DbError::Driver(Box::new(error)),
    }
}

/// Extracts the index from `E11000 duplicate key error collection: app.users
/// index: email_1 dup key: { ... }`.
fn index_name(message: &str) -> Option<String> {
    let rest = &message[message.find("index: ")? + "index: ".len()..];
    Some(rest.split_whitespace().next()?.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_index_names() {
        assert_eq!(
            index_name(
                "E11000 duplicate key error collection: app.users index: email_1 dup key: { email: \"a\" }"
            )
            .as_deref(),
            Some("email_1")
        );
        assert_eq!(index_name("E11000 duplicate key error"), None);
    }

    #[tokio::test]
    async fn requires_a_database_name() {
        let error = Mongo::connect("mongodb://localhost:1", PoolOptions::new())
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains("must name a database"),
            "{error}"
        );

        let error = Mongo::connect("postgres://localhost/app", PoolOptions::new())
            .await
            .unwrap_err();
        assert!(matches!(error, DbError::Config { .. }), "{error:?}");
    }
}
