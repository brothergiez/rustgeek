//! Authentication and authorization for ForgeApi.
//!
//! - [`Authenticate`]: middleware that identifies the caller as an [`Identity`].
//! - [`Require`]: route guards for roles, permissions and custom policies.
//! - [`Jwt`] and [`Claims`]: signed access tokens (HS256, RS256, EdDSA).
//! - [`PasswordHasher`]: Argon2id password hashing that does not block the
//!   async runtime.
//! - [`AuthError`]: authentication failures, mapped to HTTP errors without
//!   revealing why a credential was rejected.
//!
//! The cryptography comes from established libraries; this crate implements none
//! of its own.

mod authenticate;
mod error;
mod guard;
mod identity;
mod jwt;
mod password;
mod random;

pub use authenticate::{Authenticate, Authenticator};
pub use error::AuthError;
pub use guard::Require;
pub use identity::Identity;
pub use jwt::{Claims, Jwt};
pub use password::PasswordHasher;
