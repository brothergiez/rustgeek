//! The ForgeApi v0.1.0 milestone example.
//!
//! ```bash
//! cargo run -p hello-world
//! curl http://127.0.0.1:3000/health
//! curl http://127.0.0.1:3000/hello/sugianto
//! ```

use rustgeek::prelude::*;

#[derive(Serialize)]
struct HelloResponse {
    message: String,
}

async fn health() -> &'static str {
    "ForgeApi is running"
}

async fn hello(Path(name): Path<String>) -> GeekResult<Json<HelloResponse>> {
    Ok(Json(HelloResponse {
        message: format!("Hello, {}!", name),
    }))
}

#[tokio::main]
async fn main() -> GeekResult<()> {
    tracing_subscriber::fmt::init();

    let mut app = GeekApp::new();

    app.get("/health", health);
    app.get("/hello/:name", hello);

    app.listen("127.0.0.1:3000").await?;

    Ok(())
}
