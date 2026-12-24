//! DynamoDB sessions.

use std::fmt;

use hmac::{Hmac, Mac};
use rustgeek_core::BoxFuture;
use sha2::{Digest, Sha256};

use crate::SessionError;
use crate::store::{SessionRecord, SessionStore, check_id, now};

type HmacSha256 = Hmac<Sha256>;

/// Keeps sessions in a DynamoDB table.
#[derive(Clone)]
pub struct DynamoSessions {
    http: reqwest::Client,
    endpoint: String,
    region: String,
    table: String,
    access_key: String,
    secret_key: String,
}

impl fmt::Debug for DynamoSessions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DynamoSessions")
            .field("region", &self.region)
            .field("table", &self.table)
            .finish_non_exhaustive()
    }
}

impl DynamoSessions {
    /// Uses static keys. The table must have a string partition key `id`.
    pub fn new(
        region: impl Into<String>,
        table: impl Into<String>,
        access_key: impl Into<String>,
        secret_key: impl Into<String>,
    ) -> Result<Self, SessionError> {
        let region = region.into();
        let table = table.into();
        let access_key = access_key.into();
        let secret_key = secret_key.into();
        if region.trim().is_empty() || table.trim().is_empty() {
            return Err(SessionError::invalid(
                "DynamoDB region and table are required",
            ));
        }
        if access_key.trim().is_empty() || secret_key.trim().is_empty() {
            return Err(SessionError::invalid("DynamoDB credentials are required"));
        }
        let http = reqwest::Client::builder()
            .build()
            .map_err(SessionError::store)?;
        Ok(Self {
            http,
            endpoint: format!("https://dynamodb.{region}.amazonaws.com/"),
            region,
            table,
            access_key,
            secret_key,
        })
    }

    /// Sends requests to `endpoint`, such as a local DynamoDB.
    #[must_use]
    pub fn endpoint(mut self, endpoint: impl Into<String>) -> Self {
        let mut endpoint = endpoint.into();
        if !endpoint.ends_with('/') {
            endpoint.push('/');
        }
        self.endpoint = endpoint;
        self
    }

    async fn call(
        &self,
        target: &str,
        payload: serde_json::Value,
    ) -> Result<serde_json::Value, SessionError> {
        let body = payload.to_string();
        let host = host_of(&self.endpoint)?;
        let now = chrono::Utc::now();
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date = now.format("%Y%m%d").to_string();
        let payload_hash = hex(&Sha256::digest(body.as_bytes()));
        let canonical = format!(
            "POST\n/\n\ncontent-type:application/x-amz-json-1.0\nhost:{host}\nx-amz-date:{amz_date}\nx-amz-target:{target}\n\ncontent-type;host;x-amz-date;x-amz-target\n{payload_hash}"
        );
        let scope = format!("{date}/{}/dynamodb/aws4_request", self.region);
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
            hex(&Sha256::digest(canonical.as_bytes()))
        );
        let signing_key = signing_key(&self.secret_key, &date, &self.region)?;
        let signature = hex(&hmac(&signing_key, string_to_sign.as_bytes())?);
        let authorization = format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders=content-type;host;x-amz-date;x-amz-target, Signature={signature}",
            self.access_key
        );
        let response = self
            .http
            .post(&self.endpoint)
            .header("content-type", "application/x-amz-json-1.0")
            .header("x-amz-date", amz_date)
            .header("x-amz-target", target)
            .header("authorization", authorization)
            .body(body)
            .send()
            .await
            .map_err(SessionError::store)?;
        let status = response.status();
        let bytes = response.bytes().await.map_err(SessionError::store)?;
        if !status.is_success() {
            return Err(SessionError::store(format!("DynamoDB returned {status}")));
        }
        if bytes.is_empty() {
            return Ok(serde_json::Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(SessionError::store)
    }
}

