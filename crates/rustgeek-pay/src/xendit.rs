//! Xendit invoices.

use std::fmt;

use base64::Engine as _;

use crate::{PayError, Payment, client, required, same_secret};

/// Xendit secret-key client.
#[derive(Clone)]
pub struct Xendit {
    http: reqwest::Client,
    secret_key: String,
}

impl fmt::Debug for Xendit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Xendit").finish_non_exhaustive()
    }
}

impl Xendit {
    /// Uses a Xendit secret key.
    pub fn new(secret_key: impl Into<String>) -> Result<Self, PayError> {
        let secret_key = secret_key.into();
        required("secret key", &secret_key)?;
        Ok(Self {
            http: client()?,
            secret_key,
        })
    }

    /// Creates an invoice. `amount` is in whole rupiah.
    pub async fn create_invoice(
        &self,
        external_id: &str,
        amount: i64,
        description: &str,
    ) -> Result<Payment, PayError> {
        required("external id", external_id)?;
        if amount <= 0 {
            return Err(PayError::invalid("amount must be positive"));
        }
        let auth =
            base64::engine::general_purpose::STANDARD.encode(format!("{}:", self.secret_key));
        let response = self
            .http
            .post("https://api.xendit.co/v2/invoices")
            .header("Authorization", format!("Basic {auth}"))
            .json(&serde_json::json!({
                "external_id": external_id,
                "amount": amount,
                "description": description
            }))
            .send()
            .await
            .map_err(PayError::backend)?;
        let status = response.status();
        let bytes = response.bytes().await.map_err(PayError::backend)?;
        if !status.is_success() {
            return Err(PayError::backend(format!("Xendit returned {status}")));
        }
        let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(PayError::backend)?;
        Ok(Payment {
            id: text(&value, "id")?,
            reference: text(&value, "invoice_url")?,
            status: text(&value, "status")?,
        })
    }

    /// Checks the `x-callback-token` header against the configured token.
    pub fn verify_callback(
        &self,
        callback_token: &str,
        expected_token: &str,
    ) -> Result<(), PayError> {
        required("callback token", callback_token)?;
        required("expected token", expected_token)?;
        if same_secret(callback_token, expected_token) {
            Ok(())
        } else {
            Err(PayError::invalid("Xendit callback token does not match"))
        }
    }
}

fn text(value: &serde_json::Value, key: &str) -> Result<String, PayError> {
    value
        .get(key)
        .and_then(|item| item.as_str())
        .map(str::to_owned)
        .ok_or_else(|| PayError::backend(format!("Xendit response is missing {key}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_matching_callback_token() {
        let xendit = Xendit::new("xnd").unwrap();
        xendit.verify_callback("token", "token").unwrap();
        assert!(xendit.verify_callback("token", "other").is_err());
    }

    #[test]
    fn hides_the_secret_key() {
        let xendit = Xendit::new("xnd_secret").unwrap();
        assert!(!format!("{xendit:?}").contains("xnd_secret"));
    }
}
