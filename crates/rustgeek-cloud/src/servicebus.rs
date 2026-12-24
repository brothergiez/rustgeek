//! Azure Service Bus.

use std::fmt;

use base64::Engine as _;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::{CloudError, CloudMessage, client, required};

/// One Service Bus queue.
#[derive(Clone)]
pub struct ServiceBus {
    http: reqwest::Client,
    namespace: String,
    queue: String,
    policy: String,
    key: String,
}

impl fmt::Debug for ServiceBus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServiceBus")
            .field("namespace", &self.namespace)
            .field("queue", &self.queue)
            .finish_non_exhaustive()
    }
}

impl ServiceBus {
    /// `namespace` is the host prefix, `policy` the shared access policy name
    /// and `key` its key.
    pub fn new(
        namespace: impl Into<String>,
        queue: impl Into<String>,
        policy: impl Into<String>,
        key: impl Into<String>,
    ) -> Result<Self, CloudError> {
        let namespace = namespace.into();
        let queue = queue.into();
        let policy = policy.into();
        let key = key.into();
        required("namespace", &namespace)?;
        required("queue", &queue)?;
        required("policy", &policy)?;
        required("key", &key)?;
        Ok(Self {
            http: client()?,
            namespace,
            queue,
            policy,
            key,
        })
    }

    /// Sends `body`.
    pub async fn send(&self, body: &str) -> Result<(), CloudError> {
        let url = self.url("/messages");
        let response = self
            .http
            .post(url)
            .header("Authorization", self.sas()?)
            .header(
                "Content-Type",
                "application/atom+xml;type=entry;charset=utf-8",
            )
            .body(body.to_owned())
            .send()
            .await
            .map_err(CloudError::backend)?;
        if !response.status().is_success() {
            return Err(CloudError::backend(format!(
                "Service Bus returned {}",
                response.status()
            )));
        }
        Ok(())
    }

    /// Receives and locks one message, or `None`.
    pub async fn receive(&self) -> Result<Option<CloudMessage>, CloudError> {
        let url = self.url("/messages/head");
        let response = self
            .http
            .post(url)
            .header("Authorization", self.sas()?)
            .send()
            .await
            .map_err(CloudError::backend)?;
        if response.status() == reqwest::StatusCode::NO_CONTENT {
            return Ok(None);
        }
        if !response.status().is_success() {
            return Err(CloudError::backend(format!(
                "Service Bus returned {}",
                response.status()
            )));
        }
        let location = response
            .headers()
            .get("Location")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let body = response.text().await.map_err(CloudError::backend)?;
        if location.is_empty() {
            return Ok(None);
        }
        Ok(Some(CloudMessage {
            body,
            receipt: location,
        }))
    }

    /// Completes a locked message. `receipt` is the `Location` from [`Self::receive`].
    pub async fn delete(&self, receipt: &str) -> Result<(), CloudError> {
        required("receipt", receipt)?;
        let response = self
            .http
            .delete(receipt)
            .header("Authorization", self.sas()?)
            .send()
            .await
            .map_err(CloudError::backend)?;
        if !response.status().is_success() {
            return Err(CloudError::backend(format!(
                "Service Bus returned {}",
                response.status()
            )));
        }
        Ok(())
    }

    fn url(&self, suffix: &str) -> String {
        format!(
            "https://{}.servicebus.windows.net/{}{suffix}",
            self.namespace, self.queue
        )
    }

    fn sas(&self) -> Result<String, CloudError> {
        let resource = format!(
            "https://{}.servicebus.windows.net/{}",
            self.namespace, self.queue
        );
        let expiry = chrono::Utc::now().timestamp() + 300;
        let encoded = urlencoding_lite(&resource);
        let string_to_sign = format!("{encoded}\n{expiry}");
        let mut mac =
            Hmac::<Sha256>::new_from_slice(self.key.as_bytes()).map_err(CloudError::backend)?;
        mac.update(string_to_sign.as_bytes());
        let signature =
            base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
        Ok(format!(
            "SharedAccessSignature sr={encoded}&sig={}&se={expiry}&skn={}",
            urlencoding_lite(&signature),
            urlencoding_lite(&self.policy)
        ))
    }
}

fn urlencoding_lite(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}
