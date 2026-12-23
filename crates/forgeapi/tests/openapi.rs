#![cfg(all(
    feature = "openapi",
    feature = "macros",
    feature = "testing",
    feature = "auth"
))]
#![allow(missing_docs, dead_code)]

use std::collections::HashMap;

use forgeapi::auth::{Authenticate, Jwt, Require};
use forgeapi::middleware::SecurityHeaders;
use forgeapi::openapi::{OpenApi, OperationDoc};
use forgeapi::prelude::*;
use forgeapi::serde_json::{Value, json};

#[derive(Serialize, Deserialize, ApiSchema)]
#[serde(rename_all = "lowercase")]
enum Format {
    Paperback,
    Hardcover,
}

#[derive(Serialize, ApiSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Availability {
    InStock { copies: u32 },
    OutOfPrint,
}

/// A book in the catalog.
#[derive(Serialize, ApiSchema)]
struct Book {
    /// Assigned by the server.
    #[serde(skip_deserializing)]
    id: u64,
    title: String,
    format: Format,
    availability: Availability,
    #[serde(skip)]
    internal: String,
    #[schema(with = String, format = "date-time")]
    created_at: std::time::SystemTime,
    related: Vec<Book>,
    extra: HashMap<String, u8>,
}

#[derive(Deserialize, Validate, ApiSchema)]
#[serde(rename_all = "camelCase")]
struct NewBook {
    #[validate(required, length(max = 200))]
    title: String,
    #[validate(range(min = 1450, max = 2100))]
    publication_year: u16,
    #[validate(email)]
    contact: Option<String>,
    #[validate(length(max = 5), each(length(max = 20)))]
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Deserialize, ApiSchema)]
struct Page {
    page: Option<u32>,
    limit: u32,
}

#[controller("/api/v1/books", tag = "Catalog")]
struct Books;

#[routes]
impl Books {
    /// List books.
    ///
    /// Newest first.
    #[get]
    async fn index(&self, Query(_page): Query<Page>) -> Json<Vec<Book>> {
        Json(Vec::new())
    }

    #[get("/:id<uint>", name = "books.show", errors(404 = "No such book"))]
    async fn show(&self, Path(_id): Path<u64>) -> ForgeResult<Json<Book>> {
        Err(ForgeError::not_found("No such book"))
    }

    /// Add a book.
    #[post(status = 201, middleware = Require::role("editor"))]
    async fn store(
        &self,
        Valid(Json(_input)): Valid<Json<NewBook>>,
    ) -> ForgeResult<(StatusCode, Json<Book>)> {
        Err(ForgeError::forbidden("read only"))
    }

    #[delete("/:id<uint>", status = 204, secured, deprecated, tag = "Admin")]
    async fn destroy(&self) -> StatusCode {
        StatusCode::NO_CONTENT
    }

    #[get("/internal", hidden)]
    async fn internal(&self) -> impl IntoResponse {
        "hidden"
    }
}

async fn author(Path(name): Path<String>) -> String {
    name
}

fn app() -> ForgeApp {
    let jwt = Jwt::hs256("a-secret-of-at-least-32-bytes-long!").unwrap();
    let mut app = ForgeApp::new();
    app.openapi(
        OpenApi::new("Books", "2.0.0")
            .description("A catalog.")
            .server("http://localhost:3000")
            .bearer_auth(),
    );
    app.middleware(SecurityHeaders::new());
    app.controller::<Books>();
    app.get("/authors/:name", author)
        .doc(OperationDoc::new().summary("An author").output::<String>());
    app.group("/me", |me| {
        me.middleware(Authenticate::new(jwt));
        me.get("/", || async { "me" });
    });
    app.get("/health", || async { "OK" });
    app
}

