//! Business logic. Services depend on repositories and settings through the
//! container and know nothing about HTTP.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use forgeapi::prelude::*;

use crate::domain::{Author, Book, CatalogError};
use crate::dto::{CreateAuthor, CreateBook, ListBooks, UpdateBook};
use crate::repository::{AuthorRepository, BookFilter, BookRepository};
use crate::settings::CatalogSettings;

/// The time at which the current request started.
///
/// Registered as a scoped service, so every timestamp written while handling one
/// request is identical.
pub struct RequestClock {
    now: u64,
}

impl RequestClock {
    pub fn new() -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        Self { now }
    }

    pub fn now(&self) -> u64 {
        self.now
    }
}

pub struct AuthorService {
    authors: Arc<dyn AuthorRepository>,
}

impl Injectable for AuthorService {
    type Dependencies = Arc<dyn AuthorRepository>;

    fn inject(authors: Self::Dependencies) -> Self {
        Self { authors }
    }
}

impl AuthorService {
    pub fn list(&self) -> Vec<Author> {
        self.authors.list()
    }

    pub fn get(&self, id: u64) -> Result<Author, CatalogError> {
        self.authors
            .find(id)
            .ok_or(CatalogError::AuthorNotFound(id))
    }

    pub fn create(&self, input: CreateAuthor) -> Author {
        self.authors.insert(&|id| Author {
            id,
            name: input.name.clone(),
            bio: input.bio.clone(),
        })
    }
}

pub struct BookService {
    books: Arc<dyn BookRepository>,
    authors: Arc<dyn AuthorRepository>,
    settings: Arc<CatalogSettings>,
    clock: Arc<RequestClock>,
}

impl Injectable for BookService {
    type Dependencies = (
        Arc<dyn BookRepository>,
        Arc<dyn AuthorRepository>,
        Arc<CatalogSettings>,
        Arc<RequestClock>,
    );

    fn inject((books, authors, settings, clock): Self::Dependencies) -> Self {
        Self {
            books,
            authors,
            settings,
            clock,
        }
    }
}

impl BookService {
    pub fn list(&self, query: &ListBooks) -> Vec<Book> {
        let limit = query
            .limit
            .unwrap_or(self.settings.default_page_size)
            .min(self.settings.max_page_size);
        self.books.list(BookFilter {
            author_id: query.author_id,
            offset: query.offset.unwrap_or(0),
            limit,
        })
    }

    pub fn get(&self, id: u64) -> Result<Book, CatalogError> {
        self.books.find(id).ok_or(CatalogError::BookNotFound(id))
    }

    pub fn create(&self, input: CreateBook) -> Result<Book, CatalogError> {
        if self.authors.find(input.author_id).is_none() {
            return Err(CatalogError::UnknownAuthor(input.author_id));
        }
        if self.books.find_by_isbn(&input.isbn).is_some() {
            return Err(CatalogError::DuplicateIsbn(input.isbn));
        }

        let now = self.clock.now();
        Ok(self.books.insert(&|id| Book {
            id,
            author_id: input.author_id,
            title: input.title.clone(),
            isbn: input.isbn.clone(),
            year: input.year,
            tags: input.tags.clone(),
            created_at: now,
            updated_at: now,
        }))
    }

    pub fn update(&self, id: u64, input: UpdateBook) -> Result<Book, CatalogError> {
        let mut book = self.get(id)?;
        if let Some(title) = input.title {
            book.title = title;
        }
        if let Some(year) = input.year {
            book.year = year;
        }
        if let Some(tags) = input.tags {
            book.tags = tags;
        }
        book.updated_at = self.clock.now();
        self.books
            .update(book)
            .ok_or(CatalogError::BookNotFound(id))
    }

    pub fn delete(&self, id: u64) -> Result<(), CatalogError> {
        if self.books.delete(id) {
            Ok(())
        } else {
            Err(CatalogError::BookNotFound(id))
        }
    }

    pub fn by_author(&self, author_id: u64) -> Result<Vec<Book>, CatalogError> {
        if self.authors.find(author_id).is_none() {
            return Err(CatalogError::AuthorNotFound(author_id));
        }
        Ok(self.books.list(BookFilter {
            author_id: Some(author_id),
            offset: 0,
            limit: self.settings.max_page_size,
        }))
    }
}
