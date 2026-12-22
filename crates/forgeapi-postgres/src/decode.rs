//! Decoding of PostgreSQL binary results into [`Value`]s.
//!
//! Types without a lossless Rust primitive (numeric, uuid, dates, intervals,
//! network addresses) decode to their canonical text form, which `serde` can
//! then parse into any type that deserializes from a string.

use std::error::Error;
use std::fmt::Write as _;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use forgeapi_database::Value;
use forgeapi_database::time::{format_date, format_time, format_timestamp};
use tokio_postgres::types::{FromSql, Kind, Type};

pub(crate) type BoxError = Box<dyn Error + Sync + Send>;

/// Microseconds between 1970-01-01 and 2000-01-01, the PostgreSQL epoch.
const PG_EPOCH_MICROS: i64 = 946_684_800_000_000;
/// Days between 1970-01-01 and 2000-01-01.
const PG_EPOCH_DAYS: i64 = 10_957;

pub(crate) mod oid {
    pub const BOOL: u32 = 16;
    pub const BYTEA: u32 = 17;
    pub const CHAR: u32 = 18;
    pub const INT8: u32 = 20;
    pub const INT2: u32 = 21;
    pub const INT4: u32 = 23;
    pub const OID: u32 = 26;
    pub const JSON: u32 = 114;
    pub const CIDR: u32 = 650;
    pub const FLOAT4: u32 = 700;
    pub const FLOAT8: u32 = 701;
    pub const MONEY: u32 = 790;
    pub const INET: u32 = 869;
    pub const DATE: u32 = 1082;
    pub const TIME: u32 = 1083;
    pub const TIMESTAMP: u32 = 1114;
    pub const TIMESTAMPTZ: u32 = 1184;
    pub const INTERVAL: u32 = 1186;
    pub const TIMETZ: u32 = 1266;
    pub const NUMERIC: u32 = 1700;
    pub const UUID: u32 = 2950;
    pub const JSONB: u32 = 3802;
}

/// A result cell of any type.
pub(crate) struct Cell(pub(crate) Value);

impl<'a> FromSql<'a> for Cell {
    fn from_sql(ty: &Type, raw: &'a [u8]) -> Result<Self, BoxError> {
        decode(ty, raw).map(Cell)
    }

    fn from_sql_null(_: &Type) -> Result<Self, BoxError> {
        Ok(Cell(Value::Null))
    }

    fn accepts(_: &Type) -> bool {
        true
    }
}

pub(crate) fn decode(ty: &Type, raw: &[u8]) -> Result<Value, BoxError> {
    match ty.kind() {
        Kind::Array(member) => return decode_array(member, raw),
        Kind::Domain(inner) => return decode(inner, raw),
        Kind::Enum(_) => return text(raw).map(Value::Text),
        Kind::Range(_) | Kind::Multirange(_) | Kind::Composite(_) => {
            return Err(format!("type `{}` is not supported; cast it to text", ty.name()).into());
        }
        _ => {}
    }

    Ok(match ty.oid() {
        oid::BOOL => Value::Bool(fixed::<1>(raw)?[0] != 0),
        oid::CHAR => Value::Text(char::from(fixed::<1>(raw)?[0]).to_string()),
        oid::INT2 => Value::Int(i16::from_be_bytes(fixed(raw)?).into()),
        oid::INT4 => Value::Int(i32::from_be_bytes(fixed(raw)?).into()),
        oid::INT8 | oid::MONEY => Value::Int(i64::from_be_bytes(fixed(raw)?)),
        oid::OID => Value::Int(u32::from_be_bytes(fixed(raw)?).into()),
        oid::FLOAT4 => Value::Float(f32::from_be_bytes(fixed(raw)?).into()),
        oid::FLOAT8 => Value::Float(f64::from_be_bytes(fixed(raw)?)),
        oid::NUMERIC => Value::Text(numeric(raw)?),
        oid::BYTEA => Value::Bytes(raw.to_vec()),
        oid::JSON => Value::Json(serde_json::from_slice(raw)?),
        oid::JSONB => match raw.split_first() {
            Some((1, json)) => Value::Json(serde_json::from_slice(json)?),
            _ => return Err("unsupported jsonb version".into()),
        },
        oid::UUID => Value::Text(uuid(&fixed::<16>(raw)?)),
        oid::DATE => Value::Text(match i32::from_be_bytes(fixed(raw)?) {
            i32::MAX => "infinity".to_owned(),
            i32::MIN => "-infinity".to_owned(),
            days => format_date(i64::from(days) + PG_EPOCH_DAYS),
        }),
        oid::TIME => Value::Text(format_time(i64::from_be_bytes(fixed(raw)?))),
        oid::TIMETZ => Value::Text(timetz(&fixed::<12>(raw)?)),
        oid::TIMESTAMP | oid::TIMESTAMPTZ => Value::Text(match i64::from_be_bytes(fixed(raw)?) {
            i64::MAX => "infinity".to_owned(),
            i64::MIN => "-infinity".to_owned(),
            micros => format_timestamp(micros + PG_EPOCH_MICROS, ty.oid() == oid::TIMESTAMPTZ),
        }),
        oid::INTERVAL => Value::Text(interval(&fixed::<16>(raw)?)),
        oid::INET | oid::CIDR => Value::Text(inet(raw)?),
        // Text types, and extension types such as citext, send UTF-8.
        _ => match std::str::from_utf8(raw) {
            Ok(text) => Value::Text(text.to_owned()),
            Err(_) => Value::Bytes(raw.to_vec()),
        },
    })
}

