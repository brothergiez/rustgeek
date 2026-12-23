use std::fmt;

use rustgeek_core::{ForgeError, PathParams};
use serde::de::value::BorrowedStrDeserializer;
use serde::de::{self, DeserializeSeed, EnumAccess, MapAccess, SeqAccess, Visitor};
use serde::forward_to_deserialize_any;

/// A serde deserializer over captured path parameters.
///
/// Used by the [`Path`](crate::Path) extractor; exposed for custom extractors.
pub struct PathDeserializer<'de> {
    params: Vec<(&'de str, &'de str)>,
}

impl<'de> PathDeserializer<'de> {
    /// Creates a deserializer over `params`.
    pub fn new(params: &'de PathParams) -> Self {
        Self {
            params: params.iter().collect(),
        }
    }

    fn single(&self) -> Result<ValueDeserializer<'de>, PathError> {
        match self.params.as_slice() {
            [(name, value)] => Ok(ValueDeserializer { name, value }),
            params => Err(PathError::mismatch(format!(
                "expected 1 path parameter but the route captures {}",
                params.len()
            ))),
        }
    }

    fn expect_len(&self, len: usize) -> Result<(), PathError> {
        if self.params.len() == len {
            Ok(())
        } else {
            Err(PathError::mismatch(format!(
                "expected {len} path parameters but the route captures {}",
                self.params.len()
            )))
        }
    }
}

/// Error raised while deserializing path parameters.
#[derive(Debug)]
pub struct PathError {
    kind: PathErrorKind,
    message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PathErrorKind {
    /// The client sent a value that cannot be parsed.
    Invalid,
    /// The handler's `Path<T>` does not fit the route definition.
    Mismatch,
}

impl PathError {
    fn invalid(name: &str, value: &str, expected: &str) -> Self {
        Self {
            kind: PathErrorKind::Invalid,
            message: format!("Invalid path parameter `{name}`: expected {expected}, got `{value}`"),
        }
    }

    fn mismatch(message: String) -> Self {
        Self {
            kind: PathErrorKind::Mismatch,
            message,
        }
    }
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PathError {}

impl de::Error for PathError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self {
            kind: PathErrorKind::Invalid,
            message: format!("Invalid path parameters: {msg}"),
        }
    }
}

impl From<PathError> for ForgeError {
    fn from(err: PathError) -> Self {
        match err.kind {
            PathErrorKind::Invalid => {
                ForgeError::bad_request(err.message).with_code("INVALID_PATH_PARAMETER")
            }
            PathErrorKind::Mismatch => ForgeError::internal(format!(
                "Path extractor does not match the route: {}",
                err.message
            )),
        }
    }
}

macro_rules! single_value {
    ($($method:ident)*) => {
        $(
            fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, PathError> {
                self.single()?.$method(visitor)
            }
        )*
    };
}

impl<'de> de::Deserializer<'de> for PathDeserializer<'de> {
    type Error = PathError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, PathError> {
        self.deserialize_map(visitor)
    }

    single_value! {
        deserialize_bool deserialize_i8 deserialize_i16 deserialize_i32 deserialize_i64
        deserialize_i128 deserialize_u8 deserialize_u16 deserialize_u32 deserialize_u64
        deserialize_u128 deserialize_f32 deserialize_f64 deserialize_char deserialize_str
        deserialize_string deserialize_bytes deserialize_byte_buf deserialize_option
        deserialize_unit deserialize_identifier deserialize_ignored_any
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, PathError> {
        visitor.visit_unit()
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, PathError> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, PathError> {
        visitor.visit_seq(ParamSeq {
            params: self.params.into_iter(),
        })
    }

    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, PathError> {
        self.expect_len(len)?;
        self.deserialize_seq(visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, PathError> {
        self.deserialize_tuple(len, visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, PathError> {
        visitor.visit_map(ParamMap {
            params: self.params.into_iter(),
            value: None,
        })
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, PathError> {
        self.deserialize_map(visitor)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, PathError> {
        self.single()?.deserialize_enum(name, variants, visitor)
    }
}

struct ParamSeq<'de> {
    params: std::vec::IntoIter<(&'de str, &'de str)>,
}

impl<'de> SeqAccess<'de> for ParamSeq<'de> {
    type Error = PathError;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, PathError> {
        match self.params.next() {
            Some((name, value)) => seed
                .deserialize(ValueDeserializer { name, value })
                .map(Some),
            None => Ok(None),
        }
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.params.len())
    }
}

struct ParamMap<'de> {
    params: std::vec::IntoIter<(&'de str, &'de str)>,
    value: Option<(&'de str, &'de str)>,
}

impl<'de> MapAccess<'de> for ParamMap<'de> {
    type Error = PathError;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, PathError> {
        match self.params.next() {
            Some((name, value)) => {
                self.value = Some((name, value));
                seed.deserialize(BorrowedStrDeserializer::new(name))
                    .map(Some)
            }
            None => Ok(None),
        }
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, PathError> {
        let (name, value) = self
            .value
            .take()
            .ok_or_else(|| <PathError as de::Error>::custom("value requested before key"))?;
        seed.deserialize(ValueDeserializer { name, value })
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.params.len())
    }
}

struct ValueDeserializer<'de> {
    name: &'de str,
    value: &'de str,
}

macro_rules! parse_value {
    ($($method:ident => $visit:ident: $ty:ty),* $(,)?) => {
        $(
            fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, PathError> {
                match self.value.parse::<$ty>() {
                    Ok(value) => visitor.$visit(value),
                    Err(_) => Err(PathError::invalid(self.name, self.value, stringify!($ty))),
                }
            }
        )*
    };
}

impl<'de> de::Deserializer<'de> for ValueDeserializer<'de> {
    type Error = PathError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, PathError> {
        visitor.visit_borrowed_str(self.value)
    }

    parse_value! {
        deserialize_bool => visit_bool: bool,
        deserialize_i8 => visit_i8: i8,
        deserialize_i16 => visit_i16: i16,
        deserialize_i32 => visit_i32: i32,
        deserialize_i64 => visit_i64: i64,
        deserialize_i128 => visit_i128: i128,
        deserialize_u8 => visit_u8: u8,
        deserialize_u16 => visit_u16: u16,
        deserialize_u32 => visit_u32: u32,
        deserialize_u64 => visit_u64: u64,
        deserialize_u128 => visit_u128: u128,
        deserialize_f32 => visit_f32: f32,
        deserialize_f64 => visit_f64: f64,
        deserialize_char => visit_char: char,
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, PathError> {
        visitor.visit_some(self)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, PathError> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, PathError> {
        let expected = format!("one of {}", variants.join(", "));
        visitor
            .visit_enum(ValueEnum { value: self.value })
            .map_err(|_: PathError| PathError::invalid(self.name, self.value, &expected))
    }

    forward_to_deserialize_any! {
        str string bytes byte_buf unit unit_struct seq tuple tuple_struct map struct
        identifier ignored_any
    }
}

struct ValueEnum<'de> {
    value: &'de str,
}

impl<'de> EnumAccess<'de> for ValueEnum<'de> {
    type Error = PathError;
    type Variant = UnitOnly;

    fn variant_seed<V: DeserializeSeed<'de>>(
        self,
        seed: V,
    ) -> Result<(V::Value, UnitOnly), PathError> {
        seed.deserialize(BorrowedStrDeserializer::new(self.value))
            .map(|value| (value, UnitOnly))
    }
}

