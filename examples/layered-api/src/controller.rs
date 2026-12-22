//! HTTP layer: controllers translate requests into service calls.

use std::sync::Arc;

use forgeapi::HeaderValue;
use forgeapi::controller::request_scope;
use forgeapi::header;
use forgeapi::prelude::*;

use crate::domain::{Author, Book};
use crate::dto::{CreateAuthor, CreateBook, ListBooks, UpdateBook};
use crate::service::{AuthorService, BookService};
use crate::settings::ApiSettings;

/// Compares two byte strings in time that depends only on their lengths.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Rejects requests without a valid `x-api-key` header. The expected key is
/// resolved from the container, like any other service.
fn require_api_key() -> impl Middleware {
    from_fn(|mut ctx: RequestContext, next: Next| async move {
        let api = match request_scope(&mut ctx)
            .and_then(|scope| scope.resolve::<ApiSettings>().map_err(ForgeError::from))
        {
            Ok(api) => api,
            Err(error) => return error.into_response(),
        };
        let provided = ctx.header("x-api-key").unwrap_or_default();
        if !constant_time_eq(provided.as_bytes(), api.key.expose().as_bytes()) {
            return ForgeError::unauthorized("Missing or invalid API key").into_response();
        }
        next.run(ctx).await
    })
}

pub struct AuthorController {
    authors: Arc<AuthorService>,
    books: Arc<BookService>,
}

impl Injectable for AuthorController {
    type Dependencies = (Arc<AuthorService>, Arc<BookService>);

    fn inject((authors, books): Self::Dependencies) -> Self {
        Self { authors, books }
    }
}

impl Controller for AuthorController {
    const PREFIX: &'static str = "/api/v1/authors";

    fn routes(routes: &mut ControllerRoutes<Self>) {
        routes.get("/", Self::index).name("authors.index");
        routes.get("/:id<uint>", Self::show).name("authors.show");
        routes
            .get("/:id<uint>/books", Self::books)
            .name("authors.books");
        routes
            .post("/", Self::store)
            .name("authors.store")
            .middleware(require_api_key());
    }
}

impl AuthorController {
    async fn index(self: Arc<Self>) -> Json<Vec<Author>> {
        Json(self.authors.list())
    }

    async fn show(self: Arc<Self>, Path(id): Path<u64>) -> ForgeResult<Json<Author>> {
        Ok(Json(self.authors.get(id)?))
    }

    async fn books(self: Arc<Self>, Path(id): Path<u64>) -> ForgeResult<Json<Vec<Book>>> {
        Ok(Json(self.books.by_author(id)?))
    }

    async fn store(
        self: Arc<Self>,
        Valid(Json(input)): Valid<Json<CreateAuthor>>,
    ) -> (StatusCode, Json<Author>) {
        (StatusCode::CREATED, Json(self.authors.create(input)))
    }
}

pub struct BookController {
    books: Arc<BookService>,
}

impl Injectable for BookController {
    type Dependencies = Arc<BookService>;

    fn inject(books: Self::Dependencies) -> Self {
        Self { books }
    }
}

impl Controller for BookController {
    const PREFIX: &'static str = "/api/v1/books";

    fn routes(routes: &mut ControllerRoutes<Self>) {
        routes.middleware(from_fn(|ctx: RequestContext, next: Next| async move {
            let mut response = next.run(ctx).await;
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }));

        routes.get("/", Self::index).name("books.index");
        routes.get("/:id<uint>", Self::show).name("books.show");
        routes
            .post("/", Self::store)
            .name("books.store")
            .middleware(require_api_key());
        routes
            .patch("/:id<uint>", Self::update)
            .name("books.update")
            .middleware(require_api_key());
        routes
            .delete("/:id<uint>", Self::destroy)
            .name("books.destroy")
            .middleware(require_api_key());
    }
}

impl BookController {
    async fn index(
        self: Arc<Self>,
        Valid(Query(query)): Valid<Query<ListBooks>>,
    ) -> Json<Vec<Book>> {
        Json(self.books.list(&query))
    }

    async fn show(self: Arc<Self>, Path(id): Path<u64>) -> ForgeResult<Json<Book>> {
        Ok(Json(self.books.get(id)?))
    }

    async fn store(
        self: Arc<Self>,
        Valid(Json(input)): Valid<Json<CreateBook>>,
    ) -> ForgeResult<(StatusCode, Json<Book>)> {
        Ok((StatusCode::CREATED, Json(self.books.create(input)?)))
    }

    async fn update(
        self: Arc<Self>,
        Path(id): Path<u64>,
        Valid(Json(input)): Valid<Json<UpdateBook>>,
    ) -> ForgeResult<Json<Book>> {
        Ok(Json(self.books.update(id, input)?))
    }

    async fn destroy(self: Arc<Self>, Path(id): Path<u64>) -> ForgeResult<StatusCode> {
        self.books.delete(id)?;
        Ok(StatusCode::NO_CONTENT)
    }
}
