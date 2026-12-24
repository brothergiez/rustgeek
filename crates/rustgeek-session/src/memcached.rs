//! Memcached sessions.

use rustgeek_core::BoxFuture;
use std::fmt;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::Mutex;

use crate::SessionError;
use crate::store::{SessionRecord, SessionStore, check_id, now};

/// Keeps sessions in Memcached.
pub struct MemcachedSessions {
    addr: String,
    connection: Mutex<Option<BufReader<TcpStream>>>,
}

impl fmt::Debug for MemcachedSessions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemcachedSessions")
            .field("addr", &self.addr)
            .finish_non_exhaustive()
    }
}

impl MemcachedSessions {
    /// Connects to `host:port`.
    pub async fn connect(addr: impl Into<String>) -> Result<Self, SessionError> {
        let addr = addr.into();
        if addr.trim().is_empty() {
            return Err(SessionError::invalid("memcached address must not be empty"));
        }
        let stream = TcpStream::connect(&addr)
            .await
            .map_err(SessionError::store)?;
        Ok(Self {
            addr,
            connection: Mutex::new(Some(BufReader::new(stream))),
        })
    }

    async fn roundtrip(&self, request: &[u8]) -> Result<Vec<u8>, SessionError> {
        let mut guard = self.connection.lock().await;
        if guard.is_none() {
            let stream = TcpStream::connect(&self.addr)
                .await
                .map_err(SessionError::store)?;
            *guard = Some(BufReader::new(stream));
        }
        let stream = guard.as_mut().expect("connection");
        stream
            .get_mut()
            .write_all(request)
            .await
            .map_err(SessionError::store)?;
        let mut header = String::new();
        stream
            .read_line(&mut header)
            .await
            .map_err(SessionError::store)?;
        if let Some(rest) = header.strip_prefix("VALUE ") {
            let bytes = rest
                .split_whitespace()
                .nth(2)
                .and_then(|value| value.parse::<usize>().ok())
                .ok_or_else(|| SessionError::store("memcached value is malformed"))?;
            let mut data = vec![0; bytes + 2];
            stream
                .read_exact(&mut data)
                .await
                .map_err(SessionError::store)?;
            let mut end = String::new();
            stream
                .read_line(&mut end)
                .await
                .map_err(SessionError::store)?;
            data.truncate(bytes);
            return Ok(data);
        }
        Ok(header.into_bytes())
    }

    fn key(id: &str) -> String {
        format!("geek:session:{id}")
    }
}

impl SessionStore for MemcachedSessions {
    fn load<'a>(
        &'a self,
        id: &'a str,
    ) -> BoxFuture<'a, Result<Option<SessionRecord>, SessionError>> {
        Box::pin(async move {
            check_id(id)?;
            let request = format!("get {}\r\n", Self::key(id));
            let response = self.roundtrip(request.as_bytes()).await?;
            if response.starts_with(b"END") {
                return Ok(None);
            }
            let record: SessionRecord =
                serde_json::from_slice(&response).map_err(SessionError::store)?;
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
            let payload = serde_json::to_vec(record).map_err(SessionError::store)?;
            let ttl = record.expires_at.saturating_sub(now()).max(1);
            let mut request =
                format!("set {} 0 {ttl} {}\r\n", Self::key(id), payload.len()).into_bytes();
            request.extend_from_slice(&payload);
            request.extend_from_slice(b"\r\n");
            let response = self.roundtrip(&request).await?;
            if response.starts_with(b"STORED") {
                Ok(())
            } else {
                Err(SessionError::store("memcached did not store the session"))
            }
        })
    }

    fn destroy<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            check_id(id)?;
            let request = format!("delete {}\r\n", Self::key(id));
            self.roundtrip(request.as_bytes()).await?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn stores_a_session_against_the_memcached_protocol() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            let mut values = std::collections::HashMap::<String, Vec<u8>>::new();
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let mut reader = BufReader::new(stream);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                        break;
                    }
                    let mut parts = line.split_whitespace();
                    match parts.next() {
                        Some("set") => {
                            let key = parts.next().unwrap_or_default().to_owned();
                            let len = parts
                                .nth(2)
                                .and_then(|value| value.parse().ok())
                                .unwrap_or(0);
                            let mut data = vec![0; len + 2];
                            reader.read_exact(&mut data).await.unwrap();
                            data.truncate(len);
                            values.insert(key, data);
                            reader.get_mut().write_all(b"STORED\r\n").await.unwrap();
                        }
                        Some("get") => {
                            let key = parts.next().unwrap_or_default();
                            if let Some(data) = values.get(key) {
                                let header = format!("VALUE {key} 0 {}\r\n", data.len());
                                reader.get_mut().write_all(header.as_bytes()).await.unwrap();
                                reader.get_mut().write_all(data).await.unwrap();
                                reader.get_mut().write_all(b"\r\n").await.unwrap();
                            }
                            reader.get_mut().write_all(b"END\r\n").await.unwrap();
                        }
                        Some("delete") => {
                            let key = parts.next().unwrap_or_default();
                            if values.remove(key).is_some() {
                                reader.get_mut().write_all(b"DELETED\r\n").await.unwrap();
                            } else {
                                reader.get_mut().write_all(b"NOT_FOUND\r\n").await.unwrap();
                            }
                        }
                        _ => break,
                    }
                }
            }
        });
        let store = MemcachedSessions::connect(addr).await.unwrap();
        let record = SessionRecord::fresh(Duration::from_secs(30));
        store.save("session1", &record).await.unwrap();
        assert_eq!(store.load("session1").await.unwrap(), Some(record));
        store.destroy("session1").await.unwrap();
        assert!(store.load("session1").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn stores_a_session_in_memcached() {
        let Ok(addr) = std::env::var("RUSTGEEK_TEST_MEMCACHED") else {
            eprintln!("RUSTGEEK_TEST_MEMCACHED is not set; skipping");
            return;
        };
        let store = MemcachedSessions::connect(addr).await.unwrap();
        let id = format!("session{}", std::process::id());
        let record = SessionRecord::fresh(Duration::from_secs(30));
        store.save(&id, &record).await.unwrap();
        assert_eq!(store.load(&id).await.unwrap(), Some(record));
        store.destroy(&id).await.unwrap();
        assert!(store.load(&id).await.unwrap().is_none());
    }
}
