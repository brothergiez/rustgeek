//! Redis sessions.

use std::fmt;

use redis::aio::ConnectionManager;
use rustgeek_core::BoxFuture;
use rustls::crypto::{CryptoProvider, aws_lc_rs};

use crate::SessionError;
use crate::store::{SessionRecord, SessionStore, check_id, now};

/// Keeps sessions in Redis.
#[derive(Clone)]
pub struct RedisSessions {
    connection: ConnectionManager,
    prefix: String,
}

impl fmt::Debug for RedisSessions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RedisSessions")
            .field("prefix", &self.prefix)
            .finish_non_exhaustive()
    }
}

impl RedisSessions {
    /// Connects to a `redis://` or `rediss://` URL.
    pub async fn connect(url: &str) -> Result<Self, SessionError> {
        if CryptoProvider::get_default().is_none() {
            let _ = aws_lc_rs::default_provider().install_default();
        }
        let client = redis::Client::open(url).map_err(SessionError::store)?;
        let connection = client
            .get_connection_manager()
            .await
            .map_err(SessionError::store)?;
        Ok(Self {
            connection,
            prefix: "geek:session:".to_owned(),
        })
    }

    fn key(&self, id: &str) -> String {
        format!("{}{id}", self.prefix)
    }
}

impl SessionStore for RedisSessions {
    fn load<'a>(
        &'a self,
        id: &'a str,
    ) -> BoxFuture<'a, Result<Option<SessionRecord>, SessionError>> {
        Box::pin(async move {
            check_id(id)?;
            let payload: Option<String> = redis::cmd("GET")
                .arg(self.key(id))
                .query_async(&mut self.connection.clone())
                .await
                .map_err(SessionError::store)?;
            let Some(payload) = payload else {
                return Ok(None);
            };
            let record: SessionRecord =
                serde_json::from_str(&payload).map_err(SessionError::store)?;
            if record.expires_at > now() {
                Ok(Some(record))
            } else {
                self.destroy(id).await?;
                Ok(None)
            }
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
            let ttl = record.expires_at.saturating_sub(now()).max(1);
            let _: () = redis::cmd("SET")
                .arg(self.key(id))
                .arg(payload)
                .arg("EX")
                .arg(ttl)
                .query_async(&mut self.connection.clone())
                .await
                .map_err(SessionError::store)?;
            Ok(())
        })
    }

    fn destroy<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            check_id(id)?;
            let _: () = redis::cmd("DEL")
                .arg(self.key(id))
                .query_async(&mut self.connection.clone())
                .await
                .map_err(SessionError::store)?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn stores_a_session_in_redis() {
        let Ok(url) = std::env::var("RUSTGEEK_TEST_REDIS_URL") else {
            eprintln!("RUSTGEEK_TEST_REDIS_URL is not set; skipping");
            return;
        };
        let store = RedisSessions::connect(&url).await.unwrap();
        let id = format!("session{}", std::process::id());
        let record = SessionRecord::fresh(Duration::from_secs(30));
        store.save(&id, &record).await.unwrap();
        assert_eq!(store.load(&id).await.unwrap(), Some(record));
        store.destroy(&id).await.unwrap();
        assert!(store.load(&id).await.unwrap().is_none());
    }
}
