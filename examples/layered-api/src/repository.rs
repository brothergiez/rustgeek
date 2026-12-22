//! Data access: repository contracts and their in-memory implementations.
//!
//! Services depend on the traits only, so the storage can be swapped (for example
//! for a database) by registering another implementation in the container.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use crate::domain::{Author, Book};

pub trait AuthorRepository: Send + Sync {
    fn list(&self) -> Vec<Author>;
    fn find(&self, id: u64) -> Option<Author>;
    fn insert(&self, build: &dyn Fn(u64) -> Author) -> Author;
}

/// Criteria for listing books.
#[derive(Debug, Clone, Copy)]
pub struct BookFilter {
    pub author_id: Option<u64>,
    pub offset: usize,
    pub limit: usize,
}

pub trait BookRepository: Send + Sync {
    fn list(&self, filter: BookFilter) -> Vec<Book>;
    fn find(&self, id: u64) -> Option<Book>;
    fn find_by_isbn(&self, isbn: &str) -> Option<Book>;
    fn insert(&self, build: &dyn Fn(u64) -> Book) -> Book;
    fn update(&self, book: Book) -> Option<Book>;
    fn delete(&self, id: u64) -> bool;
}

/// A thread-safe table with auto-incrementing keys.
struct Table<T> {
    next_id: AtomicU64,
    rows: RwLock<BTreeMap<u64, T>>,
}

impl<T: Clone> Table<T> {
    fn read(&self) -> RwLockReadGuard<'_, BTreeMap<u64, T>> {
        self.rows.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, BTreeMap<u64, T>> {
        self.rows.write().unwrap_or_else(PoisonError::into_inner)
    }

    fn insert(&self, build: &dyn Fn(u64) -> T) -> T {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let row = build(id);
        self.write().insert(id, row.clone());
        row
    }
}

impl<T> Default for Table<T> {
    fn default() -> Self {
        Self {
            next_id: AtomicU64::new(0),
            rows: RwLock::default(),
        }
    }
}

#[derive(Default)]
pub struct InMemoryAuthorRepository {
    table: Table<Author>,
}

impl AuthorRepository for InMemoryAuthorRepository {
    fn list(&self) -> Vec<Author> {
        self.table.read().values().cloned().collect()
    }

    fn find(&self, id: u64) -> Option<Author> {
        self.table.read().get(&id).cloned()
    }

    fn insert(&self, build: &dyn Fn(u64) -> Author) -> Author {
        self.table.insert(build)
    }
}

#[derive(Default)]
pub struct InMemoryBookRepository {
    table: Table<Book>,
}

impl BookRepository for InMemoryBookRepository {
    fn list(&self, filter: BookFilter) -> Vec<Book> {
        self.table
            .read()
            .values()
            .filter(|book| filter.author_id.is_none_or(|id| book.author_id == id))
            .skip(filter.offset)
            .take(filter.limit)
            .cloned()
            .collect()
    }

    fn find(&self, id: u64) -> Option<Book> {
        self.table.read().get(&id).cloned()
    }

    fn find_by_isbn(&self, isbn: &str) -> Option<Book> {
        self.table
            .read()
            .values()
            .find(|book| book.isbn == isbn)
            .cloned()
    }

    fn insert(&self, build: &dyn Fn(u64) -> Book) -> Book {
        self.table.insert(build)
    }

    fn update(&self, book: Book) -> Option<Book> {
        let mut rows = self.table.write();
        let row = rows.get_mut(&book.id)?;
        *row = book;
        Some(row.clone())
    }

    fn delete(&self, id: u64) -> bool {
        self.table.write().remove(&id).is_some()
    }
}
