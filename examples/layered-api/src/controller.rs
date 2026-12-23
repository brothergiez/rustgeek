//! HTTP layer: controllers translate requests into service calls.

use std::sync::Arc;

use rustgeek::HeaderValue;
use rustgeek::controller::request_scope;
use rustgeek::header;
use rustgeek::prelude::*;

use crate::domain::{Author, Book};
use crate::dto::{CreateAuthor, CreateBook, ListBooks, UpdateBook};
use crate::service::{AuthorService, BookService};
use crate::settings::ApiSettings;

/// Compares two byte strings in time that depends only on their lengths.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn no_store() -> impl Middleware {
    from_fn(|ctx: RequestContext, next: Next| async move {
        let mut response = next.run(ctx).await;
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
    })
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

#[controller("/api/v1/authors", tag = "Authors")]
pub struct AuthorController {
    authors: Arc<AuthorService>,
    books: Arc<BookService>,
}

#[routes]
impl AuthorController {
    /// List authors.
    #[get("/", name = "authors.index")]
    async fn index(&self) -> Json<Vec<Author>> {
        Json(self.authors.list())
    }

    /// Show an author.
    #[get("/:id<uint>", name = "authors.show", errors(404 = "No such author"))]
    async fn show(&self, Path(id): Path<u64>) -> ForgeResult<Json<Author>> {
        Ok(Json(self.authors.get(id)?))
    }

    /// List the books of an author.
    #[get("/:id<uint>/books", name = "authors.books", errors(404 = "No such author"))]
    async fn books(&self, Path(id): Path<u64>) -> ForgeResult<Json<Vec<Book>>> {
        Ok(Json(self.books.by_author(id)?))
    }

    /// Add an author.
    #[post("/", name = "authors.store", status = 201, secured, middleware = require_api_key())]
    async fn store(
        &self,
        Valid(Json(input)): Valid<Json<CreateAuthor>>,
    ) -> (StatusCode, Json<Author>) {
        (StatusCode::CREATED, Json(self.authors.create(input)))
    }
}

#[controller("/api/v1/books", tag = "Books", middleware = no_store())]
pub struct BookController {
    books: Arc<BookService>,
}

#[routes]
impl BookController {
    /// List books.
    #[get("/", name = "books.index")]
    async fn index(&self, Valid(Query(query)): Valid<Query<ListBooks>>) -> Json<Vec<Book>> {
        Json(self.books.list(&query))
    }

    /// Show a book.
    #[get("/:id<uint>", name = "books.show", errors(404 = "No such book"))]
    async fn show(&self, Path(id): Path<u64>) -> ForgeResult<Json<Book>> {
        Ok(Json(self.books.get(id)?))
    }

    /// Add a book.
    #[post(
        "/",
        name = "books.store",
        status = 201,
        secured,
        errors(409 = "The ISBN is already taken"),
        middleware = require_api_key()
    )]
    async fn store(
        &self,
        Valid(Json(input)): Valid<Json<CreateBook>>,
    ) -> ForgeResult<(StatusCode, Json<Book>)> {
        Ok((StatusCode::CREATED, Json(self.books.create(input)?)))
    }

    /// Change a book.
    ///
    /// Only the fields that are present are changed.
    #[patch(
        "/:id<uint>",
        name = "books.update",
        secured,
        errors(404 = "No such book"),
        middleware = require_api_key()
    )]
    async fn update(
        &self,
        Path(id): Path<u64>,
        Valid(Json(input)): Valid<Json<UpdateBook>>,
    ) -> ForgeResult<Json<Book>> {
        Ok(Json(self.books.update(id, input)?))
    }

    /// Delete a book.
    #[delete(
        "/:id<uint>",
        name = "books.destroy",
        status = 204,
        secured,
        errors(404 = "No such book"),
        middleware = require_api_key()
    )]
    async fn destroy(&self, Path(id): Path<u64>) -> ForgeResult<StatusCode> {
        self.books.delete(id)?;
        Ok(StatusCode::NO_CONTENT)
    }
}
