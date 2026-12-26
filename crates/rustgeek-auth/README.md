# rustgeek-auth

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["auth"] }
rustgeek-auth = "=1.2.1"
```

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

Authentication and authorization for the
[RustGeek](https://github.com/brothergiez/rustgeek) framework.

- `Authenticate`: middleware for bearer tokens and custom `Authenticator`s,
  attaching an `Identity` that handlers take as an argument.
- `Require`: guards for roles, permissions (with wildcards) and policies.
- `Rbac`: role to permission mapping with inheritance.
- `TokenService`: login sessions with rotating refresh tokens, reuse detection,
  immediate revocation and a pluggable `TokenStore`.
- `ApiKeys`: `x-api-key` authentication with constant-time comparison.
- `Jwt` and `Claims`: access tokens signed with HS256, RS256 or EdDSA, one
  algorithm per key, with expiry, issuer and audience checks.
- `PasswordHasher`: Argon2id password hashing with OWASP parameters, run off the
  async runtime, with constant-effort checks for unknown accounts.
- `AuthError`: failures mapped to `401`, `403` and sanitized `500` responses.

Applications should enable the `auth` feature of the
[`rustgeek`](../rustgeek) facade instead of depending on this crate directly.
