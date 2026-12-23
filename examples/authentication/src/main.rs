//! A secured REST API: registration and login, rotating refresh tokens, roles and
//! permissions, API keys, CORS and rate limiting.
//!
//! ```bash
//! ADMIN_EMAIL=admin@example.com ADMIN_PASSWORD=change-me-please \
//!     cargo run -p authentication
//!
//! curl -X POST http://127.0.0.1:3000/auth/register -H 'content-type: application/json' \
//!      -d '{"email":"ana@example.com","password":"a-long-password"}'
//! curl -X POST http://127.0.0.1:3000/auth/login -H 'content-type: application/json' \
//!      -d '{"email":"ana@example.com","password":"a-long-password"}'
//! curl http://127.0.0.1:3000/api/me -H "authorization: Bearer $ACCESS_TOKEN"
//! curl -X POST http://127.0.0.1:3000/auth/refresh -H 'content-type: application/json' \
//!      -d "{\"refresh_token\":\"$REFRESH_TOKEN\"}"
//! ```
//!
//! | Route | Who may call it |
//! |---|---|
//! | `POST /auth/register`, `/auth/login`, `/auth/refresh`, `/auth/logout` | anyone, rate limited |
//! | `GET /api/me`, `GET /api/posts` | signed-in users |
//! | `POST /api/posts` | `posts:write` (editors and admins) |
//! | `DELETE /api/posts/:id` | the author, or `posts:delete` (admins) |
//! | `GET /api/admin/users`, `PUT /api/admin/users/:id/role` | the `admin` role |
//! | `GET /service/stats` | clients with the API key |

mod handlers;
mod store;

use std::time::Duration;

use rustgeek::auth::{
    ApiKeys, AuthSettings, Authenticate, Identity, PasswordHasher, Rbac, Require,
};
use rustgeek::config::{ConfigError, Secret};
use rustgeek::middleware::{Logger, RateLimit, RequestIdMiddleware, SecurityHeaders};
use rustgeek::prelude::*;
use rustgeek::settings::CorsSettings;

use crate::store::Store;

const MANIFEST_DIR: &str = env!("CARGO_MANIFEST_DIR");

/// The `[bootstrap]` section: accounts created at startup.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Bootstrap {
    admin_email: String,
    admin_password: Secret<String>,
    service_api_key: Secret<String>,
}

fn load_config() -> Result<Config, ConfigError> {
    Config::builder()
        .file(format!("{MANIFEST_DIR}/forge.toml"))
        .optional_file(format!("{MANIFEST_DIR}/forge.{{profile}}.toml"))
        .env_file(".env")
        .env_prefix("FORGE")
        .build()
}

fn roles() -> Rbac {
    Rbac::new()
        .role("viewer", ["posts:read"])
        .role("editor", ["posts:write"])
        .role("admin", ["posts:delete"])
        .inherits("editor", "viewer")
        .inherits("admin", "editor")
}

async fn app(config: Config) -> ForgeResult<ForgeApp> {
    let mut auth: AuthSettings = config.get_or_default("auth")?;
    if auth.secret.expose().is_empty() {
        tracing::warn!("auth.secret is not set; using a random secret for this run");
        auth.secret = Secret::new(ApiKeys::generate()?);
    }
    let cors: CorsSettings = config.get_or_default("cors")?;
    let bootstrap: Bootstrap = config.get_or_default("bootstrap")?;

    let tokens = auth.token_service()?;
    let passwords = PasswordHasher::new();
    let store = Store::default();

    if !bootstrap.admin_email.is_empty() {
        let hash = passwords
            .hash(bootstrap.admin_password.expose().as_str())
            .await?;
        store.create_user(&bootstrap.admin_email.to_lowercase(), hash, "admin");
    }
    let mut api_keys = ApiKeys::new();
    if !bootstrap.service_api_key.expose().is_empty() {
        api_keys = api_keys.key(
            bootstrap.service_api_key.expose(),
            Identity::new("reporting").role("service"),
        )?;
    }

    let mut app = ForgeApp::from_config(config)?;
    app.services()
        .instance(store)
        .instance(passwords)
        .instance(tokens.clone());

    app.middleware(RequestIdMiddleware::new())
        .middleware(Logger::new())
        .middleware(SecurityHeaders::new())
        .middleware(cors.build()?)
        .middleware(RateLimit::per_minute(300));

    app.get("/health", || async { "OK" });

    // Guessing passwords is slow: a few attempts, then one every few seconds.
    let attempts = RateLimit::new(10, Duration::from_secs(60));
    app.group("/auth", |auth| {
        auth.middleware(attempts);
        auth.post("/register", handlers::register);
        auth.post("/login", handlers::login);
        auth.post("/refresh", handlers::refresh);
        auth.post("/logout", handlers::logout);
    });

    app.group("/api", |api| {
        api.middleware(Authenticate::new(tokens).rbac(roles()));
        api.get("/me", handlers::me);
        api.get("/posts", handlers::list_posts)
            .middleware(Require::permission("posts:read"));
        api.post("/posts", handlers::create_post)
            .middleware(Require::permission("posts:write"));
        api.delete("/posts/:id", handlers::delete_post);
        api.group("/admin", |admin| {
            admin.middleware(Require::role("admin"));
            admin.get("/users", handlers::list_users);
            admin.put("/users/:id/role", handlers::change_role);
        });
    });

    app.group("/service", |service| {
        service.middleware(Authenticate::new(api_keys));
        service
            .get("/stats", handlers::stats)
            .middleware(Require::role("service"));
    });

    Ok(app)
}

