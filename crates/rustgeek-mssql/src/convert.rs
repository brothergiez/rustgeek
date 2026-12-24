//! Conversions between [`Value`] and SQL Server values.

use rustgeek_database::time::{format_date, format_time, format_timestamp};
use rustgeek_database::{DbError, Value};
use tiberius::time::{Date, DateTime, DateTime2, DateTimeOffset, SmallDateTime, Time};
use tiberius::{ColumnData, numeric::Numeric};

/// Days from 0001-01-01 to 1970-01-01.
const DATE_EPOCH: i64 = 719_162;
/// Days from 1900-01-01 to 1970-01-01.
const DATETIME_EPOCH: i64 = 25_567;

/// A parameter ready to bind. Strings and bytes stay owned until the query runs.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Param {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
}

/// Converts a parameter. Arrays and JSON are sent as text.
pub(crate) fn encode(value: &Value) -> Result<Param, DbError> {
    Ok(match value {
        Value::Null => Param::Null,
        Value::Bool(value) => Param::Bool(*value),
        Value::Int(value) => Param::Int(*value),
        Value::UInt(value) => match i64::try_from(*value) {
            Ok(value) => Param::Int(value),
            Err(_) => Param::Text(value.to_string()),
        },
        Value::Float(value) => Param::Float(*value),
        Value::Text(value) => Param::Text(value.clone()),
        Value::Bytes(value) => Param::Bytes(value.clone()),
        Value::Json(value) => Param::Text(value.to_string()),
        Value::Array(_) => Param::Text(value.to_json().to_string()),
        _ => Param::Text(value.to_json().to_string()),
    })
}

/// Converts a result cell.
pub(crate) fn decode(data: &ColumnData<'_>) -> Result<Value, String> {
    Ok(match data {
        ColumnData::U8(None)
        | ColumnData::I16(None)
        | ColumnData::I32(None)
        | ColumnData::I64(None)
        | ColumnData::F32(None)
        | ColumnData::F64(None)
        | ColumnData::Bit(None)
        | ColumnData::String(None)
        | ColumnData::Guid(None)
        | ColumnData::Binary(None)
        | ColumnData::Numeric(None)
        | ColumnData::Xml(None)
        | ColumnData::DateTime(None)
        | ColumnData::SmallDateTime(None)
        | ColumnData::Time(None)
        | ColumnData::Date(None)
        | ColumnData::DateTime2(None)
        | ColumnData::DateTimeOffset(None) => Value::Null,
        ColumnData::U8(Some(value)) => Value::from(*value),
        ColumnData::I16(Some(value)) => Value::Int(i64::from(*value)),
        ColumnData::I32(Some(value)) => Value::Int(i64::from(*value)),
        ColumnData::I64(Some(value)) => Value::Int(*value),
        ColumnData::F32(Some(value)) => Value::Float(f64::from(*value)),
        ColumnData::F64(Some(value)) => Value::Float(*value),
        ColumnData::Bit(Some(value)) => Value::Bool(*value),
        ColumnData::String(Some(value)) => Value::Text(value.to_string()),
        ColumnData::Guid(Some(value)) => Value::Text(value.hyphenated().to_string()),
        ColumnData::Binary(Some(value)) => Value::Bytes(value.to_vec()),
        ColumnData::Numeric(Some(value)) => Value::Text(numeric_text(*value)),
        ColumnData::Xml(Some(value)) => Value::Text(value.to_string()),
        ColumnData::DateTime(Some(value)) => Value::Text(datetime_text(*value)),
        ColumnData::SmallDateTime(Some(value)) => Value::Text(smalldatetime_text(*value)),
        ColumnData::Time(Some(value)) => Value::Text(time_text(*value)),
        ColumnData::Date(Some(value)) => Value::Text(date_text(*value)),
        ColumnData::DateTime2(Some(value)) => Value::Text(datetime2_text(*value)),
        ColumnData::DateTimeOffset(Some(value)) => Value::Text(datetimeoffset_text(*value)),
    })
}

fn numeric_text(value: Numeric) -> String {
    let scale = value.scale();
    let raw = value.value();
    if scale == 0 {
        return raw.to_string();
    }
    let negative = raw < 0;
    let abs = raw.unsigned_abs();
    let pow = 10u128.pow(u32::from(scale));
    let int = abs / pow;
    let frac = abs % pow;
    let sign = if negative { "-" } else { "" };
    format!("{sign}{int}.{frac:0width$}", width = usize::from(scale))
}