fn fixed<const N: usize>(raw: &[u8]) -> Result<[u8; N], BoxError> {
    raw.try_into()
        .map_err(|_| format!("expected {N} bytes, got {}", raw.len()).into())
}

fn text(raw: &[u8]) -> Result<String, BoxError> {
    Ok(std::str::from_utf8(raw)?.to_owned())
}

fn read<const N: usize>(raw: &mut &[u8]) -> Result<[u8; N], BoxError> {
    if raw.len() < N {
        return Err("unexpected end of value".into());
    }
    let (head, tail) = raw.split_at(N);
    *raw = tail;
    fixed(head)
}

fn decode_array(member: &Type, mut raw: &[u8]) -> Result<Value, BoxError> {
    let dimensions = i32::from_be_bytes(read(&mut raw)?);
    let _has_nulls = read::<4>(&mut raw)?;
    let _element_oid = read::<4>(&mut raw)?;
    let mut lengths = Vec::new();
    for _ in 0..dimensions {
        let len = i32::from_be_bytes(read(&mut raw)?);
        let _lower_bound = read::<4>(&mut raw)?;
        lengths.push(usize::try_from(len).map_err(|_| "invalid array length")?);
    }

    let count = if lengths.is_empty() {
        0
    } else {
        lengths.iter().product()
    };
    let mut elements = Vec::with_capacity(count);
    for _ in 0..count {
        let len = i32::from_be_bytes(read(&mut raw)?);
        if len < 0 {
            elements.push(Value::Null);
            continue;
        }
        let len = len as usize;
        if raw.len() < len {
            return Err("unexpected end of array".into());
        }
        let (element, rest) = raw.split_at(len);
        raw = rest;
        elements.push(decode(member, element)?);
    }

    // Nest multi-dimensional arrays, innermost dimension first.
    for &len in lengths.iter().skip(1).rev() {
        let mut nested = Vec::with_capacity(elements.len() / len.max(1));
        let mut iter = elements.into_iter();
        loop {
            let chunk: Vec<Value> = iter.by_ref().take(len).collect();
            if chunk.is_empty() {
                break;
            }
            nested.push(Value::Array(chunk));
        }
        elements = nested;
    }
    Ok(Value::Array(elements))
}

/// Renders the binary `numeric` format: base-10000 digits with a weight,
/// a sign and a display scale.
fn numeric(mut raw: &[u8]) -> Result<String, BoxError> {
    let ndigits = i16::from_be_bytes(read(&mut raw)?);
    let weight = i16::from_be_bytes(read(&mut raw)?);
    let sign = u16::from_be_bytes(read(&mut raw)?);
    let scale = u16::from_be_bytes(read(&mut raw)?);
    match sign {
        0xC000 => return Ok("NaN".to_owned()),
        0xD000 => return Ok("Infinity".to_owned()),
        0xF000 => return Ok("-Infinity".to_owned()),
        _ => {}
    }
    let digits = (0..ndigits.max(0))
        .map(|_| read(&mut raw).map(i16::from_be_bytes))
        .collect::<Result<Vec<_>, _>>()?;
    let digit = |index: i32| -> i16 {
        usize::try_from(index)
            .ok()
            .and_then(|index| digits.get(index))
            .copied()
            .unwrap_or(0)
    };

    let mut out = String::new();
    if sign == 0x4000 {
        out.push('-');
    }
    if weight < 0 {
        out.push('0');
    } else {
        for index in 0..=i32::from(weight) {
            if index == 0 {
                write!(out, "{}", digit(index))?;
            } else {
                write!(out, "{:04}", digit(index))?;
            }
        }
    }
    if scale > 0 {
        let mut fraction = String::new();
        let groups = i32::from(scale.div_ceil(4));
        for group in 0..groups {
            write!(fraction, "{:04}", digit(i32::from(weight) + 1 + group))?;
        }
        fraction.truncate(usize::from(scale));
        out.push('.');
        out.push_str(&fraction);
    }
    Ok(out)
}

