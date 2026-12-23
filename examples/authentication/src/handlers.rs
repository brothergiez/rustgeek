//! Request payloads and handlers.

use forgeapi::auth::{AuthError, Identity, PasswordHasher, TokenPair, TokenService};
use forgeapi::prelude::*;
use forgeapi::{HeaderValue, header};

use crate::store::{Post, Store, User};

/// The roles an administrator can assign.
const ROLES: [&str; 3] = ["viewer", "editor", "admin"];

#[derive(Debug, Deserialize)]
pub struct Credentials {
    pub email: String,
    pub password: String,
}

impl Validate for Credentials {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut v = Validator::new();
        v.field("email", &self.email).required().email();
        v.field("password", &self.password)
            .required()
            .length(12, 128);
        v.finish()
    }
}

#[derive(Debug, Deserialize)]
pub struct RefreshRequest {
    pub refresh_token: String,
}

#[derive(Debug, Deserialize)]
pub struct RoleRequest {
    pub role: String,
}

impl Validate for RoleRequest {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut v = Validator::new();
        v.field("role", &self.role).required().one_of(&ROLES);
        v.finish()
    }
}

#[derive(Debug, Deserialize)]
pub struct CreatePost {
    pub title: String,
}

impl Validate for CreatePost {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut v = Validator::new();
        v.field("title", &self.title).required().max_length(200);
        v.finish()
    }
}

/// Token responses must never be cached.
fn tokens_response(pair: TokenPair) -> (HeaderMap, Json<TokenPair>) {
    let mut headers = HeaderMap::new();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    (headers, Json(pair))
}

pub async fn register(
    Inject(store): Inject<Store>,
    Inject(passwords): Inject<PasswordHasher>,
    Valid(Json(input)): Valid<Json<Credentials>>,
) -> ForgeResult<(StatusCode, Json<User>)> {
    let hash = passwords.hash(input.password).await?;
    let user = store
        .create_user(&input.email.to_lowercase(), hash, "viewer")
        .ok_or_else(|| ForgeError::conflict("This email is already registered"))?;
    Ok((StatusCode::CREATED, Json(user)))
}

pub async fn login(
    Inject(store): Inject<Store>,
    Inject(passwords): Inject<PasswordHasher>,
    Inject(tokens): Inject<TokenService>,
    Json(input): Json<Credentials>,
) -> ForgeResult<(HeaderMap, Json<TokenPair>)> {
    let user = store.user_by_email(&input.email.to_lowercase());
    let hash = user.as_ref().map(|user| user.password_hash.as_str());
    // Unknown emails take as long as wrong passwords and answer the same.
    let valid = passwords.verify(input.password, hash).await?;
    // Verifying takes a while, so the role is read again: it may have changed.
    let user = user
        .filter(|_| valid)
        .and_then(|user| store.user(&user.id.to_string()));
    let Some(user) = user else {
        return Err(
            ForgeError::unauthorized("Invalid email or password").with_code("INVALID_CREDENTIALS")
        );
    };
    Ok(tokens_response(tokens.issue(user.claims()).await?))
}

pub async fn refresh(
    Inject(store): Inject<Store>,
    Inject(tokens): Inject<TokenService>,
    Json(input): Json<RefreshRequest>,
) -> ForgeResult<(HeaderMap, Json<TokenPair>)> {
    let pair = tokens
        .refresh_with(&input.refresh_token, |claims| async move {
            // Pick up role changes made since the last token was issued.
            let user = store.user(&claims.sub).ok_or(AuthError::RevokedToken)?;
            Ok(user.claims())
        })
        .await?;
    Ok(tokens_response(pair))
}

pub async fn logout(
    Inject(tokens): Inject<TokenService>,
    Json(input): Json<RefreshRequest>,
) -> ForgeResult<StatusCode> {
    tokens.revoke(&input.refresh_token).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn me(user: Identity, Inject(store): Inject<Store>) -> ForgeResult<Json<User>> {
    store
        .user(user.subject())
        .map(Json)
        .ok_or_else(|| ForgeError::not_found("User not found"))
}

pub async fn list_posts(Inject(store): Inject<Store>) -> Json<Vec<Post>> {
    Json(store.posts())
}

pub async fn create_post(
    user: Identity,
    Inject(store): Inject<Store>,
    Valid(Json(input)): Valid<Json<CreatePost>>,
) -> (StatusCode, Json<Post>) {
    let post = store.create_post(user.subject(), &input.title);
    (StatusCode::CREATED, Json(post))
}

/// Authors may delete their own posts; `posts:delete` allows deleting any.
pub async fn delete_post(
    user: Identity,
    Path(id): Path<u64>,
    Inject(store): Inject<Store>,
) -> ForgeResult<StatusCode> {
    let post = store
        .post(id)
        .ok_or_else(|| ForgeError::not_found("Post not found"))?;
    if post.author_id != user.subject() {
        user.require_permission("posts:delete")?;
    }
    store.delete_post(id);
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_users(Inject(store): Inject<Store>) -> Json<Vec<User>> {
    Json(store.users())
}

/// Changing a role signs the user out, so old tokens cannot keep the old role.
pub async fn change_role(
    Path(id): Path<String>,
    Inject(store): Inject<Store>,
    Inject(tokens): Inject<TokenService>,
    Valid(Json(input)): Valid<Json<RoleRequest>>,
) -> ForgeResult<Json<User>> {
    let user = store
        .set_role(&id, &input.role)
        .ok_or_else(|| ForgeError::not_found("User not found"))?;
    tokens.revoke_subject(&id).await?;
    Ok(Json(user))
}

/// For machine clients authenticated by API key.
pub async fn stats(
    client: Identity,
    Inject(store): Inject<Store>,
) -> Json<forgeapi::serde_json::Value> {
    Json(json!({
        "client": client.subject(),
        "users": store.users().len(),
        "posts": store.posts().len(),
    }))
}
