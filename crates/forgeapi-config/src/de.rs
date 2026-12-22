//! A lenient deserializer over configuration values.
//!
//! Environment variables and `${VAR}` interpolation always produce strings, so
//! scalar strings are coerced into numbers and booleans when the target type asks
//! for them, numbers and booleans are accepted where strings are expected, and a
//! comma-separated string is accepted where a sequence is expected. Errors carry
//! the dotted key of the offending value and never include the value itself.

use std::fmt;

use serde::de::value::StringDeserializer;
use serde::de::{
    self, DeserializeSeed, Deserializer, IntoDeserializer, MapAccess, SeqAccess, Visitor,
};
use serde_json::{Map, Value};

use crate::value::join_key;

#[derive(Debug)]
pub(crate) struct DeError {
    pub(crate) path: Option<String>,
    pub(crate) message: String,
}

impl fmt::Display for DeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for DeError {}

impl de::Error for DeError {
    fn custom<T: fmt::Display>(message: T) -> Self {
        Self {
            path: None,
            message: message.to_string(),
        }
    }
}

fn at(path: &str, message: impl fmt::Display) -> DeError {
    DeError {
        path: Some(path.to_owned()),
        message: message.to_string(),
    }
}

fn scoped(path: &str, error: DeError) -> DeError {
    match error.path {
        Some(_) => error,
        None => DeError {
            path: Some(path.to_owned()),
            message: error.message,
        },
    }
}

/// Runs a deserializer from `serde_json`, hiding string contents from errors.
fn delegate<T>(
    path: &str,
    value: Value,
    expected: &str,
    run: impl FnOnce(Value) -> Result<T, serde_json::Error>,
) -> Result<T, DeError> {
    let is_string = value.is_string();
    run(value).map_err(|error| {
        if is_string {
            at(
                path,
                format_args!("invalid string value, expected {expected}"),
            )
        } else {
            at(path, error)
        }
    })
}

pub(crate) struct ValueDeserializer {
    value: Value,
    path: String,
}

impl ValueDeserializer {
    pub(crate) fn new(value: Value, path: impl Into<String>) -> Self {
        Self {
            value,
            path: path.into(),
        }
    }
}

macro_rules! coerce_numbers {
    ($($method:ident: $parse:ty => $visit:ident),* $(,)?) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
            match self.value {
                Value::String(text) => match text.trim().parse::<$parse>() {
                    Ok(number) => visitor.$visit(number).map_err(|e| scoped(&self.path, e)),
                    Err(_) => Err(at(&self.path, "expected a number")),
                },
                value => delegate(&self.path, value, "a number", |v| v.$method(visitor)),
            }
        }
    )*};
}

macro_rules! delegate_methods {
    ($($method:ident => $expected:literal),* $(,)?) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
            delegate(&self.path, self.value, $expected, |v| v.$method(visitor))
        }
    )*};
}

