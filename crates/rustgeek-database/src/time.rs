//! Formatting of dates and times in their canonical text form.
//!
//! Drivers decode temporal columns into [`Value::Text`](crate::Value::Text) using
//! these helpers, so every database produces the same ISO 8601 strings, which
//! `chrono` and `time` parse directly.

use std::fmt::Write;
use std::time::{SystemTime, UNIX_EPOCH};

const MICROS_PER_SECOND: i64 = 1_000_000;
const MICROS_PER_DAY: i64 = 86_400 * MICROS_PER_SECOND;

/// Converts days since 1970-01-01 into a `(year, month, day)` civil date.
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Formats days since 1970-01-01 as `YYYY-MM-DD`.
///
/// ```
/// assert_eq!(rustgeek_database::time::format_date(20_444), "2025-12-22");
/// ```
pub fn format_date(days: i64) -> String {
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Formats microseconds since midnight as `HH:MM:SS`, followed by the fraction
/// of a second when it is not zero.
///
/// ```
/// assert_eq!(rustgeek_database::time::format_time(45_296_500_000), "12:34:56.5");
/// ```
pub fn format_time(micros: i64) -> String {
    let mut out = String::with_capacity(15);
    write_time(&mut out, micros);
    out
}

/// Formats microseconds since 1970-01-01 00:00:00 as
/// `YYYY-MM-DDTHH:MM:SS[.ffffff]`, with a `Z` suffix when `utc` is set.
///
/// ```
/// use rustgeek_database::time::format_timestamp;
///
/// assert_eq!(format_timestamp(1_797_948_026_374_583, true), "2026-12-22T14:00:26.374583Z");
/// assert_eq!(format_timestamp(0, false), "1970-01-01T00:00:00");
/// ```
pub fn format_timestamp(micros: i64, utc: bool) -> String {
    let days = micros.div_euclid(MICROS_PER_DAY);
    let mut out = format_date(days);
    out.push('T');
    write_time(&mut out, micros.rem_euclid(MICROS_PER_DAY));
    if utc {
        out.push('Z');
    }
    out
}

/// The current UTC time as `YYYYMMDDHHMMSS`, as used for migration versions.
pub fn compact_utc_now() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64);
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let second_of_day = seconds.rem_euclid(86_400);
    format!(
        "{year:04}{month:02}{day:02}{:02}{:02}{:02}",
        second_of_day / 3_600,
        second_of_day % 3_600 / 60,
        second_of_day % 60
    )
}

fn write_time(out: &mut String, micros: i64) {
    let seconds = micros / MICROS_PER_SECOND;
    let fraction = micros % MICROS_PER_SECOND;
    let _ = write!(
        out,
        "{:02}:{:02}:{:02}",
        seconds / 3_600,
        seconds % 3_600 / 60,
        seconds % 60
    );
    if fraction != 0 {
        let digits = format!("{fraction:06}");
        out.push('.');
        out.push_str(digits.trim_end_matches('0'));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(civil_from_days(10_957), (2000, 1, 1));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(format_date(-719_528), "0000-01-01");
    }

    #[test]
    fn formats_times() {
        assert_eq!(format_time(0), "00:00:00");
        assert_eq!(format_time(86_399_999_999), "23:59:59.999999");
        assert_eq!(format_time(1_000), "00:00:00.001");
        assert_eq!(format_timestamp(-1, true), "1969-12-31T23:59:59.999999Z");
    }

    #[test]
    fn formats_migration_versions() {
        let version = compact_utc_now();
        assert_eq!(version.len(), 14);
        assert!(version.bytes().all(|byte| byte.is_ascii_digit()));
    }
}
