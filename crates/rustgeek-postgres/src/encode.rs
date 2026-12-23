//! Encoding of [`Value`] parameters.
//!
//! A value whose type matches the parameter type is sent in binary. Any other
//! value is sent in PostgreSQL's text format and parsed by the server, so a
//! string can be bound to a `uuid`, `numeric`, `timestamptz` or enum parameter.

use std::fmt::Write as _;

use bytes::{BufMut, BytesMut};
use rustgeek_database::Value;
use tokio_postgres::types::{Format, IsNull, Kind, ToSql, Type, to_sql_checked};

use crate::decode::{BoxError, oid};

/// A parameter of any type.
#[derive(Debug)]
pub(crate) struct Param<'a>(pub(crate) &'a Value);

fn base(ty: &Type) -> &Type {
    match ty.kind() {
        Kind::Domain(inner) => base(inner),
        _ => ty,
    }
}

fn is_json(ty: &Type) -> bool {
    matches!(ty.oid(), oid::JSON | oid::JSONB)
}

fn is_binary(value: &Value, ty: &Type) -> bool {
    let ty = base(ty);
    match value {
        Value::Null | Value::Bytes(_) => true,
        Value::Bool(_) => ty.oid() == oid::BOOL || is_json(ty),
        Value::Int(_) => {
            matches!(
                ty.oid(),
                oid::INT2 | oid::INT4 | oid::INT8 | oid::OID | oid::FLOAT4 | oid::FLOAT8
            ) || is_json(ty)
        }
        Value::Float(_) => matches!(ty.oid(), oid::FLOAT4 | oid::FLOAT8) || is_json(ty),
        Value::Json(_) | Value::Array(_) | Value::UInt(_) => is_json(ty),
        _ => false,
    }
}

impl ToSql for Param<'_> {
    fn to_sql(&self, ty: &Type, out: &mut BytesMut) -> Result<IsNull, BoxError> {
        if self.0.is_null() {
            return Ok(IsNull::Yes);
        }
        if is_binary(self.0, ty) {
            encode_binary(self.0, base(ty), out)?;
        } else {
            let mut text = String::new();
            write_text(self.0, &mut text);
            out.put_slice(text.as_bytes());
        }
        Ok(IsNull::No)
    }

    fn accepts(_: &Type) -> bool {
        true
    }

    to_sql_checked!();

    fn encode_format(&self, ty: &Type) -> Format {
        if is_binary(self.0, ty) {
            Format::Binary
        } else {
            Format::Text
        }
    }
}

fn encode_binary(value: &Value, ty: &Type, out: &mut BytesMut) -> Result<(), BoxError> {
    if is_json(ty) && !matches!(value, Value::Bytes(_)) {
        if ty.oid() == oid::JSONB {
            out.put_u8(1);
        }
        out.put_slice(&serde_json::to_vec(&value.to_json())?);
        return Ok(());
    }
    let out_of_range = || -> BoxError { format!("{value} is out of range for type {ty}").into() };
    match (value, ty.oid()) {
        (Value::Bytes(bytes), _) => out.put_slice(bytes),
        (Value::Bool(value), _) => out.put_u8(u8::from(*value)),
        (Value::Int(value), oid::INT2) => {
            out.put_i16(i16::try_from(*value).map_err(|_| out_of_range())?)
        }
        (Value::Int(value), oid::INT4) => {
            out.put_i32(i32::try_from(*value).map_err(|_| out_of_range())?)
        }
        (Value::Int(value), oid::INT8) => out.put_i64(*value),
        (Value::Int(value), oid::OID) => {
            out.put_u32(u32::try_from(*value).map_err(|_| out_of_range())?)
        }
        (Value::Int(value), oid::FLOAT4) => out.put_f32(*value as f32),
        (Value::Int(value), oid::FLOAT8) => out.put_f64(*value as f64),
        (Value::Float(value), oid::FLOAT4) => out.put_f32(*value as f32),
        (Value::Float(value), oid::FLOAT8) => out.put_f64(*value),
        _ => return Err(format!("cannot encode {} as {ty}", value.kind()).into()),
    }
    Ok(())
}

