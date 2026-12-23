use forgeapi::prelude::*;

#[derive(Serialize, Deserialize)]
struct Item {
    id: u64,
    name: String,
    active: bool,
}

#[tokio::main]
async fn main() -> ForgeResult<()> {
    let mut app = ForgeApp::new();
    app.get("/plaintext", || async { "Hello, World!" });
    app.get("/json", || async {
        Json(forgeapi::serde_json::json!({ "message": "Hello, World!" }))
    });
    app.get("/users/:id", |Path(id): Path<u64>| async move { id.to_string() });
    app.post("/items", |Json(items): Json<Vec<Item>>| async move { Json(items) });
    app.listen("127.0.0.1:18080").await
}
