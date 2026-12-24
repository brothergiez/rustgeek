//! Payments.
//!
//! Enable `stripe` or `xendit`. Each client creates a charge and checks the
//! provider callback.

#[cfg(feature = "stripe")]
pub use rustgeek_pay::Stripe;
#[cfg(feature = "xendit")]
pub use rustgeek_pay::Xendit;
pub use rustgeek_pay::{PayError, Payment};
