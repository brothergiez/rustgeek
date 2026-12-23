//! A layered REST API: repositories, services and controllers wired together by
//! dependency injection, with validated requests and centralized error handling.
//!
//! ```text
//! src/
//! ├── domain.rs      entities and domain errors
//! ├── repository.rs  data access contracts and in-memory implementations
//! ├── service.rs     business logic
//! ├── dto.rs         request payloads and validation rules
//! ├── controller.rs  HTTP layer
//! ├── settings.rs    typed configuration
//! └── main.rs        bootstrap
//! ```
//!
//! ```bash
//! cargo run -p layered-api
//!
//! curl -X POST http://127.0.0.1:3000/api/v1/authors \
//!      -H 'content-type: application/json' -H 'x-api-key: dev-secret' \
//!      -d '{"name":"Ursula K. Le Guin"}'
//! curl -X POST http://127.0.0.1:3000/api/v1/books \
//!      -H 'content-type: application/json' -H 'x-api-key: dev-secret' \
//!      -d '{"author_id":1,"title":"The Dispossessed","isbn":"9780061054884","year":1974,"tags":["sf"]}'
//! curl 'http://127.0.0.1:3000/api/v1/books?author_id=1&limit=10'
//! curl http://127.0.0.1:3000/api/v1/authors/1/books
//! curl -X PATCH http://127.0.0.1:3000/api/v1/books/1 -H 'x-api-key: dev-secret' \
//!      -H 'content-type: application/json' -d '{"tags":["sf","classic"]}'
//! curl -X DELETE http://127.0.0.1:3000/api/v1/books/1 -H 'x-api-key: dev-secret'
//! ```
//!
//! The API documentation is at <http://127.0.0.1:3000/docs>.

mod controller;
mod domain;
mod dto;
mod repository;
mod service;
mod settings;

use std::sync::Arc;

use forgeapi::config::ConfigError;
use forgeapi::middleware::{Logger, RequestIdMiddleware, SecurityHeaders};
use forgeapi::prelude::*;

use crate::controller::{AuthorController, BookController};
use crate::repository::{
    AuthorRepository, BookRepository, InMemoryAuthorRepository, InMemoryBookRepository,
};
use crate::service::{AuthorService, BookService, RequestClock};
use crate::settings::{ApiSettings, CatalogSettings, section};

const CONFIG_DIR: &str = env!("CARGO_MANIFEST_DIR");

fn load_config() -> Result<Config, ConfigError> {
    Config::builder()
        .file(format!("{CONFIG_DIR}/forge.toml"))
        .optional_file(format!("{CONFIG_DIR}/forge.{{profile}}.toml"))
        .env_file(".env")
        .env_prefix("FORGE")
        .require("api.key")
        .build()
}

/// Renders every error response in one consistent shape, with the request ID.
fn render_error(error: ErrorResponse) -> Response {
    let mut body = json!({
        "status": error.status().as_u16(),
        "code": error.code(),
        "message": error.message(),
        "path": error.path(),
    });
    if let Some(details) = error.details() {
        body["errors"] = details.clone();
    }
    if let Some(request_id) = error.request_id() {
        body["request_id"] = request_id.into();
    }
    error.render(Json(body))
}

