//! Amazon SQS.

use std::fmt;

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::{CloudError, CloudMessage, client, required};

type HmacSha256 = Hmac<Sha256>;

/// One SQS queue.
#[derive(Clone)]
pub struct Sqs {
    http: reqwest::Client,
    region: String,
    queue_url: String,
    access_key: String,
    secret_key: String,
}

impl fmt::Debug for Sqs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sqs")
            .field("region", &self.region)
            .field("queue_url", &self.queue_url)
            .finish_non_exhaustive()
    }
}

impl Sqs {
    /// Uses static access keys for `queue_url` in `region`.
    pub fn new(
        region: impl Into<String>,
        queue_url: impl Into<String>,
        access_key: impl Into<String>,
        secret_key: impl Into<String>,
    ) -> Result<Self, CloudError> {
        let region = region.into();
        let queue_url = queue_url.into();
        let access_key = access_key.into();
        let secret_key = secret_key.into();
        required("region", &region)?;
        required("queue_url", &queue_url)?;
        required("access_key", &access_key)?;
        required("secret_key", &secret_key)?;
        Ok(Self {
            http: client()?,
            region,
            queue_url,
            access_key,
            secret_key,
        })
    }

    /// Sends `body`.
    pub async fn send(&self, body: &str) -> Result<(), CloudError> {
        self.send_later(body, 0).await
    }

    /// Sends `body` to become visible after `delay_seconds`, at most 900.
    pub async fn send_later(&self, body: &str, delay_seconds: u32) -> Result<(), CloudError> {
        self.call(
            "AmazonSQS.SendMessage",
            serde_json::json!({
                "QueueUrl": self.queue_url,
                "MessageBody": body,
                "DelaySeconds": delay_seconds.min(900)
            }),
        )
        .await?;
        Ok(())
    }

    /// Receives one message, or `None` when the queue is empty.
    pub async fn receive(&self) -> Result<Option<CloudMessage>, CloudError> {
        Ok(self
            .receive_with(1, None)
            .await?
            .map(|message| CloudMessage {
                body: message.body,
                receipt: message.receipt,
            }))
    }

    /// Receives one message without waiting, hidden for `visibility_seconds`.
    #[cfg(feature = "jobs")]
    pub(crate) async fn receive_job(
        &self,
        visibility_seconds: u32,
    ) -> Result<Option<Received>, CloudError> {
        self.receive_with(0, Some(visibility_seconds.clamp(1, 43_200)))
            .await
    }

    async fn receive_with(
        &self,
        wait_seconds: u32,
        visibility_seconds: Option<u32>,
    ) -> Result<Option<Received>, CloudError> {
        let mut payload = serde_json::json!({
            "QueueUrl": self.queue_url,
            "MaxNumberOfMessages": 1,
            "WaitTimeSeconds": wait_seconds,
            "AttributeNames": ["ApproximateReceiveCount"]
        });
        if let Some(visibility) = visibility_seconds {
            payload["VisibilityTimeout"] = visibility.into();
        }
        let body = self.call("AmazonSQS.ReceiveMessage", payload).await?;
        let Some(message) = body
            .pointer("/Messages/0")
            .or_else(|| body.pointer("/ReceiveMessageResponse/ReceiveMessageResult/Message"))
        else {
            return Ok(None);
        };
        let text = message
            .get("Body")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_owned();
        let receipt = message
            .get("ReceiptHandle")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_owned();
        if receipt.is_empty() {
            return Ok(None);
        }
        #[cfg(feature = "jobs")]
        let receives = message
            .pointer("/Attributes/ApproximateReceiveCount")
            .and_then(|value| value.as_str())
            .and_then(|value| value.parse().ok())
            .unwrap_or(1);
        Ok(Some(Received {
            body: text,
            receipt,
            #[cfg(feature = "jobs")]
            receives,
        }))
    }

    /// Hides a received message for `seconds`, or makes it visible again with `0`.
    #[cfg(feature = "jobs")]
    pub(crate) async fn change_visibility(
        &self,
        receipt: &str,
        seconds: u32,
    ) -> Result<(), CloudError> {
        required("receipt", receipt)?;
        self.call(
            "AmazonSQS.ChangeMessageVisibility",
            serde_json::json!({
                "QueueUrl": self.queue_url,
                "ReceiptHandle": receipt,
                "VisibilityTimeout": seconds.min(43_200)
            }),
        )
        .await?;
        Ok(())
    }