#[tokio::main]
async fn main() -> ForgeResult<()> {
    let config = load_config()?;
    rustgeek::logging::init_from_config(&config)?;
    app(config).await?.run().await
}

#[cfg(test)]
mod tests {
    use rustgeek::config::Format;
    use rustgeek::serde_json::Value;
    use rustgeek::{HeaderValue, RemoteAddr, header};

    use super::*;

    const ADMIN: (&str, &str) = ("admin@example.com", "admin-password-123");
    const API_KEY: &str = "test-api-key-0123456789-abcdefghij";

    async fn service() -> ForgeService {
        let config = Config::builder()
            .source(Format::Toml, include_str!("../forge.toml"))
            .env_vars([
                ("ADMIN_EMAIL", ADMIN.0),
                ("ADMIN_PASSWORD", ADMIN.1),
                ("SERVICE_API_KEY", API_KEY),
            ])
            .build()
            .unwrap();
        app(config).await.unwrap().into_service()
    }

    struct Reply {
        status: StatusCode,
        headers: HeaderMap,
        body: Value,
    }

    /// Sends a request from `client`, the last byte of its IP address.
    async fn send_from(
        service: &ForgeService,
        client: u8,
        method: Method,
        uri: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> Reply {
        let mut request = Request::builder().method(method).uri(uri);
        if body.is_some() {
            request = request.header(header::CONTENT_TYPE, "application/json");
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let body = body.map_or_else(Body::empty, |body| Body::from(body.to_string()));
        let mut request = request.body(body).unwrap();
        request
            .extensions_mut()
            .insert(RemoteAddr(([10, 0, 0, client], 5000).into()));
        let response = service.handle(request).await;
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap();
        let body = rustgeek::serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Reply {
            status,
            headers,
            body,
        }
    }

    async fn call(
        service: &ForgeService,
        method: Method,
        uri: &str,
        token: &str,
        body: Option<Value>,
    ) -> Reply {
        let authorization = format!("Bearer {token}");
        let headers = [("authorization", authorization.as_str())];
        send_from(service, 1, method, uri, &headers, body).await
    }

    async fn post(service: &ForgeService, uri: &str, body: Value) -> Reply {
        send_from(service, 2, Method::POST, uri, &[], Some(body)).await
    }

    /// Returns the access and refresh tokens.
    async fn login(service: &ForgeService, email: &str, password: &str) -> (String, String) {
        let reply = post(
            service,
            "/auth/login",
            json!({ "email": email, "password": password }),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store");
        let token = |name: &str| reply.body[name].as_str().unwrap().to_owned();
        (token("access_token"), token("refresh_token"))
    }

    #[tokio::test]
    async fn protects_routes_by_role_and_permission() {
        let service = service().await;
        let credentials = json!({ "email": "Ana@example.com", "password": "ana-password-123" });
        let reply = post(&service, "/auth/register", credentials.clone()).await;
        assert_eq!(reply.status, StatusCode::CREATED);
        assert_eq!(reply.body["email"], "ana@example.com");
        assert!(reply.body.get("password_hash").is_none());
        let reply = post(&service, "/auth/register", credentials).await;
        assert_eq!(reply.status, StatusCode::CONFLICT);

        let reply = send_from(&service, 1, Method::GET, "/api/me", &[], None).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
        assert_eq!(reply.headers[header::WWW_AUTHENTICATE], "Bearer");

        let (ana, ana_refresh) = login(&service, "ana@example.com", "ana-password-123").await;
        let reply = call(&service, Method::GET, "/api/me", &ana, None).await;
        assert_eq!(reply.body["role"], "viewer");
        let reply = call(&service, Method::GET, "/api/posts", &ana, None).await;
        assert_eq!(reply.status, StatusCode::OK);
        let post_body = Some(json!({ "title": "Hello" }));
        let reply = call(
            &service,
            Method::POST,
            "/api/posts",
            &ana,
            post_body.clone(),
        )
        .await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN);
        let reply = call(&service, Method::GET, "/api/admin/users", &ana, None).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN);

        // Promoting Ana signs her out; her next login carries the new role.
        let (admin, _) = login(&service, ADMIN.0, ADMIN.1).await;
        let reply = call(
            &service,
            Method::PUT,
            "/api/admin/users/2/role",
            &admin,
            Some(json!({ "role": "editor" })),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK);
        let reply = call(&service, Method::GET, "/api/me", &ana, None).await;
        assert_eq!(reply.body["code"], "TOKEN_REVOKED");
        let reply = post(
            &service,
            "/auth/refresh",
            json!({ "refresh_token": ana_refresh }),
        )
        .await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);

        let (ana, _) = login(&service, "ana@example.com", "ana-password-123").await;
        let reply = call(
            &service,
            Method::POST,
            "/api/posts",
            &ana,
            post_body.clone(),
        )
        .await;
        assert_eq!(reply.status, StatusCode::CREATED);
        let reply = call(&service, Method::POST, "/api/posts", &admin, post_body).await;
        assert_eq!(reply.status, StatusCode::CREATED);
        // Editors delete their own posts only.
        let reply = call(&service, Method::DELETE, "/api/posts/2", &ana, None).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN);
        let reply = call(&service, Method::DELETE, "/api/posts/1", &admin, None).await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn rotates_and_revokes_refresh_tokens() {
        let service = service().await;
        let (_, first) = login(&service, ADMIN.0, ADMIN.1).await;

        let reply = post(&service, "/auth/refresh", json!({ "refresh_token": first })).await;
        assert_eq!(reply.status, StatusCode::OK);
        let access = reply.body["access_token"].as_str().unwrap().to_owned();
        let second = reply.body["refresh_token"].as_str().unwrap().to_owned();

        // Replaying the first token ends the whole session.
        let reply = post(&service, "/auth/refresh", json!({ "refresh_token": first })).await;
        assert_eq!(reply.body["code"], "TOKEN_REVOKED");
        let reply = post(
            &service,
            "/auth/refresh",
            json!({ "refresh_token": second }),
        )
        .await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
        let reply = call(&service, Method::GET, "/api/me", &access, None).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);

