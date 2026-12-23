use std::borrow::Cow;
use std::fmt;

use serde::Serialize;

/// A database value: a query parameter or a column of a result row.
///
/// Drivers convert between `Value` and their native types. Types without a
/// dedicated variant, such as decimals, UUIDs, dates and timestamps, are read as
/// [`Value::Text`] in a canonical format (`123.45`,
/// `67e55044-10b1-426f-9247-bb680e5fe0c8`, `2026-12-22`,
/// `2026-12-22T14:00:26.374583Z`) and can be bound as text, which the database
/// parses into the column type.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub enum Value {
    /// SQL `NULL`.
    #[default]
    Null,
    /// A boolean.
    Bool(bool),
    /// A signed integer.
    Int(i64),
    /// An unsigned integer too large for [`Value::Int`].
    UInt(u64),
    /// A floating-point number.
    Float(f64),
    /// Text, including decimals, UUIDs, dates and timestamps.
    Text(String),
    /// Binary data.
    Bytes(Vec<u8>),
    /// A JSON document.
    Json(serde_json::Value),
    /// An array, for databases with array types such as PostgreSQL.
    Array(Vec<Value>),
}

impl Value {
    /// Whether the value is `NULL`.
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// The name of the variant, for error messages.
    pub fn kind(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "bool",
            Value::Int(_) => "integer",
            Value::UInt(_) => "unsigned integer",
            Value::Float(_) => "float",
            Value::Text(_) => "text",
            Value::Bytes(_) => "bytes",
            Value::Json(_) => "json",
            Value::Array(_) => "array",
        }
    }

    /// Converts the value into JSON. Binary data becomes an array of numbers.
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Value::Null => serde_json::Value::Null,
            Value::Bool(value) => (*value).into(),
            Value::Int(value) => (*value).into(),
            Value::UInt(value) => (*value).into(),
            Value::Float(value) => (*value).into(),
            Value::Text(value) => value.as_str().into(),
            Value::Bytes(value) => value.as_slice().into(),
            Value::Json(value) => value.clone(),
            Value::Array(values) => values.iter().map(Value::to_json).collect(),
        }
    }

    /// Converts a JSON value into the closest database value.
    pub fn from_json(value: serde_json::Value) -> Self {
        match value {
            serde_json::Value::Null => Value::Null,
            serde_json::Value::Bool(value) => Value::Bool(value),
            serde_json::Value::Number(number) => {
                if let Some(value) = number.as_i64() {
                    Value::Int(value)
                } else if let Some(value) = number.as_u64() {
                    Value::UInt(value)
                } else {
                    Value::Float(number.as_f64().unwrap_or(f64::NAN))
                }
            }
            serde_json::Value::String(value) => Value::Text(value),
            value => Value::Json(value),
        }
    }
}

/// Formats the value as SQL text input, as accepted by the database's parser for
/// any column type. `NULL` formats as an empty string.
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Null => Ok(()),
            Value::Bool(value) => write!(f, "{value}"),
            Value::Int(value) => write!(f, "{value}"),
            Value::UInt(value) => write!(f, "{value}"),
            Value::Float(value) => write!(f, "{value}"),
            Value::Text(value) => f.write_str(value),
            Value::Bytes(value) => {
                f.write_str("\\x")?;
                value.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
            }
            Value::Json(value) => write!(f, "{value}"),
            Value::Array(_) => write!(f, "{}", self.to_json()),
        }
    }
}

macro_rules! from_int {
    ($($ty:ty),*) => {$(
        impl From<$ty> for Value {
            fn from(value: $ty) -> Self {
                Value::Int(i64::from(value))
            }
        }
    )*};
}

from_int!(i8, i16, i32, i64, u8, u16, u32);

impl From<u64> for Value {
    fn from(value: u64) -> Self {
        i64::try_from(value).map_or(Value::UInt(value), Value::Int)
    }
}

impl From<usize> for Value {
    fn from(value: usize) -> Self {
        Value::from(value as u64)
    }
}

impl From<isize> for Value {
    fn from(value: isize) -> Self {
        Value::Int(value as i64)
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Value::Bool(value)
    }
}

impl From<f32> for Value {
    fn from(value: f32) -> Self {
        Value::Float(f64::from(value))
    }
}

impl From<f64> for Value {
    fn from(value: f64) -> Self {
        Value::Float(value)
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Value::Text(value)
    }
}

impl From<&String> for Value {
    fn from(value: &String) -> Self {
        Value::Text(value.clone())
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Value::Text(value.to_owned())
    }
}

impl From<Cow<'_, str>> for Value {
    fn from(value: Cow<'_, str>) -> Self {
        Value::Text(value.into_owned())
    }
}

impl From<Vec<u8>> for Value {
    fn from(value: Vec<u8>) -> Self {
        Value::Bytes(value)
    }
}

impl From<&[u8]> for Value {
    fn from(value: &[u8]) -> Self {
        Value::Bytes(value.to_vec())
    }
}

impl From<serde_json::Value> for Value {
    fn from(value: serde_json::Value) -> Self {
        Value::Json(value)
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Self {
        value.map_or(Value::Null, Into::into)
    }
}

macro_rules! from_vec {
    ($($ty:ty),*) => {$(
        impl From<Vec<$ty>> for Value {
            fn from(values: Vec<$ty>) -> Self {
                Value::Array(values.into_iter().map(Value::from).collect())
            }
        }

        impl From<&[$ty]> for Value {
            fn from(values: &[$ty]) -> Self {
                Value::Array(values.iter().cloned().map(Value::from).collect())
            }
        }
    )*};
}

from_vec!(bool, i16, i32, i64, f32, f64, String, &str);

/// Binds any serializable value as a JSON document.
///
/// ```
/// use rustgeek_database::{Json, Value};
///
/// let value = Value::from(Json(vec!["a", "b"]));
/// assert_eq!(value, Value::Json(serde_json::json!(["a", "b"])));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Json<T>(pub T);

impl<T: Serialize> From<Json<T>> for Value {
    fn from(Json(value): Json<T>) -> Self {
        serde_json::to_value(value).map_or(Value::Null, Value::Json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_rust_values() {
        assert_eq!(Value::from(7_u8), Value::Int(7));
        assert_eq!(Value::from(u64::MAX), Value::UInt(u64::MAX));
        assert_eq!(Value::from(5_u64), Value::Int(5));
        assert_eq!(Value::from("a"), Value::Text("a".into()));
        assert_eq!(Value::from(None::<i32>), Value::Null);
        assert_eq!(Value::from(Some(true)), Value::Bool(true));
        assert_eq!(Value::from(vec![1_u8, 2]), Value::Bytes(vec![1, 2]));
        assert_eq!(
            Value::from(vec!["a", "b"]),
            Value::Array(vec![Value::from("a"), Value::from("b")])
        );
    }

    #[test]
    fn formats_as_sql_text() {
        assert_eq!(Value::Bool(true).to_string(), "true");
        assert_eq!(Value::Float(1.5).to_string(), "1.5");
        assert_eq!(Value::Bytes(vec![0xde, 0xad]).to_string(), "\\xdead");
        assert_eq!(Value::Null.to_string(), "");
    }

    #[test]
    fn round_trips_json() {
        let json = serde_json::json!({ "a": [1, 2] });
        assert_eq!(Value::from_json(json.clone()), Value::Json(json.clone()));
        assert_eq!(Value::from_json(serde_json::json!(3)), Value::Int(3));
        assert_eq!(
            Value::Array(vec![Value::Int(1), Value::Text("x".into())]).to_json(),
            serde_json::json!([1, "x"])
        );
    }
}