    /// Approximate visible and in-flight message counts.
    #[cfg(feature = "jobs")]
    pub(crate) async fn approximate_counts(&self) -> Result<(u64, u64), CloudError> {
        let body = self
            .call(
                "AmazonSQS.GetQueueAttributes",
                serde_json::json!({
                    "QueueUrl": self.queue_url,
                    "AttributeNames": [
                        "ApproximateNumberOfMessages",
                        "ApproximateNumberOfMessagesNotVisible"
                    ]
                }),
            )
            .await?;
        let read = |name: &str| {
            body.pointer(&format!("/Attributes/{name}"))
                .and_then(|value| value.as_str())
                .and_then(|value| value.parse().ok())
                .unwrap_or(0)
        };
        Ok((
            read("ApproximateNumberOfMessages"),
            read("ApproximateNumberOfMessagesNotVisible"),
        ))
    }

    /// Deletes a received message.
    pub async fn delete(&self, receipt: &str) -> Result<(), CloudError> {
        required("receipt", receipt)?;
        self.call(
            "AmazonSQS.DeleteMessage",
            serde_json::json!({ "QueueUrl": self.queue_url, "ReceiptHandle": receipt }),
        )
        .await?;
        Ok(())
    }

    async fn call(
        &self,
        target: &str,
        payload: serde_json::Value,
    ) -> Result<serde_json::Value, CloudError> {
        let body = payload.to_string();
        let (endpoint, host) = endpoint_of(&self.queue_url)?;
        let now = chrono::Utc::now();
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date = now.format("%Y%m%d").to_string();
        let payload_hash = hex(&Sha256::digest(body.as_bytes()));
        let canonical = format!(
            "POST\n/\n\ncontent-type:application/x-amz-json-1.0\nhost:{host}\nx-amz-date:{amz_date}\nx-amz-target:{target}\n\ncontent-type;host;x-amz-date;x-amz-target\n{payload_hash}"
        );
        let scope = format!("{date}/{}/sqs/aws4_request", self.region);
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
            .post(endpoint)
            .header("content-type", "application/x-amz-json-1.0")
            .header("x-amz-date", amz_date)
            .header("x-amz-target", target)
            .header("authorization", authorization)
            .body(body)
            .send()
            .await
            .map_err(CloudError::backend)?;
        let status = response.status();
        let bytes = response.bytes().await.map_err(CloudError::backend)?;
        if !status.is_success() {
            return Err(CloudError::backend(format!("SQS returned {status}")));
        }
        if bytes.is_empty() {
            return Ok(serde_json::Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(CloudError::backend)
    }
}

/// A message received for the job queue.
pub(crate) struct Received {
    pub(crate) body: String,
    pub(crate) receipt: String,
    #[cfg(feature = "jobs")]
    pub(crate) receives: u32,
}

fn endpoint_of(queue_url: &str) -> Result<(String, String), CloudError> {
    let (scheme, rest) = queue_url
        .split_once("://")
        .ok_or_else(|| CloudError::invalid("SQS queue URL must include a scheme"))?;
    if scheme != "https" && scheme != "http" {
        return Err(CloudError::invalid("SQS queue URL must use http or https"));
    }
    let host = rest.split('/').next().unwrap_or_default();
    required("queue host", host)?;
    Ok((format!("{scheme}://{host}/"), host.to_owned()))
}

fn signing_key(secret: &str, date: &str, region: &str) -> Result<Vec<u8>, CloudError> {
    let date_key = hmac(format!("AWS4{secret}").as_bytes(), date.as_bytes())?;
    let region_key = hmac(&date_key, region.as_bytes())?;
    let service_key = hmac(&region_key, b"sqs")?;
    hmac(&service_key, b"aws4_request")
}

fn hmac(key: &[u8], data: &[u8]) -> Result<Vec<u8>, CloudError> {
    let mut mac = HmacSha256::new_from_slice(key).map_err(CloudError::backend)?;
    mac.update(data);
    Ok(mac.finalize().into_bytes().to_vec())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_queue_host() {
        assert_eq!(
            endpoint_of("https://sqs.us-east-1.amazonaws.com/123/jobs")
                .unwrap()
                .1,
            "sqs.us-east-1.amazonaws.com"
        );
        assert!(Sqs::new("us-east-1", "", "a", "b").is_err());
    }
}
