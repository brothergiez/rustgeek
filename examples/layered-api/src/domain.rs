//! Domain model and domain errors.

use rustgeek::prelude::*;

#[derive(Debug, Clone, Serialize, ApiSchema)]
pub struct Author {
    pub id: u64,
    pub name: String,
    pub bio: Option<String>,
}

#[derive(Debug, Clone, Serialize, ApiSchema)]
pub struct Book {
    pub id: u64,
    pub author_id: u64,
    pub title: String,
    pub isbn: String,
    pub year: u16,
    pub tags: Vec<String>,
    /// Unix timestamp, in seconds.
    pub created_at: u64,
    /// Unix timestamp, in seconds.
    pub updated_at: u64,
}

/// Failures of the catalog's business rules.
///
/// Services return domain errors; the conversion into [`ForgeError`] below is the
/// single place where they are mapped to HTTP statuses and codes.
#[derive(Debug)]
pub enum CatalogError {
    AuthorNotFound(u64),
    BookNotFound(u64),
    UnknownAuthor(u64),
    DuplicateIsbn(String),
}

impl From<CatalogError> for ForgeError {
    fn from(error: CatalogError) -> Self {
        match error {
            CatalogError::AuthorNotFound(id) => {
                ForgeError::not_found(format!("Author {id} not found"))
            }
            CatalogError::BookNotFound(id) => ForgeError::not_found(format!("Book {id} not found")),
            CatalogError::UnknownAuthor(id) => {
                let mut errors = ValidationErrors::new();
                errors.add("author_id", format!("Author {id} does not exist"));
                errors.into()
            }
            CatalogError::DuplicateIsbn(isbn) => {
                ForgeError::conflict(format!("A book with ISBN {isbn} already exists"))
            }
        }
    }
}
