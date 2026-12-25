//! Payments for RustGeek.
//!
//! Enable `stripe` or `xendit`. Each client creates a charge and checks the
//! provider callback.

use std::fmt;

use rustgeek_core::BoxError;
use rustgeek_error::GeekError;

#[cfg(feature = "stripe")]
mod stripe;
#[cfg(feature = "xendit")]
mod xendit;

#[cfg(feature = "stripe")]
pub use stripe::Stripe;
#[cfg(feature = "xendit")]
pub use xendit::Xendit;

/// A created payment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payment {
    /// Provider payment id.
    pub id: String,
    /// Checkout URL or client secret the frontend needs.
    pub reference: String,
    /// Provider status.
    pub status: String,
}

/// A payment request failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum PayError {
    /// The provider could not be reached or rejected the request.
    Backend(BoxError),
    /// A setting, amount or callback signature is not usable.
    Invalid(String),
}

#[cfg(any(feature = "stripe", feature = "xendit"))]
impl PayError {
    pub(crate) fn backend(error: impl Into<BoxError>) -> Self {
        Self::Backend(error.into())
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }
}

impl fmt::Display for PayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Backend(error) => write!(f, "payment request failed: {error}"),
            Self::Invalid(message) => write!(f, "invalid payment request: {message}"),
        }
    }
}

impl std::error::Error for PayError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Backend(error) => Some(&**error),
            Self::Invalid(_) => None,
        }
    }
}

impl From<PayError> for GeekError {
    fn from(error: PayError) -> Self {
        match error {
            PayError::Invalid(_) => GeekError::bad_request("Invalid payment"),
            PayError::Backend(error) => {
                GeekError::internal("payment request failed").with_source(error)
            }
        }
    }
}

#[cfg(any(feature = "stripe", feature = "xendit"))]
pub(crate) fn required(name: &str, value: &str) -> Result<(), PayError> {
    if value.trim().is_empty() {
        Err(PayError::invalid(format!("{name} must not be empty")))
    } else {
        Ok(())
    }
}

#[cfg(any(feature = "stripe", feature = "xendit"))]
pub(crate) fn client() -> Result<reqwest::Client, PayError> {
    reqwest::Client::builder()
        .build()
        .map_err(PayError::backend)
}

#[cfg(any(feature = "stripe", feature = "xendit"))]
pub(crate) fn same_secret(left: &str, right: &str) -> bool {
    use subtle::ConstantTimeEq;
    left.as_bytes().ct_eq(right.as_bytes()).into()
}