/// Writes a value in PostgreSQL's text input format.
fn write_text(value: &Value, out: &mut String) {
    match value {
        Value::Float(value) if value.is_nan() => out.push_str("NaN"),
        Value::Float(value) if value.is_infinite() => out.push_str(if *value > 0.0 {
            "Infinity"
        } else {
            "-Infinity"
        }),
        Value::Array(values) => {
            out.push('{');
            for (index, element) in values.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                match element {
                    Value::Null => out.push_str("NULL"),
                    Value::Array(_) => write_text(element, out),
                    element => {
                        let mut text = String::new();
                        write_text(element, &mut text);
                        out.push('"');
                        for c in text.chars() {
                            if matches!(c, '"' | '\\') {
                                out.push('\\');
                            }
                            out.push(c);
                        }
                        out.push('"');
                    }
                }
            }
            out.push('}');
        }
        value => {
            let _ = write!(out, "{value}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(value: impl Into<Value>, ty: &Type) -> (Format, Vec<u8>) {
        let value = value.into();
        let param = Param(&value);
        let mut out = BytesMut::new();
        param.to_sql_checked(ty, &mut out).unwrap();
        (param.encode_format(ty), out.to_vec())
    }

    fn text(value: impl Into<Value>) -> String {
        let mut out = String::new();
        write_text(&value.into(), &mut out);
        out
    }

    #[test]
    fn matching_types_are_binary() {
        let (format, bytes) = encode(7, &Type::INT4);
        assert!(matches!(format, Format::Binary));
        assert_eq!(bytes, 7i32.to_be_bytes());

        let (_, bytes) = encode(7, &Type::FLOAT8);
        assert_eq!(bytes, 7f64.to_be_bytes());

        let (_, bytes) = encode(serde_json::json!({"a": 1}), &Type::JSONB);
        assert_eq!(bytes, b"\x01{\"a\":1}");

        let (_, bytes) = encode(vec![1i64, 2], &Type::JSON);
        assert_eq!(bytes, b"[1,2]");
    }

    #[test]
    fn other_types_are_text() {
        let (format, bytes) = encode("2b4ee0cf-1b7a-4c4b-9a39-2c8d0e7f0a11", &Type::UUID);
        assert!(matches!(format, Format::Text));
        assert_eq!(bytes, b"2b4ee0cf-1b7a-4c4b-9a39-2c8d0e7f0a11");

        let (format, bytes) = encode(42, &Type::NUMERIC);
        assert!(matches!(format, Format::Text));
        assert_eq!(bytes, b"42");

        let (_, bytes) = encode("{\"raw\":true}", &Type::JSONB);
        assert_eq!(bytes, b"{\"raw\":true}");
    }

    #[test]
    fn rejects_out_of_range_integers() {
        let value = Value::Int(70_000);
        let mut out = BytesMut::new();
        let Err(error) = Param(&value).to_sql_checked(&Type::INT2, &mut out) else {
            panic!("70000 fits in a smallint");
        };
        assert!(error.to_string().contains("out of range"));
    }

    #[test]
    fn nulls_are_null() {
        let value = Value::Null;
        let mut out = BytesMut::new();
        let is_null = Param(&value).to_sql(&Type::TEXT, &mut out).unwrap();
        assert!(matches!(is_null, IsNull::Yes));
        assert!(out.is_empty());
    }

    #[test]
    fn renders_array_literals() {
        assert_eq!(text(vec!["a", "b\"c", "d\\e"]), r#"{"a","b\"c","d\\e"}"#);
        assert_eq!(
            text(Value::Array(vec![
                Value::Array(vec![Value::Int(1), Value::Null]),
                Value::Array(vec![]),
            ])),
            r#"{{"1",NULL},{}}"#
        );
        assert_eq!(text(f64::NEG_INFINITY), "-Infinity");
    }
}
