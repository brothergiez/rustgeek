//! Authentication and authorization for ForgeApi.
//!
//! - [`Jwt`] and [`Claims`]: signed access tokens (HS256, RS256, EdDSA).
//! - [`PasswordHasher`]: Argon2id password hashing that does not block the
//!   async runtime.
//! - [`AuthError`]: authentication failures, mapped to HTTP errors without
//!   revealing why a credential was rejected.
//!
//! The cryptography comes from established libraries; this crate implements none
//! of its own.

mod error;
mod jwt;
mod password;
mod random;

pub use error::AuthError;
pub use jwt::{Claims, Jwt};
pub use password::PasswordHasher;
