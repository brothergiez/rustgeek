//! Stripe payment intents.

use std::fmt;

use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::{PayError, Payment, client, required, same_secret};

/// Stripe secret-key client.
#[derive(Clone)]
pub struct Stripe {
    http: reqwest::Client,
    secret_key: String,
}

impl fmt::Debug for Stripe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stripe").finish_non_exhaustive()
    }
}

impl Stripe {
    /// Uses a Stripe secret key.
    pub fn new(secret_key: impl Into<String>) -> Result<Self, PayError> {
        let secret_key = secret_key.into();
        required("secret key", &secret_key)?;
        Ok(Self {
            http: client()?,
            secret_key,
        })
    }

    /// Creates a payment intent. `amount` is in the smallest currency unit.
    pub async fn create_payment_intent(
        &self,
        amount: i64,
        currency: &str,
    ) -> Result<Payment, PayError> {
        if amount <= 0 {
            return Err(PayError::invalid("amount must be positive"));
        }
        required("currency", currency)?;
        let body = serde_urlencoded::to_string([
            ("amount", amount.to_string()),
            ("currency", currency.to_ascii_lowercase()),
        ])
        .map_err(PayError::backend)?;
        let response = self
            .http
            .post("https://api.stripe.com/v1/payment_intents")
            .bearer_auth(&self.secret_key)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .map_err(PayError::backend)?;
        let status = response.status();
        let bytes = response.bytes().await.map_err(PayError::backend)?;
        if !status.is_success() {
            return Err(PayError::backend(format!("Stripe returned {status}")));
        }
        let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(PayError::backend)?;
        Ok(Payment {
            id: text(&value, "id")?,
            reference: text(&value, "client_secret")?,
            status: text(&value, "status")?,
        })
    }

    /// Checks a `Stripe-Signature` header against the raw request body.
    pub fn verify_webhook(
        &self,
        payload: &str,
        signature_header: &str,
        webhook_secret: &str,
    ) -> Result<(), PayError> {
        required("webhook secret", webhook_secret)?;
        let mut timestamp = None;
        let mut signatures = Vec::new();
        for part in signature_header.split(',') {
            let Some((key, value)) = part.split_once('=') else {
                continue;
            };
            match key.trim() {
                "t" => timestamp = Some(value.trim().to_owned()),
                "v1" => signatures.push(value.trim().to_owned()),
                _ => {}
            }
        }
        let timestamp = timestamp
            .ok_or_else(|| PayError::invalid("Stripe signature is missing a timestamp"))?;
        if signatures.is_empty() {
            return Err(PayError::invalid("Stripe signature is missing v1"));
        }
        let signed = format!("{timestamp}.{payload}");
        let mut mac =
            Hmac::<Sha256>::new_from_slice(webhook_secret.as_bytes()).map_err(PayError::backend)?;
        mac.update(signed.as_bytes());
        let expected = hex(&mac.finalize().into_bytes());
        if signatures
            .iter()
            .any(|signature| same_secret(signature, &expected))
        {
            Ok(())
        } else {
            Err(PayError::invalid("Stripe signature does not match"))
        }
    }
}

fn text(value: &serde_json::Value, key: &str) -> Result<String, PayError> {
    value
        .get(key)
        .and_then(|item| item.as_str())
        .map(str::to_owned)
        .ok_or_else(|| PayError::backend(format!("Stripe response is missing {key}")))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_matching_webhook_signature() {
        let stripe = Stripe::new("sk_test").unwrap();
        let payload = r#"{"id":"evt_1"}"#;
        let secret = "whsec_test";
        let timestamp = "1710000000";
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{timestamp}.{payload}").as_bytes());
        let signature = hex(&mac.finalize().into_bytes());
        let header = format!("t={timestamp},v1={signature}");
        stripe.verify_webhook(payload, &header, secret).unwrap();
        assert!(stripe.verify_webhook(payload, &header, "other").is_err());
    }

    #[test]
    fn hides_the_secret_key() {
        let stripe = Stripe::new("sk_live_secret").unwrap();
        assert!(!format!("{stripe:?}").contains("sk_live_secret"));
    }
}
