//! An in-memory CRUD REST API.
//!
//! ```bash
//! cargo run -p crud-api
//!
//! curl -X POST http://127.0.0.1:3000/users \
//!      -H 'content-type: application/json' \
//!      -d '{"name":"Ana","email":"ana@example.com"}'
//! curl http://127.0.0.1:3000/users?limit=10
//! curl http://127.0.0.1:3000/users/1
//! curl -X PATCH http://127.0.0.1:3000/users/1 \
//!      -H 'content-type: application/json' -d '{"name":"Ana Maria"}'
//! curl -X DELETE http://127.0.0.1:3000/users/1
//! ```

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{PoisonError, RwLock};

use forgeapi::prelude::*;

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

#[derive(Default)]
struct UserStore {
    next_id: AtomicU64,
    users: RwLock<BTreeMap<u64, User>>,
}

impl UserStore {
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
    let users = store
        .read()
        .values()
        .skip(params.offset.unwrap_or(0))
        .take(params.limit.unwrap_or(50).min(100))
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

fn app() -> ForgeApp {
    let mut app = ForgeApp::new();
    app.state(UserStore::default());

    app.get("/health", || async { "OK" });

    app.get("/users", list_users).name("users.index");
    app.post("/users", create_user).name("users.store");
    app.get("/users/:id<uint>", get_user).name("users.show");
    app.put("/users/:id<uint>", replace_user)
        .name("users.replace");
    app.patch("/users/:id<uint>", update_user)
        .name("users.update");
    app.delete("/users/:id<uint>", delete_user)
        .name("users.destroy");

    app
}

#[tokio::main]
async fn main() -> ForgeResult<()> {
    tracing_subscriber::fmt::init();

    let app = app();
    for route in app.routes() {
        println!(
            "{:<7} {:<20} {}",
            route.method().as_str(),
            route.pattern(),
            route.name().unwrap_or("")
        );
    }

    app.listen("127.0.0.1:3000").await
}