struct UnitOnly;

impl<'de> de::VariantAccess<'de> for UnitOnly {
    type Error = PathError;

    fn unit_variant(self) -> Result<(), PathError> {
        Ok(())
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(
        self,
        _seed: T,
    ) -> Result<T::Value, PathError> {
        Err(de::Error::custom(
            "only unit variants are supported in paths",
        ))
    }

    fn tuple_variant<V: Visitor<'de>>(
        self,
        _len: usize,
        _visitor: V,
    ) -> Result<V::Value, PathError> {
        Err(de::Error::custom(
            "only unit variants are supported in paths",
        ))
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        _fields: &'static [&'static str],
        _visitor: V,
    ) -> Result<V::Value, PathError> {
        Err(de::Error::custom(
            "only unit variants are supported in paths",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustgeek_core::StatusCode;
    use serde::Deserialize;
    use serde::de::DeserializeOwned;

    fn params(pairs: &[(&str, &str)]) -> PathParams {
        let mut params = PathParams::new();
        for (name, value) in pairs {
            params.push((*name).into(), (*value).to_owned());
        }
        params
    }

    fn parse<T: DeserializeOwned>(pairs: &[(&str, &str)]) -> Result<T, ForgeError> {
        let params = params(pairs);
        T::deserialize(PathDeserializer::new(&params)).map_err(Into::into)
    }

    #[test]
    fn single_scalars() {
        assert_eq!(parse::<String>(&[("name", "ana")]).unwrap(), "ana");
        assert_eq!(parse::<u64>(&[("id", "42")]).unwrap(), 42);
        assert!(parse::<bool>(&[("flag", "true")]).unwrap());
    }

    #[test]
    fn tuples_in_declaration_order() {
        let (user, post) = parse::<(String, u32)>(&[("user", "ana"), ("post", "7")]).unwrap();
        assert_eq!((user.as_str(), post), ("ana", 7));
    }

    #[test]
    fn structs_by_name() {
        #[derive(Deserialize)]
        struct Params {
            post: u32,
            user: String,
            page: Option<u8>,
        }
        let p = parse::<Params>(&[("user", "ana"), ("post", "7")]).unwrap();
        assert_eq!((p.user.as_str(), p.post, p.page), ("ana", 7, None));
    }

    #[test]
    fn unit_enums() {
        #[derive(Debug, Deserialize, PartialEq)]
        #[serde(rename_all = "lowercase")]
        enum Format {
            Json,
            Csv,
        }
        assert_eq!(parse::<Format>(&[("format", "csv")]).unwrap(), Format::Csv);
        let err = parse::<Format>(&[("format", "xml")]).unwrap_err();
        assert_eq!(err.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn invalid_values_are_client_errors() {
        let err = parse::<u64>(&[("id", "abc")]).unwrap_err();
        assert_eq!(err.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            err.message(),
            "Invalid path parameter `id`: expected u64, got `abc`"
        );
    }

    #[test]
    fn shape_mismatches_are_server_errors() {
        let err = parse::<u64>(&[("a", "1"), ("b", "2")]).unwrap_err();
        assert_eq!(err.status(), StatusCode::INTERNAL_SERVER_ERROR);

        let err = parse::<(u64, u64, u64)>(&[("a", "1"), ("b", "2")]).unwrap_err();
        assert_eq!(err.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }
}
