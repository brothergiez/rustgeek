//! An in-memory CRUD REST API with middleware and configuration.
//!
//! ```bash
//! cargo run -p crud-api
//!
//! curl http://127.0.0.1:3000/health
//! curl -X POST http://127.0.0.1:3000/api/v1/users \
//!      -H 'content-type: application/json' -H 'x-api-key: dev-secret' \
//!      -d '{"name":"Ana","email":"ana@example.com"}'
//! curl 'http://127.0.0.1:3000/api/v1/users?limit=10'
//! curl http://127.0.0.1:3000/api/v1/users/1
//! curl -X PATCH http://127.0.0.1:3000/api/v1/users/1 -H 'x-api-key: dev-secret' \
//!      -H 'content-type: application/json' -d '{"name":"Ana Maria"}'
//! curl -X DELETE http://127.0.0.1:3000/api/v1/users/1 -H 'x-api-key: dev-secret'
//!
//! # Override any setting from the environment:
//! FORGE_SERVER__PORT=8080 API_KEY=s3cret cargo run -p crud-api
//! ```

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{PoisonError, RwLock};
use std::time::Instant;

use forgeapi::HeaderValue;
use forgeapi::config::ConfigError;
use forgeapi::middleware::{Logger, RequestIdMiddleware, SecurityHeaders};
use forgeapi::prelude::*;

const CONFIG_DIR: &str = env!("CARGO_MANIFEST_DIR");

#[derive(Debug, Clone, Serialize)]
struct User {
    id: u64,
    name: String,
    email: String,
}

#[derive(Debug, Deserialize)]
struct CreateUser {
    name: String,
    email: String,
}

