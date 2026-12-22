use std::sync::Arc;

use serde::de::DeserializeOwned;

use crate::de::{RowDeserializer, ValueDeserializer};
use crate::error::DbError;
use crate::value::Value;

/// A result row: column names and their values.
///
/// Rows decode into any type implementing [`FromRow`], which includes every
/// `serde::Deserialize` type:
///
/// - structs and maps, by column name,
/// - tuples, by position,
/// - scalars such as `i64` or `String`, when the row has a single column.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    columns: Arc<[String]>,
    values: Vec<Value>,
}

impl Row {
    /// Creates a row. Rows of one result set share their column names.
    ///
    /// # Panics
    ///
    /// Panics when the number of values differs from the number of columns.
    pub fn new(columns: Arc<[String]>, values: Vec<Value>) -> Self {
        assert_eq!(
            columns.len(),
            values.len(),
            "a row needs exactly one value per column"
        );
        Self { columns, values }
    }

    /// Column names, in order.
    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    /// Values, in column order.
    pub fn values(&self) -> &[Value] {
        &self.values
    }

    /// Number of columns.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether the row has no columns.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The value of `column`, if the row has it.
    pub fn value(&self, column: &str) -> Option<&Value> {
        self.index_of(column).map(|index| &self.values[index])
    }

    /// Decodes the value of `column`.
    ///
    /// ```
    /// use std::sync::Arc;
    /// use forgeapi_database::{Row, Value};
    ///
    /// let row = Row::new(Arc::from(["id".to_owned()]), vec![Value::Int(7)]);
    /// assert_eq!(row.get::<u32>("id")?, 7);
    /// # Ok::<(), forgeapi_database::DbError>(())
    /// ```
    pub fn get<T: DeserializeOwned>(&self, column: &str) -> Result<T, DbError> {
        let index = self
            .index_of(column)
            .ok_or_else(|| DbError::decode(Some(column), "no such column"))?;
        self.decode(index)
    }

    /// Decodes the value at `index`.
    pub fn get_at<T: DeserializeOwned>(&self, index: usize) -> Result<T, DbError> {
        if index >= self.values.len() {
            return Err(DbError::decode(
                None,
                format!("column index {index} out of range"),
            ));
        }
        self.decode(index)
    }

    /// Iterates over `(column, value)` pairs.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &Value)> {
        self.columns.iter().map(String::as_str).zip(&self.values)
    }

    /// Consumes the row, returning its values.
    pub fn into_values(self) -> Vec<Value> {
        self.values
    }

    /// Converts the row into a JSON object.
    pub fn to_json(&self) -> serde_json::Value {
        self.iter()
            .map(|(column, value)| (column.to_owned(), value.to_json()))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    fn index_of(&self, column: &str) -> Option<usize> {
        self.columns.iter().position(|name| name == column)
    }

    fn decode<T: DeserializeOwned>(&self, index: usize) -> Result<T, DbError> {
        T::deserialize(ValueDeserializer::new(&self.values[index])).map_err(|error| {
            match DbError::from(error) {
                DbError::Decode { message, .. } => DbError::Decode {
                    column: Some(self.columns[index].clone()),
                    message,
                },
                error => error,
            }
        })
    }
}

/// Types that can be built from a result row.
///
/// Implemented for [`Row`] itself and for every `serde::Deserialize` type.
pub trait FromRow: Sized {
    /// Decodes a row.
    fn from_row(row: Row) -> Result<Self, DbError>;
}

impl FromRow for Row {
    fn from_row(row: Row) -> Result<Self, DbError> {
        Ok(row)
    }
}

impl<T: DeserializeOwned> FromRow for T {
    fn from_row(row: Row) -> Result<Self, DbError> {
        T::deserialize(RowDeserializer::new(&row)).map_err(DbError::from)
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    fn row(columns: &[&str], values: Vec<Value>) -> Row {
        let columns: Vec<String> = columns.iter().map(|&column| column.to_owned()).collect();
        Row::new(columns.into(), values)
    }

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(rename_all = "lowercase")]
    enum Role {
        Admin,
        Member,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct User {
        id: u64,
        name: String,
        active: bool,
        balance: f64,
        role: Role,
        nickname: Option<String>,
        tags: Vec<String>,
        settings: serde_json::Value,
        avatar: Vec<u8>,
    }

    #[test]
    fn decodes_structs_by_column_name() {
        let row = row(
            &[
                "id", "name", "active", "balance", "role", "nickname", "tags", "settings",
                "avatar", "extra",
            ],
            vec![
                Value::Int(1),
                Value::Text("Ana".into()),
                Value::Int(1),
                Value::Text("12.50".into()),
                Value::Text("admin".into()),
                Value::Null,
                Value::Array(vec![Value::Text("a".into())]),
                Value::Json(serde_json::json!({ "theme": "dark" })),
                Value::Bytes(vec![1, 2]),
                Value::Int(0),
            ],
        );
        let user = User::from_row(row).unwrap();
        assert_eq!(
            user,
            User {
                id: 1,
                name: "Ana".into(),
                active: true,
                balance: 12.5,
                role: Role::Admin,
                nickname: None,
                tags: vec!["a".into()],
                settings: serde_json::json!({ "theme": "dark" }),
                avatar: vec![1, 2],
            }
        );
    }

    #[test]
    fn decodes_tuples_and_scalars() {
        let pair = row(
            &["id", "name"],
            vec![Value::Int(1), Value::Text("x".into())],
        );
        assert_eq!(
            <(i32, String)>::from_row(pair.clone()).unwrap(),
            (1, "x".into())
        );
        assert!(i64::from_row(pair).is_err());

        let count = row(&["count"], vec![Value::Int(3)]);
        assert_eq!(i64::from_row(count.clone()).unwrap(), 3);
        assert_eq!(Option::<i64>::from_row(count).unwrap(), Some(3));
        let null = row(&["max"], vec![Value::Null]);
        assert_eq!(Option::<i64>::from_row(null).unwrap(), None);
    }

    #[test]
    fn reports_the_column_without_the_value() {
        let row = row(&["id"], vec![Value::Text("secret-token".into())]);

        #[derive(Debug, Deserialize)]
        #[allow(dead_code)]
        struct Id {
            id: u32,
        }
        let error = Id::from_row(row.clone()).unwrap_err();
        let DbError::Decode { column, message } = &error else {
            panic!("unexpected error: {error}");
        };
        assert_eq!(column.as_deref(), Some("id"));
        assert!(!message.contains("secret"), "{message}");

        let error = row.get::<u32>("id").unwrap_err();
        assert!(error.to_string().contains("`id`"), "{error}");
        assert!(!error.to_string().contains("secret"), "{error}");
        assert!(row.get::<u32>("missing").is_err());
    }

    #[test]
    fn exposes_values() {
        let row = row(&["id", "name"], vec![Value::Int(1), Value::Null]);
        assert_eq!(row.value("id"), Some(&Value::Int(1)));
        assert_eq!(row.get::<Option<String>>("name").unwrap(), None);
        assert_eq!(row.get_at::<i64>(0).unwrap(), 1);
        assert_eq!(row.to_json(), serde_json::json!({ "id": 1, "name": null }));
        assert_eq!(row.iter().len(), 2);
    }
}
