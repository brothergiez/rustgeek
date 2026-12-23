use std::collections::BTreeMap;
use std::fmt;

use forgeapi_error::ForgeError;
use serde::Serialize;

/// The message of the `422` error produced from [`ValidationErrors`].
pub const VALIDATION_FAILED: &str = "Request validation failed";

/// Most messages one [`ValidationErrors`] holds.
const MAX_MESSAGES: usize = 100;

/// Validation messages grouped by field.
///
/// Field names are paths: nested objects use dots (`address.city`) and array
/// elements use indices (`items[0].name`). The errors serialize as a map from field
/// to messages, which becomes the `errors` member of the `422` response:
///
/// ```json
/// { "email": ["Invalid email format"], "password": ["Must contain at least 8 characters"] }
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct ValidationErrors(BTreeMap<String, Vec<String>>);

impl ValidationErrors {
    /// Creates an empty set of errors.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether no errors were recorded.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The number of fields with errors.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Records a message for `field`.
    ///
    /// At most 100 messages are kept, so that a large invalid request cannot
    /// produce a response many times its size.
    pub fn add(&mut self, field: impl Into<String>, message: impl Into<String>) {
        if !self.is_full() {
            self.0.entry(field.into()).or_default().push(message.into());
        }
    }

    pub(crate) fn is_full(&self) -> bool {
        self.0.values().map(Vec::len).sum::<usize>() >= MAX_MESSAGES
    }

    /// The messages recorded for `field`.
    pub fn get(&self, field: &str) -> Option<&[String]> {
        self.0.get(field).map(Vec::as_slice)
    }

    /// Whether `field` has errors.
    pub fn contains(&self, field: &str) -> bool {
        self.0.contains_key(field)
    }

    /// Iterates over fields and their messages, sorted by field.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.0
            .iter()
            .map(|(field, messages)| (field.as_str(), messages.as_slice()))
    }

    /// Moves every error of `other` into `self`, prefixing field names with `prefix`.
    pub fn merge(&mut self, prefix: &str, other: ValidationErrors) {
        for (field, messages) in other.0 {
            let field = join_path(prefix, &field);
            for message in messages {
                self.add(field.clone(), message);
            }
        }
    }

    /// Returns `Ok(())` when empty, otherwise `Err(self)`.
    pub fn into_result(self) -> Result<(), Self> {
        if self.is_empty() { Ok(()) } else { Err(self) }
    }

    pub(crate) fn replace_last(&mut self, field: &str, message: String) {
        if let Some(last) = self
            .0
            .get_mut(field)
            .and_then(|messages| messages.last_mut())
        {
            *last = message;
        }
    }
}

/// Joins a field path: `join_path("items", "[0].name")` is `items[0].name` and
/// `join_path("address", "city")` is `address.city`.
pub(crate) fn join_path(prefix: &str, field: &str) -> String {
    match (prefix.is_empty(), field.is_empty()) {
        (true, _) => field.to_owned(),
        (false, true) => prefix.to_owned(),
        (false, false) if field.starts_with('[') => format!("{prefix}{field}"),
        (false, false) => format!("{prefix}.{field}"),
    }
}

impl fmt::Display for ValidationErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("validation failed for ")?;
        for (index, field) in self.0.keys().enumerate() {
            if index > 0 {
                f.write_str(", ")?;
            }
            write!(f, "`{field}`")?;
        }
        Ok(())
    }
}

impl std::error::Error for ValidationErrors {}

impl<'a> IntoIterator for &'a ValidationErrors {
    type Item = (&'a String, &'a Vec<String>);
    type IntoIter = std::collections::btree_map::Iter<'a, String, Vec<String>>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl From<ValidationErrors> for ForgeError {
    fn from(errors: ValidationErrors) -> Self {
        ForgeError::validation(VALIDATION_FAILED).with_details(errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_paths() {
        assert_eq!(join_path("", "name"), "name");
        assert_eq!(join_path("address", "city"), "address.city");
        assert_eq!(join_path("items", "[0].name"), "items[0].name");
        assert_eq!(join_path("items", ""), "items");
    }

    #[test]
    fn keeps_a_bounded_number_of_messages() {
        let mut inner = ValidationErrors::new();
        for index in 0..1000 {
            inner.add(format!("[{index}]"), "required");
        }
        let mut outer = ValidationErrors::new();
        outer.merge("a", inner.clone());
        outer.merge("b", inner);
        assert_eq!(outer.0.len(), MAX_MESSAGES);
    }

    #[test]
    fn merges_with_prefixes() {
        let mut inner = ValidationErrors::new();
        inner.add("city", "required");
        let mut outer = ValidationErrors::new();
        outer.add("name", "too short");
        outer.merge("address", inner);

        assert_eq!(
            outer.get("address.city"),
            Some(&["required".to_owned()][..])
        );
        assert_eq!(
            outer.to_string(),
            "validation failed for `address.city`, `name`"
        );
    }

    #[test]
    fn converts_into_unprocessable_entity() {
        let mut errors = ValidationErrors::new();
        errors.add("email", "Invalid email format");
        let error = ForgeError::from(errors);
        assert_eq!(error.status().as_u16(), 422);
        assert_eq!(
            error.to_json(),
            br#"{"status":422,"code":"VALIDATION_ERROR","message":"Request validation failed","errors":{"email":["Invalid email format"]}}"#
        );
    }
}