#[derive(Debug, Deserialize)]
struct UpdateUser {
    name: Option<String>,
    email: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ListParams {
    offset: Option<usize>,
    limit: Option<usize>,
}

/// The `[users]` configuration section.
#[derive(Debug, Deserialize)]
struct UsersSettings {
    default_page_size: usize,
    max_page_size: usize,
}

/// The `[api]` configuration section.
#[derive(Debug, Deserialize)]
struct ApiSettings {
    key: Secret<String>,
}

struct UserStore {
    settings: UsersSettings,
    next_id: AtomicU64,
    users: RwLock<BTreeMap<u64, User>>,
}

impl UserStore {
    fn new(settings: UsersSettings) -> Self {
        Self {
            settings,
            next_id: AtomicU64::new(0),
            users: RwLock::default(),
        }
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, BTreeMap<u64, User>> {
        self.users.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, BTreeMap<u64, User>> {
        self.users.write().unwrap_or_else(PoisonError::into_inner)
    }
}

fn validate(name: &str, email: &str) -> ForgeResult<()> {
    let mut errors = BTreeMap::new();
    if name.trim().len() < 3 {
        errors.insert("name", vec!["Must contain at least 3 characters"]);
    }
    if !email.contains('@') {
        errors.insert("email", vec!["Invalid email format"]);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(ForgeError::validation("Request validation failed").with_details(errors))
    }
}

fn user_not_found(id: u64) -> ForgeError {
    ForgeError::not_found(format!("User {id} not found"))
}

async fn list_users(
    State(store): State<UserStore>,
    Query(params): Query<ListParams>,
) -> Json<Vec<User>> {
    let settings = &store.settings;
    let limit = params
        .limit
        .unwrap_or(settings.default_page_size)
        .min(settings.max_page_size);
    let users = store
        .read()
        .values()
        .skip(params.offset.unwrap_or(0))
        .take(limit)
        .cloned()
        .collect();
    Json(users)
}

async fn get_user(State(store): State<UserStore>, Path(id): Path<u64>) -> ForgeResult<Json<User>> {
    store
        .read()
        .get(&id)
        .cloned()
        .map(Json)
        .ok_or_else(|| user_not_found(id))
}

async fn create_user(
    State(store): State<UserStore>,
    request_id: RequestId,
    Json(input): Json<CreateUser>,
) -> ForgeResult<(StatusCode, Json<User>)> {
    validate(&input.name, &input.email)?;

    let id = store.next_id.fetch_add(1, Ordering::Relaxed) + 1;
    let user = User {
        id,
        name: input.name,
        email: input.email,
    };
    store.write().insert(id, user.clone());
    tracing::debug!(user_id = id, %request_id, "user created");
    Ok((StatusCode::CREATED, Json(user)))
}

async fn replace_user(
    State(store): State<UserStore>,
    Path(id): Path<u64>,
    Json(input): Json<CreateUser>,
) -> ForgeResult<Json<User>> {
    validate(&input.name, &input.email)?;

    let mut users = store.write();
    let user = users.get_mut(&id).ok_or_else(|| user_not_found(id))?;
    user.name = input.name;
    user.email = input.email;
    Ok(Json(user.clone()))
}

async fn update_user(
    State(store): State<UserStore>,
    Path(id): Path<u64>,
    Json(input): Json<UpdateUser>,
) -> ForgeResult<Json<User>> {
    let mut users = store.write();
    let user = users.get_mut(&id).ok_or_else(|| user_not_found(id))?;

    let name = input.name.unwrap_or_else(|| user.name.clone());
    let email = input.email.unwrap_or_else(|| user.email.clone());
    validate(&name, &email)?;

    user.name = name;
    user.email = email;
    Ok(Json(user.clone()))
}

async fn delete_user(
    State(store): State<UserStore>,
    Path(id): Path<u64>,
) -> ForgeResult<StatusCode> {
    store
        .write()
        .remove(&id)
        .map(|_| StatusCode::NO_CONTENT)
        .ok_or_else(|| user_not_found(id))
}

/// Compares two byte strings in time that depends only on their lengths.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Rejects requests without a valid `x-api-key` header.
fn require_api_key(key: Secret<String>) -> impl Middleware {
    let key = Arc::new(key);
    from_fn(move |ctx: RequestContext, next: Next| {
        let key = Arc::clone(&key);
        async move {
            let provided = ctx.header("x-api-key").unwrap_or_default();
            if !constant_time_eq(provided.as_bytes(), key.expose().as_bytes()) {
                return ForgeError::unauthorized("Missing or invalid API key").into_response();
            }
            next.run(ctx).await
        }
    })
}

/// Adds an `x-response-time` header with the handling time in milliseconds.
fn response_time() -> impl Middleware {
    from_fn(|ctx: RequestContext, next: Next| async move {
        let started = Instant::now();
        let mut response = next.run(ctx).await;
        let elapsed = format!("{:.3}ms", started.elapsed().as_secs_f64() * 1000.0);
        if let Ok(value) = HeaderValue::from_str(&elapsed) {
            response.headers_mut().insert("x-response-time", value);
        }
        response
    })
}

fn load_config() -> Result<Config, ConfigError> {
    Config::builder()
        .file(format!("{CONFIG_DIR}/forge.toml"))
        .optional_file(format!("{CONFIG_DIR}/forge.{{profile}}.toml"))
        .env_file(".env")
        .env_prefix("FORGE")
        .require("api.key")
        .validate(|config| {
            let settings: UsersSettings = config.get("users")?;
            if settings.default_page_size > settings.max_page_size {
                return Err(ConfigError::validation(
                    "users.default_page_size must not exceed users.max_page_size",
                ));
            }
            Ok(())
        })
        .build()
}

fn app(config: Config) -> Result<ForgeApp, ConfigError> {
    let users: UsersSettings = config.get("users")?;
    let api: ApiSettings = config.get("api")?;

    let mut app = ForgeApp::from_config(config)?;
    app.state(UserStore::new(users));

    app.middleware(RequestIdMiddleware::new())
        .middleware(Logger::new().skip_path("/health"))
        .middleware(SecurityHeaders::new())
        .middleware(response_time());

    app.get("/health", || async { "OK" });

    app.group("/api/v1/users", |users| {
        users.get("/", list_users).name("users.index");
        users.get("/:id<uint>", get_user).name("users.show");

        users.group("", |writes| {
            writes.middleware(require_api_key(api.key));
            writes.post("/", create_user).name("users.store");
            writes.put("/:id<uint>", replace_user).name("users.replace");
            writes.patch("/:id<uint>", update_user).name("users.update");
            writes
                .delete("/:id<uint>", delete_user)
                .name("users.destroy");
        });
    });

    Ok(app)
}

#[tokio::main]
async fn main() -> ForgeResult<()> {
    let config = load_config()?;
    forgeapi::logging::init_from_config(&config)?;
    tracing::info!(profile = config.profile(), config = ?config, "configuration loaded");

    let app = app(config)?;
    for route in app.routes() {
        tracing::debug!(
            method = route.method().as_str(),
            pattern = route.pattern(),
            name = route.name().unwrap_or("-"),
            "route registered"
        );
    }

    app.run().await
}
