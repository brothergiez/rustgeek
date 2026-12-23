use actix_web::{App, HttpServer, web};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Item {
    id: u64,
    name: String,
    active: bool,
}

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    HttpServer::new(|| {
        App::new()
            .route("/plaintext", web::get().to(|| async { "Hello, World!" }))
            .route(
                "/json",
                web::get().to(|| async {
                    web::Json(serde_json::json!({ "message": "Hello, World!" }))
                }),
            )
            .route(
                "/users/{id}",
                web::get().to(|id: web::Path<u64>| async move { id.to_string() }),
            )
            .route(
                "/items",
                web::post().to(|items: web::Json<Vec<Item>>| async move { items }),
            )
    })
    .bind("127.0.0.1:18082")?
    .run()
    .await
}
