//! Request payloads and their validation rules.

use forgeapi::prelude::*;

const DATE_FORMAT: &str = "Must be a date formatted as YYYY-MM-DD";

/// Checks a `YYYY-MM-DD` calendar date, so PostgreSQL never rejects it.
fn is_date(value: &str) -> bool {
    let mut parts = value.splitn(3, '-');
    let (Some(year), Some(month), Some(day)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let number = |part: &str, len: usize| {
        (part.len() == len && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| part.parse::<u32>().ok())
            .flatten()
    };
    let (Some(year), Some(month), Some(day)) = (number(year, 4), number(month, 2), number(day, 2))
    else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&day)
}

#[derive(Debug, Deserialize)]
pub struct CreateProject {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

impl Validate for CreateProject {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut v = Validator::new();
        v.field("name", &self.name).required().length(2, 80);
        v.field("description", &self.description).max_length(500);
        v.finish()
    }
}

#[derive(Debug, Deserialize)]
pub struct CreateTask {
    pub title: String,
    #[serde(default = "default_priority")]
    pub priority: i16,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub due_on: Option<String>,
}

fn default_priority() -> i16 {
    2
}

impl Validate for CreateTask {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut v = Validator::new();
        v.field("title", &self.title).required().max_length(200);
        v.field("priority", &self.priority).range(1, 3);
        v.field("tags", &self.tags).max_length(10);
        v.each("tags", &self.tags, |tag| {
            tag.required().max_length(30);
        });
        v.field("due_on", &self.due_on)
            .matches(is_date, DATE_FORMAT);
        v.finish()
    }
}

/// A partial update: absent fields keep their current value, and
/// `"due_on": null` clears the due date.
#[derive(Debug, Deserialize)]
pub struct UpdateTask {
    pub title: Option<String>,
    pub done: Option<bool>,
    pub priority: Option<i16>,
    pub tags: Option<Vec<String>>,
    #[serde(default, deserialize_with = "present")]
    pub due_on: Option<Option<String>>,
}

/// Distinguishes `"field": null` (`Some(None)`) from an absent field (`None`).
fn present<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: forgeapi::serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

impl UpdateTask {
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.done.is_none()
            && self.priority.is_none()
            && self.tags.is_none()
            && self.due_on.is_none()
    }
}

impl Validate for UpdateTask {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut v = Validator::new();
        v.field("title", &self.title)
            .matches(|title| !title.trim().is_empty(), "Must not be blank")
            .max_length(200);
        v.field("priority", &self.priority).range(1, 3);
        v.field("tags", &self.tags).max_length(10);
        if let Some(tags) = &self.tags {
            v.each("tags", tags, |tag| {
                tag.required().max_length(30);
            });
        }
        v.field("due_on", &self.due_on.clone().flatten())
            .matches(is_date, DATE_FORMAT);
        v.finish()
    }
}

#[derive(Debug, Deserialize)]
pub struct ListTasks {
    pub done: Option<bool>,
    pub priority: Option<i16>,
    pub tag: Option<String>,
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

impl Validate for ListTasks {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut v = Validator::new();
        v.field("priority", &self.priority).range(1, 3);
        v.field("limit", &self.limit).range(1, 100);
        v.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::is_date;

    #[test]
    fn checks_calendar_dates() {
        assert!(is_date("2026-12-22"));
        assert!(is_date("2024-02-29"));
        assert!(!is_date("2026-02-29"));
        assert!(!is_date("2026-13-01"));
        assert!(!is_date("2026-1-01"));
        assert!(!is_date("22-12-2026"));
    }
}