impl SessionStore for DynamoSessions {
    fn load<'a>(
        &'a self,
        id: &'a str,
    ) -> BoxFuture<'a, Result<Option<SessionRecord>, SessionError>> {
        Box::pin(async move {
            check_id(id)?;
            let body = self
                .call(
                    "DynamoDB_20120810.GetItem",
                    serde_json::json!({
                        "TableName": self.table,
                        "Key": { "id": { "S": id } }
                    }),
                )
                .await?;
            let Some(payload) = body
                .pointer("/Item/payload/S")
                .and_then(|value| value.as_str())
            else {
                return Ok(None);
            };
            let record: SessionRecord =
                serde_json::from_str(payload).map_err(SessionError::store)?;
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
            self.call(
                "DynamoDB_20120810.PutItem",
                serde_json::json!({
                    "TableName": self.table,
                    "Item": {
                        "id": { "S": id },
                        "payload": { "S": payload },
                        "expires_at": { "N": record.expires_at.to_string() }
                    }
                }),
            )
            .await?;
            Ok(())
        })
    }

    fn destroy<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            check_id(id)?;
            self.call(
                "DynamoDB_20120810.DeleteItem",
                serde_json::json!({
                    "TableName": self.table,
                    "Key": { "id": { "S": id } }
                }),
            )
            .await?;
            Ok(())
        })
    }
}

fn host_of(endpoint: &str) -> Result<String, SessionError> {
    let rest = endpoint
        .split_once("://")
        .map(|(_, rest)| rest)
        .ok_or_else(|| SessionError::invalid("DynamoDB endpoint must include a scheme"))?;
    let host = rest.split('/').next().unwrap_or_default();
    if host.is_empty() {
        Err(SessionError::invalid("DynamoDB endpoint host is missing"))
    } else {
        Ok(host.to_owned())
    }
}

fn signing_key(secret: &str, date: &str, region: &str) -> Result<Vec<u8>, SessionError> {
    let date_key = hmac(format!("AWS4{secret}").as_bytes(), date.as_bytes())?;
    let region_key = hmac(&date_key, region.as_bytes())?;
    let service_key = hmac(&region_key, b"dynamodb")?;
    hmac(&service_key, b"aws4_request")
}

fn hmac(key: &[u8], data: &[u8]) -> Result<Vec<u8>, SessionError> {
    let mut mac = HmacSha256::new_from_slice(key).map_err(SessionError::store)?;
    mac.update(data);
    Ok(mac.finalize().into_bytes().to_vec())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn hides_the_secret_key() {
        let store = DynamoSessions::new("us-east-1", "sessions", "AKIA", "secret").unwrap();
        assert!(!format!("{store:?}").contains("secret"));
    }

    #[tokio::test]
    async fn stores_a_session_in_dynamodb() {
        let Ok(endpoint) = std::env::var("RUSTGEEK_TEST_DYNAMODB_URL") else {
            eprintln!("RUSTGEEK_TEST_DYNAMODB_URL is not set; skipping");
            return;
        };
        let store = DynamoSessions::new("us-east-1", "geek_sessions", "local", "local")
            .unwrap()
            .endpoint(endpoint);
        let created = store
            .call(
                "DynamoDB_20120810.CreateTable",
                serde_json::json!({
                    "TableName": "geek_sessions",
                    "AttributeDefinitions": [{ "AttributeName": "id", "AttributeType": "S" }],
                    "KeySchema": [{ "AttributeName": "id", "KeyType": "HASH" }],
                    "BillingMode": "PAY_PER_REQUEST"
                }),
            )
            .await;
        if let Err(error) = created {
            let again = store
                .call(
                    "DynamoDB_20120810.DescribeTable",
                    serde_json::json!({ "TableName": "geek_sessions" }),
                )
                .await;
            assert!(again.is_ok(), "could not create the session table: {error}");
        }
        let id = format!("session{}", std::process::id());
        let record = SessionRecord::fresh(Duration::from_secs(30));
        store.save(&id, &record).await.unwrap();
        assert_eq!(store.load(&id).await.unwrap(), Some(record));
        store.destroy(&id).await.unwrap();
        assert!(store.load(&id).await.unwrap().is_none());
    }
}
