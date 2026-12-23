use axum::extract::Path;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Item {
    id: u64,
    name: String,
    active: bool,
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let app = Router::new()
        .route("/plaintext", get(|| async { "Hello, World!" }))
        .route(
            "/json",
            get(|| async { Json(serde_json::json!({ "message": "Hello, World!" })) }),
        )
        .route(
            "/users/{id}",
            get(|Path(id): Path<u64>| async move { id.to_string() }),
        )
        .route(
            "/items",
            post(|Json(items): Json<Vec<Item>>| async move { Json(items) }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:18081").await?;
    axum::serve(listener, app).await
}
