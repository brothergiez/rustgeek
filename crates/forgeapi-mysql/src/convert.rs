//! Conversions between [`Value`] and MySQL values.

use std::fmt::Write as _;

use forgeapi_database::Value;
use mysql_async::Column;
use mysql_async::consts::ColumnType;

/// The `binary` character set, used by binary strings and blobs.
const BINARY_CHARSET: u16 = 63;

/// Converts a parameter. MySQL has no array type, so arrays are sent as JSON.
pub(crate) fn encode(value: &Value) -> mysql_async::Value {
    match value {
        Value::Null => mysql_async::Value::NULL,
        Value::Bool(value) => mysql_async::Value::Int(i64::from(*value)),
        Value::Int(value) => mysql_async::Value::Int(*value),
        Value::UInt(value) => mysql_async::Value::UInt(*value),
        Value::Float(value) => mysql_async::Value::Double(*value),
        Value::Text(value) => mysql_async::Value::Bytes(value.as_bytes().to_vec()),
        Value::Bytes(value) => mysql_async::Value::Bytes(value.clone()),
        other => mysql_async::Value::Bytes(other.to_json().to_string().into_bytes()),
    }
}

/// Converts a result value of `column`.
pub(crate) fn decode(column: &Column, value: mysql_async::Value) -> Result<Value, String> {
    use ColumnType::*;

    Ok(match value {
        mysql_async::Value::NULL => Value::Null,
        mysql_async::Value::Int(value) => Value::Int(value),
        mysql_async::Value::UInt(value) => Value::from(value),
        mysql_async::Value::Float(value) => Value::Float(value.into()),
        mysql_async::Value::Double(value) => Value::Float(value),
        mysql_async::Value::Date(year, month, day, hour, minute, second, micros) => {
            let mut text = format!("{year:04}-{month:02}-{day:02}");
            if !matches!(column.column_type(), MYSQL_TYPE_DATE | MYSQL_TYPE_NEWDATE) {
                let _ = write!(text, "T{hour:02}:{minute:02}:{second:02}");
                push_fraction(&mut text, micros);
            }
            Value::Text(text)
        }
        mysql_async::Value::Time(negative, days, hours, minutes, seconds, micros) => {
            let hours = days * 24 + u32::from(hours);
            let sign = if negative { "-" } else { "" };
            let mut text = format!("{sign}{hours:02}:{minutes:02}:{seconds:02}");
            push_fraction(&mut text, micros);
            Value::Text(text)
        }
        mysql_async::Value::Bytes(bytes) => match column.column_type() {
            MYSQL_TYPE_JSON => Value::Json(
                serde_json::from_slice(&bytes).map_err(|error| format!("invalid JSON: {error}"))?,
            ),
            MYSQL_TYPE_BIT if bytes.len() <= 8 => Value::from(
                bytes
                    .iter()
                    .fold(0u64, |acc, &byte| (acc << 8) | u64::from(byte)),
            ),
            MYSQL_TYPE_BIT | MYSQL_TYPE_GEOMETRY => Value::Bytes(bytes),
            _ if column.character_set() == BINARY_CHARSET
                && !matches!(
                    column.column_type(),
                    MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL
                ) =>
            {
                Value::Bytes(bytes)
            }
            _ => match String::from_utf8(bytes) {
                Ok(text) => Value::Text(text),
                Err(error) => Value::Bytes(error.into_bytes()),
            },
        },
    })
}

fn push_fraction(text: &mut String, micros: u32) {
    if micros > 0 {
        let fraction = format!("{micros:06}");
        text.push('.');
        text.push_str(fraction.trim_end_matches('0'));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(ty: ColumnType, charset: u16) -> Column {
        Column::new(ty).with_character_set(charset)
    }

    #[test]
    fn encodes_values() {
        assert_eq!(encode(&Value::Bool(true)), mysql_async::Value::Int(1));
        assert_eq!(
            encode(&Value::from("ä")),
            mysql_async::Value::Bytes("ä".as_bytes().to_vec())
        );
        assert_eq!(
            encode(&Value::from(vec![1i64, 2])),
            mysql_async::Value::Bytes(b"[1,2]".to_vec())
        );
        assert_eq!(encode(&Value::Null), mysql_async::Value::NULL);
    }

    #[test]
    fn decodes_dates_and_times() {
        let date = mysql_async::Value::Date(2026, 12, 22, 0, 0, 0, 0);
        assert_eq!(
            decode(&column(ColumnType::MYSQL_TYPE_DATE, 63), date).unwrap(),
            Value::from("2026-12-22")
        );
        let datetime = mysql_async::Value::Date(2026, 12, 22, 14, 0, 26, 500_000);
        assert_eq!(
            decode(&column(ColumnType::MYSQL_TYPE_DATETIME, 63), datetime).unwrap(),
            Value::from("2026-12-22T14:00:26.5")
        );
        let time = mysql_async::Value::Time(true, 1, 2, 3, 4, 0);
        assert_eq!(
            decode(&column(ColumnType::MYSQL_TYPE_TIME, 63), time).unwrap(),
            Value::from("-26:03:04")
        );
    }

    #[test]
    fn decodes_bytes_by_column_type() {
        let bytes = |text: &str| mysql_async::Value::Bytes(text.as_bytes().to_vec());
        assert_eq!(
            decode(&column(ColumnType::MYSQL_TYPE_VAR_STRING, 255), bytes("hi")).unwrap(),
            Value::from("hi")
        );
        assert_eq!(
            decode(&column(ColumnType::MYSQL_TYPE_BLOB, 63), bytes("hi")).unwrap(),
            Value::Bytes(b"hi".to_vec())
        );
        assert_eq!(
            decode(
                &column(ColumnType::MYSQL_TYPE_NEWDECIMAL, 63),
                bytes("19.99")
            )
            .unwrap(),
            Value::from("19.99")
        );
        assert_eq!(
            decode(&column(ColumnType::MYSQL_TYPE_JSON, 63), bytes("{\"a\":1}")).unwrap(),
            Value::Json(serde_json::json!({"a": 1}))
        );
        assert_eq!(
            decode(
                &column(ColumnType::MYSQL_TYPE_BIT, 63),
                mysql_async::Value::Bytes(vec![1, 0])
            )
            .unwrap(),
            Value::Int(256)
        );
        assert!(decode(&column(ColumnType::MYSQL_TYPE_JSON, 63), bytes("{")).is_err());
    }
}
