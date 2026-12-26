# Authentication and security

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["auth"] }
rustgeek-auth = "=1.2.1"
```

Always serve a public API over HTTPS, either with the [`tls` feature](Deployment.md#tls)
or with a reverse proxy in front. The complete flow is in the
[`authentication`](../../examples/authentication) example.

Google and GitHub login is a separate `oauth` feature. It returns the provider
profile; the application still issues its own session. See [Adapters](Adapters.md#third-party-login).

## Passwords

```rust
use rustgeek::auth::PasswordHasher;

let passwords = PasswordHasher::new(); // Argon2id

let hash = passwords.hash(input.password).await?; // store this string

// Pass None when the account does not exist: it takes as long and returns false,
// so the response time does not reveal which accounts exist.
let valid = passwords
    .verify(input.password, user.as_ref().map(|user| user.password_hash.as_str()))
    .await?;
```

Hashing runs on blocking threads, at most one per CPU core at a time.
`needs_rehash` finds hashes to upgrade after you raise the cost.

## Access and refresh tokens

```toml
# geek.toml
[auth]
secret = "${JWT_SECRET}"   # at least 32 random bytes
issuer = "my-api"
access_ttl = 900           # seconds
refresh_ttl = 1209600      # seconds a session survives without use
session_ttl = 7776000      # seconds, the longest a session can live
```

```bash
# Generate a secret
openssl rand -base64 48
```

```rust
use rustgeek::auth::{AuthSettings, Claims};

let settings: AuthSettings = config.get_or_default("auth")?;
let tokens = settings.token_service()?;
app.state(tokens.clone());

// Login
let pair = tokens.issue(Claims::new(user.id.to_string()).role(&user.role)).await?;

// Refresh: the old refresh token stops working and the claims can be reloaded
let pair = tokens
    .refresh_with(&request.refresh_token, |claims| async move { load_claims(&claims.sub).await })
    .await?;

// Logout
tokens.revoke(&request.refresh_token).await?;
// Logout everywhere
tokens.revoke_subject(&user.id.to_string()).await?;
```

- Clients send the access token as `Authorization: Bearer <token>`.
- Refresh tokens are random and stored only as digests. Using a refresh token
  twice means it was copied, so the whole session is revoked.
- Access tokens of a revoked session are rejected immediately.
- Sessions live in memory by default and are lost on restart. Implement
  `TokenStore` to keep them in your database or Redis.

To verify tokens without sessions, for example service-to-service, use `Jwt`
directly with `Jwt::hs256`, `Jwt::rs256` or `Jwt::eddsa`. To accept tokens issued
by another service, use `rs256_verifier` or `eddsa_verifier`. Each `Jwt` accepts
exactly one algorithm.

## Guards and roles

`Authenticate` identifies the caller. Handlers receive the user as `Identity`.
`Require` protects routes.

```rust
use rustgeek::auth::{Authenticate, Identity, Rbac, Require};

let roles = Rbac::new()
    .role("viewer", ["posts:read"])
    .role("editor", ["posts:write"])
    .role("admin", ["posts:delete", "users:*"])
    .inherits("editor", "viewer")
    .inherits("admin", "editor");

app.group("/api", |api| {
    api.middleware(Authenticate::new(tokens.clone()).rbac(roles));

    api.get("/me", |user: Identity| async move { user.subject().to_owned() });
    api.post("/posts", create_post).middleware(Require::permission("posts:write"));

    api.group("/admin", |admin| {
        admin.middleware(Require::role("admin"));
        admin.get("/users", list_users);
    });
});
```

`Require` also offers `authenticated()`, `any_role`, `all_permissions` and
`policy(|user, request| …)`. `Authenticate::new(..).optional()` lets anonymous
requests through while still rejecting bad credentials; such handlers take
`Option<Identity>`.

Checks that depend on data belong in the handler:

```rust
async fn delete_post(user: Identity, Path(id): Path<u64>, Inject(posts): Inject<PostService>) -> GeekResult<StatusCode> {
    let post = posts.get(id).await?;
    if post.author_id != user.subject() {
        user.require_permission("posts:delete")?; // moderators may; others get 403
    }
    posts.delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}