fn date_text(value: Date) -> String {
    format_date(i64::from(value.days()) - DATE_EPOCH)
}

fn time_text(value: Time) -> String {
    format_time(time_micros(value))
}

fn datetime_text(value: DateTime) -> String {
    let days = i64::from(value.days()) - DATETIME_EPOCH;
    let micros = i64::from(value.seconds_fragments()) * 1_000_000 / 300;
    format_timestamp(days * 86_400_000_000 + micros, false)
}

fn smalldatetime_text(value: SmallDateTime) -> String {
    let days = i64::from(value.days()) - DATETIME_EPOCH;
    let micros = i64::from(value.seconds_fragments()) * 1_000_000 / 300;
    format_timestamp(days * 86_400_000_000 + micros, false)
}

fn datetime2_text(value: DateTime2) -> String {
    let days = i64::from(value.date().days()) - DATE_EPOCH;
    format_timestamp(days * 86_400_000_000 + time_micros(value.time()), false)
}

fn datetimeoffset_text(value: DateTimeOffset) -> String {
    let datetime = value.datetime2();
    let days = i64::from(datetime.date().days()) - DATE_EPOCH;
    let mut text = format_timestamp(days * 86_400_000_000 + time_micros(datetime.time()), false);
    let offset = value.offset();
    let sign = if offset < 0 { '-' } else { '+' };
    let minutes = offset.unsigned_abs();
    text.push(sign);
    text.push_str(&format!("{:02}:{:02}", minutes / 60, minutes % 60));
    text
}

fn time_micros(value: Time) -> i64 {
    let scale = u32::from(value.scale());
    let increments = u128::from(value.increments());
    let micros = increments.saturating_mul(1_000_000) / 10u128.pow(scale);
    i64::try_from(micros).unwrap_or(i64::MAX)
}

/// Binds an owned parameter onto a query.
pub(crate) fn bind(query: &mut tiberius::Query<'static>, param: Param) {
    match param {
        Param::Null => query.bind(Option::<i64>::None),
        Param::Bool(value) => query.bind(value),
        Param::Int(value) => query.bind(value),
        Param::Float(value) => query.bind(value),
        Param::Text(value) => query.bind(value),
        Param::Bytes(value) => query.bind(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiberius::Uuid;

    #[test]
    fn encodes_parameters() {
        assert_eq!(encode(&Value::Null).unwrap(), Param::Null);
        assert_eq!(encode(&Value::Bool(true)).unwrap(), Param::Bool(true));
        assert_eq!(encode(&Value::Int(-3)).unwrap(), Param::Int(-3));
        assert_eq!(encode(&Value::UInt(9)).unwrap(), Param::Int(9));
        assert_eq!(
            encode(&Value::UInt(u64::MAX)).unwrap(),
            Param::Text(u64::MAX.to_string())
        );
        assert_eq!(
            encode(&Value::from("ana")).unwrap(),
            Param::Text("ana".into())
        );
        assert_eq!(
            encode(&Value::Json(rustgeek_database::Value::from("x").to_json())).unwrap(),
            Param::Text("\"x\"".into())
        );
    }

    #[test]
    fn decodes_cells() {
        assert_eq!(decode(&ColumnData::I32(None)).unwrap(), Value::Null);
        assert_eq!(decode(&ColumnData::I32(Some(4))).unwrap(), Value::Int(4));
        assert_eq!(
            decode(&ColumnData::Bit(Some(true))).unwrap(),
            Value::Bool(true)
        );
        assert_eq!(
            decode(&ColumnData::Numeric(Some(Numeric::new_with_scale(1999, 2)))).unwrap(),
            Value::Text("19.99".into())
        );
        assert_eq!(
            decode(&ColumnData::Date(Some(Date::new(719_162 + 20_444)))).unwrap(),
            Value::Text("2025-12-22".into())
        );
        let guid = Uuid::parse_str("67e55044-10b1-426f-9247-bb680e5fe0c8").unwrap();
        assert_eq!(
            decode(&ColumnData::Guid(Some(guid))).unwrap(),
            Value::Text("67e55044-10b1-426f-9247-bb680e5fe0c8".into())
        );
    }
}
