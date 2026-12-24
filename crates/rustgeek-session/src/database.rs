//! Database sessions.

use rustgeek_core::BoxFuture;
use rustgeek_database::{Database, Dialect};
use serde::Deserialize;

use crate::SessionError;
use crate::store::{SessionRecord, SessionStore, check_id, now};

/// Keeps sessions in a SQL table.
#[derive(Clone)]
pub struct DatabaseSessions {
    db: Database,
    table: String,
}

#[derive(Deserialize)]
struct SessionRow {
    payload: String,
    expires_at: i64,
}

impl DatabaseSessions {
    /// Uses `geek_sessions` in `db`.
    pub fn new(db: Database) -> Self {
        Self {
            db,
            table: "geek_sessions".to_owned(),
        }
    }

    /// Uses another table name.
    pub fn table(mut self, table: impl Into<String>) -> Result<Self, SessionError> {
        let table = table.into();
        let valid = !table.is_empty()
            && table
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            && !table.as_bytes()[0].is_ascii_digit();
        if !valid {
            return Err(SessionError::invalid("session table name is not usable"));
        }
        self.table = table;
        Ok(self)
    }

    /// Creates the session table when it is missing.
    pub async fn install(&self) -> Result<(), SessionError> {
        self.db
            .batch(&self.schema())
            .await
            .map_err(SessionError::store)
    }

    fn schema(&self) -> String {
        let table = &self.table;
        match self.db.dialect() {
            Dialect::SqlServer => format!(
                "IF OBJECT_ID(N'{table}', N'U') IS NULL CREATE TABLE {table} (\
                 id NVARCHAR(128) NOT NULL PRIMARY KEY, \
                 payload NVARCHAR(MAX) NOT NULL, \
                 expires_at BIGINT NOT NULL)"
            ),
            Dialect::MySql => format!(
                "CREATE TABLE IF NOT EXISTS {table} (\
                 id VARCHAR(128) NOT NULL PRIMARY KEY, \
                 payload LONGTEXT NOT NULL, \
                 expires_at BIGINT NOT NULL) DEFAULT CHARSET = utf8mb4"
            ),
            Dialect::Postgres | Dialect::Sqlite => format!(
                "CREATE TABLE IF NOT EXISTS {table} (\
                 id VARCHAR(128) NOT NULL PRIMARY KEY, \
                 payload TEXT NOT NULL, \
                 expires_at BIGINT NOT NULL)"
            ),
            _ => format!(
                "CREATE TABLE IF NOT EXISTS {table} (\
                 id VARCHAR(128) NOT NULL PRIMARY KEY, \
                 payload TEXT NOT NULL, \
                 expires_at BIGINT NOT NULL)"
            ),
        }
    }

    fn placeholder(&self, index: usize) -> String {
        self.db.dialect().placeholder(index).into_owned()
    }
}

impl SessionStore for DatabaseSessions {
    fn load<'a>(
        &'a self,
        id: &'a str,
    ) -> BoxFuture<'a, Result<Option<SessionRecord>, SessionError>> {
        Box::pin(async move {
            check_id(id)?;
            let sql = format!(
                "SELECT payload, expires_at FROM {} WHERE id = {}",
                self.table,
                self.placeholder(1)
            );
            let row: Option<SessionRow> = self
                .db
                .query(&sql)
                .bind(id)
                .fetch_optional()
                .await
                .map_err(SessionError::store)?;
            let Some(row) = row else {
                return Ok(None);
            };
            if row.expires_at <= now() as i64 {
                self.destroy(id).await?;
                return Ok(None);
            }
            let record = serde_json::from_str(&row.payload).map_err(SessionError::store)?;
            Ok(Some(record))
        })
    }

    fn save<'a>(
        &'a self,
        id: &'a str,
        record: &'a SessionRecord,
    ) -> BoxFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            check_id(id)?;
            let payload = serde_json::to_string(record).map_err(SessionError::store)?;
            let expires = record.expires_at as i64;
            let update = format!(
                "UPDATE {} SET payload = {}, expires_at = {} WHERE id = {}",
                self.table,
                self.placeholder(1),
                self.placeholder(2),
                self.placeholder(3)
            );
            let updated = self
                .db
                .sql(&update)
                .bind(payload.clone())
                .bind(expires)
                .bind(id)
                .execute()
                .await
                .map_err(SessionError::store)?;
            if updated.rows_affected() == 0 {
                let insert = format!(
                    "INSERT INTO {} (id, payload, expires_at) VALUES ({}, {}, {})",
                    self.table,
                    self.placeholder(1),
                    self.placeholder(2),
                    self.placeholder(3)
                );
                self.db
                    .sql(&insert)
                    .bind(id)
                    .bind(payload)
                    .bind(expires)
                    .execute()
                    .await
                    .map_err(SessionError::store)?;
            }
            Ok(())
        })
    }

    fn destroy<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            check_id(id)?;
            let sql = format!(
                "DELETE FROM {} WHERE id = {}",
                self.table,
                self.placeholder(1)
            );
            self.db
                .sql(&sql)
                .bind(id)
                .execute()
                .await
                .map_err(SessionError::store)?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustgeek_database::PoolOptions;
    use std::time::Duration;

    #[tokio::test]
    async fn stores_a_session_in_sqlite() {
        let db = rustgeek_sqlite::connect(
            "sqlite::memory:",
            PoolOptions::new().max_connections(1).min_connections(1),
        )
        .await
        .unwrap();
        let store = DatabaseSessions::new(db);
        store.install().await.unwrap();
        let mut record = SessionRecord::fresh(Duration::from_secs(60));
        record.data.insert("user".into(), serde_json::json!("ana"));
        store.save("session1", &record).await.unwrap();
        assert_eq!(store.load("session1").await.unwrap(), Some(record.clone()));
        record.data.insert("user".into(), serde_json::json!("bea"));
        store.save("session1", &record).await.unwrap();
        assert_eq!(store.load("session1").await.unwrap(), Some(record));
        store.destroy("session1").await.unwrap();
        assert!(store.load("session1").await.unwrap().is_none());
    }
}