fn uuid(bytes: &[u8; 16]) -> String {
    let mut out = String::with_capacity(36);
    for (index, byte) in bytes.iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn timetz(raw: &[u8; 12]) -> String {
    let (micros, zone) = raw.split_at(8);
    let micros = i64::from_be_bytes(micros.try_into().unwrap_or_default());
    // PostgreSQL stores the offset in seconds west of UTC.
    let offset = -i32::from_be_bytes(zone.try_into().unwrap_or_default());
    let sign = if offset < 0 { '-' } else { '+' };
    let offset = offset.unsigned_abs();
    format!(
        "{}{sign}{:02}:{:02}",
        format_time(micros),
        offset / 3600,
        offset % 3600 / 60
    )
}

/// Renders an interval as an ISO 8601 duration, such as `P1Y2M3DT4H5M6.5S`.
fn interval(raw: &[u8; 16]) -> String {
    let micros = i64::from_be_bytes(raw[0..8].try_into().unwrap_or_default());
    let days = i32::from_be_bytes(raw[8..12].try_into().unwrap_or_default());
    let months = i32::from_be_bytes(raw[12..16].try_into().unwrap_or_default());

    let mut out = String::from("P");
    let (years, months) = (months / 12, months % 12);
    for (amount, unit) in [(years, 'Y'), (months, 'M'), (days, 'D')] {
        if amount != 0 {
            let _ = write!(out, "{amount}{unit}");
        }
    }
    if micros != 0 {
        out.push('T');
        let hours = micros / 3_600_000_000;
        let minutes = micros % 3_600_000_000 / 60_000_000;
        let seconds = micros % 60_000_000;
        if hours != 0 {
            let _ = write!(out, "{hours}H");
        }
        if minutes != 0 {
            let _ = write!(out, "{minutes}M");
        }
        if seconds != 0 {
            let whole = seconds / 1_000_000;
            let fraction = (seconds % 1_000_000).abs();
            if fraction == 0 {
                let _ = write!(out, "{whole}S");
            } else {
                let sign = if seconds < 0 && whole == 0 { "-" } else { "" };
                let fraction = format!("{fraction:06}");
                let _ = write!(out, "{sign}{whole}.{}S", fraction.trim_end_matches('0'));
            }
        }
    }
    if out == "P" {
        out.push_str("T0S");
    }
    out
}

fn inet(mut raw: &[u8]) -> Result<String, BoxError> {
    let [family, bits, is_cidr, len] = read::<4>(&mut raw)?;
    let (address, max_bits) = match (family, len, raw) {
        (2, 4, &[a, b, c, d]) => (IpAddr::V4(Ipv4Addr::new(a, b, c, d)), 32),
        (3, 16, bytes) => (IpAddr::V6(Ipv6Addr::from(fixed::<16>(bytes)?)), 128),
        _ => return Err("invalid inet value".into()),
    };
    Ok(if is_cidr == 0 && bits == max_bits {
        address.to_string()
    } else {
        format!("{address}/{bits}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numeric_bytes(weight: i16, sign: u16, scale: u16, digits: &[i16]) -> Vec<u8> {
        let mut raw = Vec::new();
        raw.extend((digits.len() as i16).to_be_bytes());
        raw.extend(weight.to_be_bytes());
        raw.extend(sign.to_be_bytes());
        raw.extend(scale.to_be_bytes());
        for digit in digits {
            raw.extend(digit.to_be_bytes());
        }
        raw
    }

    #[test]
    fn decodes_numerics() {
        let cases = [
            (numeric_bytes(1, 0, 3, &[1, 2345, 6780]), "12345.678"),
            (numeric_bytes(-1, 0, 4, &[1]), "0.0001"),
            (numeric_bytes(-2, 0, 5, &[1000]), "0.00001"),
            (numeric_bytes(0, 0x4000, 2, &[42, 5000]), "-42.50"),
            (numeric_bytes(2, 0, 0, &[1]), "100000000"),
            (numeric_bytes(0, 0, 0, &[]), "0"),
            (numeric_bytes(0, 0xC000, 0, &[]), "NaN"),
        ];
        for (raw, expected) in cases {
            assert_eq!(numeric(&raw).unwrap(), expected);
        }
    }

    #[test]
    fn decodes_scalars() {
        assert_eq!(
            decode(&Type::INT4, &7i32.to_be_bytes()).unwrap(),
            Value::Int(7)
        );
        assert_eq!(decode(&Type::BOOL, &[1]).unwrap(), Value::Bool(true));
        assert_eq!(
            decode(&Type::UUID, &[0x12; 16]).unwrap(),
            Value::from("12121212-1212-1212-1212-121212121212")
        );
        assert_eq!(
            decode(&Type::DATE, &9132i32.to_be_bytes()).unwrap(),
            Value::from("2025-01-01")
        );
        let noon = 43_200_000_000i64;
        assert_eq!(
            decode(&Type::TIMESTAMPTZ, &noon.to_be_bytes()).unwrap(),
            Value::from("2000-01-01T12:00:00Z")
        );
        assert_eq!(
            decode(&Type::TIMESTAMP, &i64::MAX.to_be_bytes()).unwrap(),
            Value::from("infinity")
        );
        assert_eq!(
            decode(&Type::JSONB, b"\x01{\"a\":1}").unwrap(),
            Value::Json(serde_json::json!({"a": 1}))
        );
        assert_eq!(
            decode(&Type::INET, &[2, 32, 0, 4, 10, 0, 0, 1]).unwrap(),
            Value::from("10.0.0.1")
        );
        assert_eq!(
            decode(&Type::CIDR, &[2, 8, 1, 4, 10, 0, 0, 0]).unwrap(),
            Value::from("10.0.0.0/8")
        );
        assert!(decode(&Type::INT4, &[0, 1]).is_err());
    }

    #[test]
    fn decodes_times_and_intervals() {
        let mut raw = [0u8; 12];
        raw[..8].copy_from_slice(&45_296_000_000i64.to_be_bytes());
        raw[8..].copy_from_slice(&(-25_200i32).to_be_bytes());
        assert_eq!(timetz(&raw), "12:34:56+07:00");

        let mut raw = [0u8; 16];
        raw[..8].copy_from_slice(&(3_723_500_000i64).to_be_bytes());
        raw[8..12].copy_from_slice(&3i32.to_be_bytes());
        raw[12..].copy_from_slice(&14i32.to_be_bytes());
        assert_eq!(interval(&raw), "P1Y2M3DT1H2M3.5S");
        assert_eq!(interval(&[0; 16]), "PT0S");
    }

    #[test]
    fn decodes_arrays() {
        let mut raw = Vec::new();
        raw.extend(2i32.to_be_bytes());
        raw.extend(1i32.to_be_bytes());
        raw.extend(oid::INT4.to_be_bytes());
        for len in [2i32, 2] {
            raw.extend(len.to_be_bytes());
            raw.extend(1i32.to_be_bytes());
        }
        for value in [Some(1i32), None, Some(3), Some(4)] {
            match value {
                Some(value) => {
                    raw.extend(4i32.to_be_bytes());
                    raw.extend(value.to_be_bytes());
                }
                None => raw.extend((-1i32).to_be_bytes()),
            }
        }
        assert_eq!(
            decode(&Type::INT4_ARRAY, &raw).unwrap(),
            Value::Array(vec![
                Value::Array(vec![Value::Int(1), Value::Null]),
                Value::Array(vec![Value::Int(3), Value::Int(4)]),
            ])
        );

        let mut empty = Vec::new();
        empty.extend(0i32.to_be_bytes());
        empty.extend(0i32.to_be_bytes());
        empty.extend(oid::INT4.to_be_bytes());
        assert_eq!(
            decode(&Type::INT4_ARRAY, &empty).unwrap(),
            Value::Array(Vec::new())
        );
    }
}
