//! Google Cloud Pub/Sub.

use std::fmt;

use base64::Engine as _;

use crate::{CloudError, CloudMessage, client, required};

/// One Pub/Sub topic and subscription.
#[derive(Clone)]
pub struct PubSub {
    http: reqwest::Client,
    base: String,
    project: String,
    topic: String,
    subscription: String,
    token: String,
}

impl fmt::Debug for PubSub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PubSub")
            .field("project", &self.project)
            .field("topic", &self.topic)
            .field("subscription", &self.subscription)
            .finish_non_exhaustive()
    }
}

impl PubSub {
    /// `token` is an OAuth access token. `base` is usually
    /// `https://pubsub.googleapis.com`, or a local emulator.
    pub fn new(
        base: impl Into<String>,
        project: impl Into<String>,
        topic: impl Into<String>,
        subscription: impl Into<String>,
        token: impl Into<String>,
    ) -> Result<Self, CloudError> {
        let base = base.into();
        let project = project.into();
        let topic = topic.into();
        let subscription = subscription.into();
        required("base", &base)?;
        required("project", &project)?;
        required("topic", &topic)?;
        required("subscription", &subscription)?;
        Ok(Self {
            http: client()?,
            base: base.trim_end_matches('/').to_owned(),
            project,
            topic,
            subscription,
            token: token.into(),
        })
    }

    /// Publishes `body` to the topic.
    pub async fn send(&self, body: &str) -> Result<(), CloudError> {
        let data = base64::engine::general_purpose::STANDARD.encode(body.as_bytes());
        let url = format!(
            "{}/v1/projects/{}/topics/{}:publish",
            self.base, self.project, self.topic
        );
        self.post(&url, serde_json::json!({ "messages": [{ "data": data }] }))
            .await?;
        Ok(())
    }

    /// Pulls one message, or `None`.
    pub async fn receive(&self) -> Result<Option<CloudMessage>, CloudError> {
        let url = format!(
            "{}/v1/projects/{}/subscriptions/{}:pull",
            self.base, self.project, self.subscription
        );
        let body = self
            .post(
                &url,
                serde_json::json!({ "maxMessages": 1, "returnImmediately": true }),
            )
            .await?;
        let Some(received) = body.pointer("/receivedMessages/0") else {
            return Ok(None);
        };
        let receipt = received
            .get("ackId")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_owned();
        let data = received
            .pointer("/message/data")
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(CloudError::backend)?;
        let text = String::from_utf8(bytes).map_err(CloudError::backend)?;
        Ok(Some(CloudMessage {
            body: text,
            receipt,
        }))
    }

    /// Acknowledges a pulled message.
    pub async fn delete(&self, receipt: &str) -> Result<(), CloudError> {
        required("receipt", receipt)?;
        let url = format!(
            "{}/v1/projects/{}/subscriptions/{}:acknowledge",
            self.base, self.project, self.subscription
        );
        self.post(&url, serde_json::json!({ "ackIds": [receipt] }))
            .await?;
        Ok(())
    }

    async fn post(
        &self,
        url: &str,
        payload: serde_json::Value,
    ) -> Result<serde_json::Value, CloudError> {
        let mut request = self.http.post(url).json(&payload);
        if !self.token.is_empty() {
            request = request.bearer_auth(&self.token);
        }
        let response = request.send().await.map_err(CloudError::backend)?;
        let status = response.status();
        let bytes = response.bytes().await.map_err(CloudError::backend)?;
        if !status.is_success() {
            return Err(CloudError::backend(format!("Pub/Sub returned {status}")));
        }
        if bytes.is_empty() {
            return Ok(serde_json::Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(CloudError::backend)
    }
}