fn app(config: Config) -> Result<ForgeApp, ConfigError> {
    let mut app = ForgeApp::from_config(config)?;

    app.services()
        // Data access: swap these for database-backed repositories.
        .instance_arc::<dyn AuthorRepository>(Arc::new(InMemoryAuthorRepository::default()))
        .instance_arc::<dyn BookRepository>(Arc::new(InMemoryBookRepository::default()))
        // Configuration sections, validated when the container is built.
        .try_register(Lifetime::Singleton, section::<CatalogSettings>("catalog"))
        .try_register(Lifetime::Singleton, section::<ApiSettings>("api"))
        // Business logic.
        .scoped(|()| Arc::new(RequestClock::new()))
        .add::<AuthorService>(Lifetime::Singleton)
        .add::<BookService>(Lifetime::Scoped);

    app.middleware(RequestIdMiddleware::new())
        .middleware(Logger::new().skip_path("/health"))
        .middleware(SecurityHeaders::new());
    app.error_handler(render_error);

    // Swagger UI at /docs, the document at /openapi.json.
    app.openapi(
        OpenApi::new("Library Catalog", env!("CARGO_PKG_VERSION"))
            .description("Authors and their books.")
            .api_key("x-api-key"),
    );

    app.get("/health", || async { "OK" });
    app.controller::<AuthorController>()
        .controller::<BookController>();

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

#[cfg(test)]
mod tests {
    use forgeapi::config::Format;
    use forgeapi::serde_json::Value;
    use forgeapi::testing::TestClient;

    use super::*;

    const KEY: &str = "test-key";

    fn client() -> TestClient {
        let config = Config::builder()
            .source(Format::Toml, include_str!("../forge.toml"))
            .env_vars([("API_KEY", KEY)])
            .build()
            .unwrap();
        app(config).unwrap().into_test_client()
    }

    async fn send(
        client: &TestClient,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = client.request(method, uri);
        if let Some(body) = body {
            request = request.header("x-api-key", KEY).json(&body);
        }
        let response = request.send().await;
        let json = forgeapi::serde_json::from_slice(response.bytes()).unwrap_or(Value::Null);
        (response.status(), json)
    }

    async fn seed(client: &TestClient) {
        let author = json!({ "name": "Ursula K. Le Guin" });
        let (status, _) = send(client, Method::POST, "/api/v1/authors", Some(author)).await;
        assert_eq!(status, StatusCode::CREATED);

        let book = json!({
            "author_id": 1,
            "title": "The Dispossessed",
            "isbn": "9780061054884",
            "year": 1974,
            "tags": ["sf"],
        });
        let (status, _) = send(client, Method::POST, "/api/v1/books", Some(book)).await;
        assert_eq!(status, StatusCode::CREATED);
    }

    #[tokio::test]
    async fn manages_books_through_the_layers() {
        let client = client();
        seed(&client).await;

        let (status, book) = send(&client, Method::GET, "/api/v1/books/1", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(book["title"], "The Dispossessed");
        assert_eq!(book["created_at"], book["updated_at"]);

        let patch = json!({ "tags": ["sf", "classic"] });
        let (status, book) = send(&client, Method::PATCH, "/api/v1/books/1", Some(patch)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(book["tags"], json!(["sf", "classic"]));
        assert_eq!(book["year"], 1974);

        let (status, books) = send(&client, Method::GET, "/api/v1/authors/1/books", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(books.as_array().unwrap().len(), 1);

        let (status, books) = send(&client, Method::GET, "/api/v1/books?author_id=2", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(books, json!([]));
    }

    #[tokio::test]
    async fn validates_requests() {
        let client = client();
        let book = json!({
            "author_id": 1,
            "title": " ",
            "isbn": "12-34",
            "year": 3000,
            "tags": ["", "ok"],
        });
        let (status, body) = send(&client, Method::POST, "/api/v1/books", Some(book)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["code"], "VALIDATION_ERROR");
        assert_eq!(
            body["errors"],
            json!({
                "isbn": ["Must be a 13-digit ISBN"],
                "tags[0]": ["This field is required"],
                "title": ["This field is required"],
                "year": ["Must be at most 2100"],
            })
        );
        assert!(body["request_id"].is_string());

        let (status, body) = send(&client, Method::GET, "/api/v1/books?limit=0", None).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(body["errors"]["limit"].is_array());
    }

    #[tokio::test]
    async fn maps_domain_errors() {
        let client = client();

        let book =
            json!({ "author_id": 9, "title": "Orphan", "isbn": "9780000000001", "year": 2000 });
        let (status, body) = send(&client, Method::POST, "/api/v1/books", Some(book)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            body["errors"]["author_id"],
            json!(["Author 9 does not exist"])
        );

        seed(&client).await;
        let duplicate =
            json!({ "author_id": 1, "title": "Copy", "isbn": "9780061054884", "year": 1974 });
        let (status, body) = send(&client, Method::POST, "/api/v1/books", Some(duplicate)).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code"], "CONFLICT");

        let (status, body) = send(&client, Method::GET, "/api/v1/authors/7", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["message"], "Author 7 not found");
        assert_eq!(body["path"], "/api/v1/authors/7");
    }

    #[tokio::test]
    async fn requires_an_api_key_for_writes() {
        let client = client();
        let response = client.delete("/api/v1/books/1").send().await;
        response.assert_status(401);
        assert_eq!(response.header("cache-control"), Some("no-store"));
    }

    #[tokio::test]
    async fn documents_the_api() {
        let response = client().get("/openapi.json").send().await;
        let document: Value = response.assert_status(200).json();
        let book = &document["paths"]["/api/v1/books/{id}"];
        assert_eq!(book["patch"]["summary"], "Change a book.");
        assert_eq!(book["delete"]["security"], json!([{ "apiKeyAuth": [] }]));
        assert_eq!(
            document["components"]["schemas"]["CreateAuthor"]["required"],
            json!(["name"])
        );
    }
}