        let (access, refresh) = login(&service, ADMIN.0, ADMIN.1).await;
        let reply = post(
            &service,
            "/auth/logout",
            json!({ "refresh_token": refresh }),
        )
        .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
        let reply = call(&service, Method::GET, "/api/me", &access, None).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn limits_login_attempts_per_client() {
        let service = service().await;
        let guess = Some(json!({ "email": "nobody@example.com", "password": "wrong-password" }));

        for _ in 0..10 {
            let reply =
                send_from(&service, 7, Method::POST, "/auth/login", &[], guess.clone()).await;
            assert_eq!(reply.body["code"], "INVALID_CREDENTIALS");
        }
        let reply = send_from(&service, 7, Method::POST, "/auth/login", &[], guess.clone()).await;
        assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
        assert!(reply.headers.contains_key(header::RETRY_AFTER));

        let reply = send_from(&service, 8, Method::POST, "/auth/login", &[], guess).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn accepts_api_keys_and_answers_preflights() {
        let service = service().await;
        let stats = |key: &'static str| {
            let service = service.clone();
            async move {
                let headers = [("x-api-key", key)];
                send_from(&service, 1, Method::GET, "/service/stats", &headers, None).await
            }
        };
        let reply = stats(API_KEY).await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.body["client"], "reporting");
        assert_eq!(stats("wrong").await.body["code"], "INVALID_API_KEY");

        let preflight = [
            ("origin", "http://localhost:5173"),
            ("access-control-request-method", "POST"),
        ];
        let reply = send_from(&service, 1, Method::OPTIONS, "/api/posts", &preflight, None).await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
        assert_eq!(
            reply.headers[header::ACCESS_CONTROL_ALLOW_ORIGIN],
            HeaderValue::from_static("http://localhost:5173")
        );
    }
}
