//! Request payloads and their validation rules.

use forgeapi::prelude::*;

fn is_isbn13(value: &str) -> bool {
    value.len() == 13 && value.bytes().all(|byte| byte.is_ascii_digit())
}

#[derive(Debug, Deserialize, Validate, ApiSchema)]
pub struct CreateAuthor {
    #[validate(required, length(min = 2, max = 100))]
    pub name: String,
    #[serde(default)]
    #[validate(length(max = 500))]
    pub bio: Option<String>,
}

#[derive(Debug, Deserialize, Validate, ApiSchema)]
pub struct CreateBook {
    pub author_id: u64,
    #[validate(required, length(max = 200))]
    pub title: String,
    #[validate(required, matches(is_isbn13, message = "Must be a 13-digit ISBN"))]
    pub isbn: String,
    #[validate(range(min = 1450, max = 2100))]
    pub year: u16,
    #[serde(default)]
    #[validate(length(max = 5), each(required, length(max = 30)))]
    pub tags: Vec<String>,
}

fn is_not_blank(value: &str) -> bool {
    !value.trim().is_empty()
}

/// A partial update: absent fields keep their current value.
#[derive(Debug, Deserialize, Validate, ApiSchema)]
pub struct UpdateBook {
    #[validate(
        matches(is_not_blank, message = "Must not be blank"),
        length(max = 200)
    )]
    pub title: Option<String>,
    #[validate(range(min = 1450, max = 2100))]
    pub year: Option<u16>,
    #[validate(length(max = 5), each(required, length(max = 30)))]
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, Validate, ApiSchema)]
pub struct ListBooks {
    pub author_id: Option<u64>,
    pub offset: Option<usize>,
    #[validate(range(min = 1))]
    pub limit: Option<usize>,
}
