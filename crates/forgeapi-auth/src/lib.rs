//! Authentication and authorization for ForgeApi.
//!
//! - [`PasswordHasher`]: Argon2id password hashing that does not block the
//!   async runtime.
//! - [`AuthError`]: authentication failures, mapped to HTTP errors without
//!   revealing why a credential was rejected.
//!
//! The cryptography comes from established libraries; this crate implements none
//! of its own.

mod error;
mod password;

pub use error::AuthError;
pub use password::PasswordHasher;