#[test]
fn documents_routes_from_their_types() {
    let document = app().openapi_document();

    assert_eq!(document["openapi"], "3.1.0");
    assert_eq!(document["info"]["title"], "Books");
    assert_eq!(document["servers"][0]["url"], "http://localhost:3000");
    let paths = document["paths"].as_object().unwrap();
    assert_eq!(
        paths.keys().collect::<Vec<_>>(),
        [
            "/api/v1/books",
            "/api/v1/books/{id}",
            "/authors/{name}",
            "/health",
            "/me"
        ]
    );

    let index = &paths["/api/v1/books"]["get"];
    assert_eq!(index["summary"], "List books.");
    assert_eq!(index["description"], "Newest first.");
    assert_eq!(index["tags"], json!(["Catalog"]));
    assert_eq!(index["operationId"], "getApiV1Books");
    // Their order depends on how `serde_json` is built.
    let parameter = |name: &str| {
        let parameters = index["parameters"].as_array().unwrap();
        parameters.iter().find(|p| p["name"] == name).unwrap()
    };
    assert_eq!(
        *parameter("limit"),
        json!({ "name": "limit", "in": "query", "required": true,
                "schema": { "type": "integer", "format": "int32", "minimum": 0 } })
    );
    assert_eq!(parameter("page")["required"], false);
    assert_eq!(
        index["responses"]["200"]["content"]["application/json"]["schema"],
        json!({ "type": "array", "items": { "$ref": "#/components/schemas/Book" } })
    );
    assert!(index.get("security").is_none());

    let show = &paths["/api/v1/books/{id}"]["get"];
    assert_eq!(show["operationId"], "books.show");
    assert_eq!(show["parameters"][0]["schema"]["type"], "integer");
    assert_eq!(show["responses"]["404"]["description"], "No such book");

    let store = &paths["/api/v1/books"]["post"];
    assert_eq!(store["summary"], "Add a book.");
    assert_eq!(
        store["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/NewBook"
    );
    assert_eq!(store["security"], json!([{ "bearerAuth": [] }]));
    let mut statuses: Vec<_> = store["responses"].as_object().unwrap().keys().collect();
    statuses.sort();
    assert_eq!(statuses, ["201", "401", "403", "422"]);

    let destroy = &paths["/api/v1/books/{id}"]["delete"];
    assert_eq!(destroy["deprecated"], true);
    assert_eq!(destroy["tags"], json!(["Admin"]));
    assert!(destroy["responses"]["204"].get("content").is_none());
    assert!(destroy.get("security").is_some());

    assert_eq!(paths["/authors/{name}"]["get"]["summary"], "An author");
    assert!(paths["/me"]["get"].get("security").is_some());
    assert!(paths["/health"]["get"].get("security").is_none());

    assert_eq!(
        document["components"]["securitySchemes"]["bearerAuth"]["scheme"],
        "bearer"
    );
}

#[test]
fn derives_schemas() {
    let document = app().openapi_document();
    let schemas = &document["components"]["schemas"];

    let book = &schemas["Book"];
    assert_eq!(book["description"], "A book in the catalog.");
    assert_eq!(
        book["properties"]["id"],
        json!({ "type": "integer", "format": "int64", "minimum": 0,
                "readOnly": true, "description": "Assigned by the server." })
    );
    assert_eq!(
        book["properties"]["created_at"],
        json!({ "type": "string", "format": "date-time" })
    );
    assert!(book["properties"].get("internal").is_none());
    assert_eq!(
        book["properties"]["related"]["items"]["$ref"],
        "#/components/schemas/Book"
    );
    assert_eq!(
        schemas["Format"],
        json!({ "type": "string", "enum": ["paperback", "hardcover"] })
    );
    assert_eq!(
        schemas["Availability"]["oneOf"][0]["allOf"][1]["properties"]["kind"]["const"],
        "in_stock"
    );

    assert_eq!(
        schemas["NewBook"],
        json!({
            "type": "object",
            "properties": {
                "title": { "type": "string", "minLength": 1, "maxLength": 200 },
                "publicationYear": {
                    "type": "integer", "format": "int32", "minimum": 1450, "maximum": 2100
                },
                "contact": { "type": ["string", "null"], "format": "email" },
                "tags": {
                    "type": "array", "maxItems": 5,
                    "items": { "type": "string", "maxLength": 20 }
                },
            },
            "required": ["title", "publicationYear"],
        })
    );
}

#[tokio::test]
async fn serves_the_document_and_the_docs_page() {
    let app = app().into_test_client();

    let response = app.get("/openapi.json").send().await;
    response.assert_status(200);
    assert_eq!(response.header("content-type"), Some("application/json"));
    assert_eq!(response.json::<Value>()["info"]["version"], "2.0.0");

    let response = app.get("/docs").send().await;
    assert!(response.assert_status(200).text().contains("swagger-ui"));
    let policy = response.header("content-security-policy").unwrap();
    assert!(policy.contains("cdn.jsdelivr.net"), "{policy}");

    let script = app.get("/docs/ui.js").send().await;
    assert!(script.text().contains("\"/openapi.json\""));
}

#[tokio::test]
async fn application_routes_take_precedence() {
    let mut app = ForgeApp::new();
    app.get("/docs", || async { "mine" });
    app.openapi(OpenApi::new("A", "1").spec_path("/spec.json"));
    let app = app.into_test_client();

    assert_eq!(app.get("/docs").send().await.text(), "mine");
    app.get("/spec.json").send().await.assert_status(200);
    app.get("/openapi.json").send().await.assert_status(404);
}
