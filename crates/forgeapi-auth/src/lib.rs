//! Authentication and authorization for ForgeApi.
//!
//! - [`Authenticate`]: middleware that identifies the caller as an [`Identity`].
//! - [`Require`]: route guards for roles, permissions and custom policies.
//! - [`Rbac`]: role to permission mapping with inheritance.
//! - [`TokenService`]: sessions with rotating, revocable refresh tokens.
//! - [`ApiKeys`]: API key authentication for machine clients.
//! - [`Jwt`] and [`Claims`]: signed access tokens (HS256, RS256, EdDSA).
//! - [`PasswordHasher`]: Argon2id password hashing that does not block the
//!   async runtime.
//! - [`AuthError`]: authentication failures, mapped to HTTP errors without
//!   revealing why a credential was rejected.
//!
//! The cryptography comes from established libraries; this crate implements none
//! of its own.

mod api_key;
mod authenticate;
mod error;
mod guard;
mod identity;
mod jwt;
mod password;
mod random;
mod rbac;
mod store;
mod tokens;

pub use api_key::ApiKeys;
pub use authenticate::{Authenticate, Authenticator};
pub use error::AuthError;
pub use guard::Require;
pub use identity::Identity;
pub use jwt::{Claims, Jwt};
pub use password::PasswordHasher;
pub use rbac::Rbac;
pub use store::{MemoryTokenStore, StoredToken, TokenStore};
pub use tokens::{TokenPair, TokenService};