```

`Authenticate` is middleware, so it must run before `Require` on the same
routes. Register it on the group, and the guards on the routes.

For other credentials, implement `Authenticator`.

## API keys

For machine clients, which send `x-api-key`:

```rust
use rustgeek::auth::{ApiKeys, Authenticate, Identity};

let key = ApiKeys::generate()?; // show it once, store only what ApiKeys keeps
let keys = ApiKeys::new().key(service_key, Identity::new("billing").role("service"))?;

let authenticate = Authenticate::new(keys);                    // keys only
let authenticate = Authenticate::new(tokens).or(keys);         // tokens or keys
```

Keys are stored only as digests and compared in constant time.

## Responses

| Situation | Response |
|---|---|
| No credentials | `401 UNAUTHORIZED`, with `www-authenticate` |
| Invalid, expired or revoked token | `401 INVALID_TOKEN`, `TOKEN_EXPIRED`, `TOKEN_REVOKED` |
| Unknown API key | `401 INVALID_API_KEY` |
| Missing role or permission | `403 FORBIDDEN` |
| Too many requests | `429 TOO_MANY_REQUESTS` |

## CORS

Browsers block a web page from calling another origin unless the API allows it.
No origin is allowed by default.

```rust
use rustgeek::middleware::Cors;

app.middleware(
    Cors::new()
        .allow_origin("https://app.example.com")
        .allow_credentials(true),
);
```

Or per environment:

```toml
[cors]
allowed_origins = ["https://app.example.com"]
exposed_headers = ["x-request-id", "retry-after"]
allow_credentials = true
```

```rust
use rustgeek::settings::CorsSettings;

let cors: CorsSettings = config.get_or_default("cors")?;
app.middleware(cors.build()?);
```

Register CORS as global middleware, because preflight `OPTIONS` requests match
no route of yours. Credentials can never be combined with `*`.

## Rate limiting

```rust
use std::time::Duration;
use rustgeek::middleware::RateLimit;

app.middleware(RateLimit::per_minute(300));

app.post("/auth/login", login) // slow down password guessing
    .middleware(RateLimit::new(10, Duration::from_secs(60)));
```

- Clients are identified by IP address; IPv6 clients by their `/64` network.
- Limited responses carry `retry-after` and `ratelimit-*` headers.
- Behind a reverse proxy every request seems to come from the proxy. Identify
  clients by a header that the proxy sets and overwrites:

  ```rust
  app.middleware(RateLimit::per_minute(300).key_by(|ctx| ctx.header("x-real-ip").map(str::to_owned)));
  ```

  Requests for which `key_by` returns `None` are not limited.
- Counters are kept per process. With several instances, each has its own limit.

## Cross-site requests

The built-in authenticators read headers that browsers do not send on their own
(`Authorization`, `x-api-key`), so a forged cross-site request carries no
identity. If your application authenticates browsers with cookies or client
certificates, add:

```rust
use rustgeek::middleware::CrossOriginProtection;

app.middleware(CrossOriginProtection::new().trust_origin("https://admin.example.com"));
```

It rejects state-changing requests and WebSocket handshakes from other sites.
Cookie sessions are available with the `session` feature. See [Sessions](Sessions.md).

## Security headers

`SecurityHeaders::new()` adds headers that stop browsers from misinterpreting
responses or framing them. Behind HTTPS, enable HSTS:

```rust
use std::time::Duration;
use rustgeek::middleware::SecurityHeaders;

app.middleware(SecurityHeaders::new().hsts(Duration::from_secs(365 * 24 * 60 * 60)));
```

## Checklist for production

- HTTPS everywhere; secrets only in environment variables.
- `JWT_SECRET` long, random and different per environment.
- Rate limits on login, registration and password reset.
- CORS limited to your front ends.
- `/metrics` and `/health*` blocked from the outside or protected.
- Errors are sanitized by default; keep internal details out of your own `4xx`
  messages too.

See also the [security policy](../../SECURITY.md).
