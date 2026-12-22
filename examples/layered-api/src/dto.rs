//! Request payloads and their validation rules.

use forgeapi::prelude::*;

const ISBN_FORMAT: &str = "Must be a 13-digit ISBN";

fn is_isbn13(value: &str) -> bool {
    value.len() == 13 && value.bytes().all(|byte| byte.is_ascii_digit())
}

#[derive(Debug, Deserialize)]
pub struct CreateAuthor {
    pub name: String,
    #[serde(default)]
    pub bio: Option<String>,
}

impl Validate for CreateAuthor {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut v = Validator::new();
        v.field("name", &self.name).required().length(2, 100);
        v.field("bio", &self.bio).max_length(500);
        v.finish()
    }
}

#[derive(Debug, Deserialize)]
pub struct CreateBook {
    pub author_id: u64,
    pub title: String,
    pub isbn: String,
    pub year: u16,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl Validate for CreateBook {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut v = Validator::new();
        v.field("title", &self.title).required().max_length(200);
        v.field("isbn", &self.isbn)
            .required()
            .matches(is_isbn13, ISBN_FORMAT);
        v.field("year", &self.year).range(1450, 2100);
        v.field("tags", &self.tags).max_length(5);
        v.each("tags", &self.tags, |tag| {
            tag.required().max_length(30);
        });
        v.finish()
    }
}

/// A partial update: absent fields keep their current value.
#[derive(Debug, Deserialize)]
pub struct UpdateBook {
    pub title: Option<String>,
    pub year: Option<u16>,
    pub tags: Option<Vec<String>>,
}

impl Validate for UpdateBook {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut v = Validator::new();
        v.field("title", &self.title)
            .matches(|title| !title.trim().is_empty(), "Must not be blank")
            .max_length(200);
        v.field("year", &self.year).range(1450, 2100);
        v.field("tags", &self.tags).max_length(5);
        if let Some(tags) = &self.tags {
            v.each("tags", tags, |tag| {
                tag.required().max_length(30);
            });
        }
        v.finish()
    }
}

#[derive(Debug, Deserialize)]
pub struct ListBooks {
    pub author_id: Option<u64>,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}

impl Validate for ListBooks {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut v = Validator::new();
        v.field("limit", &self.limit).min(1);
        v.finish()
    }
}
