# forgeapi-auth

Authentication and authorization for the
[ForgeApi](https://github.com/brothergiez/forge-api) framework.

- `PasswordHasher`: Argon2id password hashing with OWASP parameters, run off the
  async runtime, with constant-effort checks for unknown accounts.
- `AuthError`: failures mapped to `401`, `403` and sanitized `500` responses.

Applications should enable the `auth` feature of the
[`forgeapi`](../forgeapi) facade instead of depending on this crate directly.