impl<'de> Deserializer<'de> for ValueDeserializer {
    type Error = DeError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        match self.value {
            Value::Object(map) => visit_map(map, &self.path, visitor),
            Value::Array(items) => visit_seq(items, &self.path, visitor),
            Value::String(text) => visitor
                .visit_string(text)
                .map_err(|e| scoped(&self.path, e)),
            value => delegate(&self.path, value, "a value", |v| v.deserialize_any(visitor)),
        }
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        match self.value {
            Value::String(text) => {
                let parsed = match text.trim().to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" | "on" => true,
                    "false" | "0" | "no" | "off" => false,
                    _ => return Err(at(&self.path, "expected a boolean")),
                };
                visitor
                    .visit_bool(parsed)
                    .map_err(|e| scoped(&self.path, e))
            }
            value => delegate(&self.path, value, "a boolean", |v| {
                v.deserialize_bool(visitor)
            }),
        }
    }

    coerce_numbers! {
        deserialize_i8: i64 => visit_i64,
        deserialize_i16: i64 => visit_i64,
        deserialize_i32: i64 => visit_i64,
        deserialize_i64: i64 => visit_i64,
        deserialize_i128: i128 => visit_i128,
        deserialize_u8: u64 => visit_u64,
        deserialize_u16: u64 => visit_u64,
        deserialize_u32: u64 => visit_u64,
        deserialize_u64: u64 => visit_u64,
        deserialize_u128: u128 => visit_u128,
        deserialize_f32: f64 => visit_f64,
        deserialize_f64: f64 => visit_f64,
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        let text = match self.value {
            Value::String(text) => text,
            Value::Number(number) => number.to_string(),
            Value::Bool(flag) => flag.to_string(),
            value => {
                return delegate(&self.path, value, "a string", |v| {
                    v.deserialize_str(visitor)
                });
            }
        };
        visitor
            .visit_string(text)
            .map_err(|e| scoped(&self.path, e))
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        self.deserialize_str(visitor)
    }

    delegate_methods! {
        deserialize_char => "a character",
        deserialize_bytes => "bytes",
        deserialize_byte_buf => "bytes",
        deserialize_unit => "nothing",
        deserialize_identifier => "an identifier",
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        match self.value {
            Value::Null => visitor.visit_none(),
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, DeError> {
        self.deserialize_unit(visitor)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, DeError> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        match self.value {
            Value::Array(items) => visit_seq(items, &self.path, visitor),
            Value::String(text) => {
                let items = text
                    .split(',')
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(|item| Value::String(item.to_owned()))
                    .collect();
                visit_seq(items, &self.path, visitor)
            }
            value => delegate(&self.path, value, "a sequence", |v| {
                v.deserialize_seq(visitor)
            }),
        }
    }

    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        _len: usize,
        visitor: V,
    ) -> Result<V::Value, DeError> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _len: usize,
        visitor: V,
    ) -> Result<V::Value, DeError> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        match self.value {
            Value::Object(map) => visit_map(map, &self.path, visitor),
            value => delegate(&self.path, value, "a table", |v| v.deserialize_map(visitor)),
        }
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, DeError> {
        self.deserialize_map(visitor)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, DeError> {
        match self.value {
            Value::String(text) => {
                let variant: StringDeserializer<DeError> = text.into_deserializer();
                variant
                    .deserialize_enum(name, variants, visitor)
                    .map_err(|e| scoped(&self.path, e))
            }
            value => delegate(&self.path, value, "an enum", |v| {
                v.deserialize_enum(name, variants, visitor)
            }),
        }
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        visitor.visit_unit()
    }
}

fn visit_map<'de, V: Visitor<'de>>(
    map: Map<String, Value>,
    path: &str,
    visitor: V,
) -> Result<V::Value, DeError> {
    let access = MapDeserializer {
        entries: map.into_iter(),
        pending: None,
        path,
    };
    visitor.visit_map(access).map_err(|e| scoped(path, e))
}

fn visit_seq<'de, V: Visitor<'de>>(
    items: Vec<Value>,
    path: &str,
    visitor: V,
) -> Result<V::Value, DeError> {
    let access = SeqDeserializer {
        items: items.into_iter(),
        index: 0,
        path,
    };
    visitor.visit_seq(access).map_err(|e| scoped(path, e))
}

struct MapDeserializer<'p> {
    entries: serde_json::map::IntoIter,
    pending: Option<(String, Value)>,
    path: &'p str,
}

impl<'de> MapAccess<'de> for MapDeserializer<'_> {
    type Error = DeError;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, DeError> {
        let Some((key, value)) = self.entries.next() else {
            return Ok(None);
        };
        let deserializer: StringDeserializer<DeError> = key.clone().into_deserializer();
        let key_value = seed.deserialize(deserializer)?;
        self.pending = Some((key, value));
        Ok(Some(key_value))
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, DeError> {
        let (key, value) = self
            .pending
            .take()
            .ok_or_else(|| <DeError as de::Error>::custom("value requested before key"))?;
        seed.deserialize(ValueDeserializer::new(value, join_key(self.path, &key)))
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.entries.len())
    }
}

struct SeqDeserializer<'p> {
    items: std::vec::IntoIter<Value>,
    index: usize,
    path: &'p str,
}

impl<'de> SeqAccess<'de> for SeqDeserializer<'_> {
    type Error = DeError;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, DeError> {
        let Some(item) = self.items.next() else {
            return Ok(None);
        };
        let path = format!("{}[{}]", self.path, self.index);
        self.index += 1;
        seed.deserialize(ValueDeserializer::new(item, path))
            .map(Some)
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.items.len())
    }
}
