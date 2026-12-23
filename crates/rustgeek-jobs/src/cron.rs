use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Why a cron expression was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronError {
    expression: String,
    reason: String,
}

impl fmt::Display for CronError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid cron expression `{}`: {}",
            self.expression, self.reason
        )
    }
}

impl std::error::Error for CronError {}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// Far enough to reach the next 29 February from any date.
const SEARCH_DAYS: u64 = 366 * 9;

/// A schedule written as `minute hour day-of-month month day-of-week`, in UTC.
///
/// Fields accept `*`, values, ranges (`1-5`), steps (`*/15`, `8-18/2`), lists
/// (`1,15`) and, for months and weekdays, names (`jan`, `mon-fri`). Sunday is
/// `0` or `7`. When both day fields are restricted, a day matching either one
/// runs, as in Unix cron. `@hourly`, `@daily`, `@weekly`, `@monthly` and
/// `@yearly` are shorthands.
///
/// ```
/// use std::time::{Duration, UNIX_EPOCH};
///
/// use rustgeek_jobs::Cron;
///
/// let nightly = Cron::parse("30 2 * * *")?;
/// let next = nightly.next_after(UNIX_EPOCH).unwrap();
/// assert_eq!(next, UNIX_EPOCH + Duration::from_secs(2 * 3600 + 30 * 60));
/// # Ok::<_, rustgeek_jobs::CronError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cron {
    // One bit per allowed value.
    minutes: u64,
    hours: u64,
    days: u64,
    months: u64,
    weekdays: u64,
    any_day: bool,
    any_weekday: bool,
}

impl Cron {
    /// Reads an expression.
    pub fn parse(expression: &str) -> Result<Self, CronError> {
        let error = |reason: String| CronError {
            expression: expression.to_owned(),
            reason,
        };
        let expanded = match expression.trim() {
            "@hourly" => "0 * * * *",
            "@daily" => "0 0 * * *",
            "@weekly" => "0 0 * * 0",
            "@monthly" => "0 0 1 * *",
            "@yearly" => "0 0 1 1 *",
            other => other,
        };
        let fields: Vec<&str> = expanded.split_whitespace().collect();
        let [minute, hour, day, month, weekday] = fields[..] else {
            return Err(error(format!("expected 5 fields, found {}", fields.len())));
        };

        let mut weekdays = field(weekday, 0, 7, &WEEKDAYS).map_err(error)?;
        // Both 0 and 7 are Sunday.
        if weekdays & (1 << 7) != 0 {
            weekdays |= 1;
        }
        let cron = Self {
            minutes: field(minute, 0, 59, &[]).map_err(error)?,
            hours: field(hour, 0, 23, &[]).map_err(error)?,
            days: field(day, 1, 31, &[]).map_err(error)?,
            months: field(month, 1, 12, &MONTHS).map_err(error)?,
            weekdays,
            any_day: day.starts_with('*'),
            any_weekday: weekday.starts_with('*'),
        };
        if cron.next_after(UNIX_EPOCH).is_none() {
            return Err(error("no date ever matches".to_owned()));
        }
        Ok(cron)
    }

    /// The first matching minute after `time`.
    pub fn next_after(&self, time: SystemTime) -> Option<SystemTime> {
        let seconds = time.duration_since(UNIX_EPOCH).ok()?.as_secs();
        let start = seconds / 60 + 1;
        let first_day = start / (24 * 60);
        for day in first_day..first_day + SEARCH_DAYS {
            if !self.matches_day(day) {
                continue;
            }
            let from = if day == first_day {
                start % (24 * 60)
            } else {
                0
            };
            let found = (from..24 * 60)
                .find(|minute| has(self.hours, minute / 60) && has(self.minutes, minute % 60));
            if let Some(minute) = found {
                let seconds = (day * 24 * 60 + minute) * 60;
                return UNIX_EPOCH.checked_add(Duration::from_secs(seconds));
            }
        }
        None
    }

    /// Whether the day, counted from 1970-01-01, is scheduled.
    fn matches_day(&self, day: u64) -> bool {
        let (month, day_of_month) = month_and_day(day);
        // 1970-01-01 was a Thursday.
        let weekday = (day + 4) % 7;
        let by_date = has(self.days, day_of_month);
        let by_weekday = has(self.weekdays, weekday);
        has(self.months, month)
            && if self.any_day || self.any_weekday {
                by_date && by_weekday
            } else {
                by_date || by_weekday
            }
    }
}

fn has(set: u64, value: u64) -> bool {
    set & (1 << value) != 0
}

/// The Gregorian month and day of a day counted from 1970-01-01
/// (Howard Hinnant's `civil_from_days`).
fn month_and_day(day: u64) -> (u64, u64) {
    let day_of_era = (day + 719_468) % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    // Months counted from March, so that the leap day is last.
    let shifted = (5 * day_of_year + 2) / 153;
    let day_of_month = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    (month, day_of_month)
}

/// The set of values a field allows. `names[0]` stands for `min`.
fn field(text: &str, min: u64, max: u64, names: &[&str]) -> Result<u64, String> {
    let value = |text: &str| -> Result<u64, String> {
        let named = names
            .iter()
            .position(|name| text.eq_ignore_ascii_case(name))
            .map(|index| min + index as u64);
        named
            .or_else(|| text.parse().ok())
            .filter(|value| (min..=max).contains(value))
            .ok_or_else(|| format!("`{text}` is not between {min} and {max}"))
    };

    let mut set = 0;
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => {
                let step: usize = step
                    .parse()
                    .ok()
                    .filter(|step| *step > 0)
                    .ok_or_else(|| format!("invalid step in `{part}`"))?;
                (range, Some(step))
            }
            None => (part, None),
        };
        let (first, last) = if range == "*" {
            (min, max)
        } else if let Some((first, last)) = range.split_once('-') {
            (value(first)?, value(last)?)
        } else {
            let first = value(range)?;
            // `5/10` means from 5 to the end.
            (first, if step.is_some() { max } else { first })
        };
        if first > last {
            return Err(format!("`{part}` counts backwards"));
        }
        for allowed in (first..=last).step_by(step.unwrap_or(1)) {
            set |= 1 << allowed;
        }
    }
    Ok(set)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Days since 1970-01-01.
    const fn at(day: u64, hour: u64, minute: u64) -> u64 {
        (day * 24 * 60 + hour * 60 + minute) * 60
    }

    fn next(expression: &str, after: u64) -> u64 {
        let time = UNIX_EPOCH + Duration::from_secs(after);
        let next = Cron::parse(expression).unwrap().next_after(time).unwrap();
        next.duration_since(UNIX_EPOCH).unwrap().as_secs()
    }

    #[test]
    fn dates() {
        assert_eq!(month_and_day(0), (1, 1));
        // 2024-02-29 and 2024-03-01.
        assert_eq!(month_and_day(19_782), (2, 29));
        assert_eq!(month_and_day(19_783), (3, 1));
        // 2026-12-31 and 2027-01-01.
        assert_eq!(month_and_day(20_818), (12, 31));
        assert_eq!(month_and_day(20_819), (1, 1));
    }

    #[test]
    fn finds_the_next_minute() {
        assert_eq!(next("* * * * *", 0), 60);
        assert_eq!(next("* * * * *", 59), 60);
        assert_eq!(next("*/15 * * * *", at(0, 0, 15)), at(0, 0, 30));
        assert_eq!(next("0 9-17/4 * * *", at(0, 13, 0)), at(0, 17, 0));
        assert_eq!(next("0 9-17/4 * * *", at(0, 17, 0)), at(1, 9, 0));
        assert_eq!(next("5,10 1 * * *", at(0, 1, 5)), at(0, 1, 10));
        assert_eq!(next("50/5 * * * *", at(0, 0, 55)), at(0, 1, 50));
    }

    #[test]
    fn matches_calendar_fields() {
        // 1970-01-04 was the first Sunday.
        assert_eq!(next("0 0 * * sun", 0), at(3, 0, 0));
        assert_eq!(next("0 0 * * 7", 0), at(3, 0, 0));
        assert_eq!(next("0 0 * * MON-FRI", at(1, 0, 0)), at(4, 0, 0));
        assert_eq!(next("@monthly", 0), at(31, 0, 0));
        assert_eq!(next("0 0 1 feb *", 0), at(31, 0, 0));
        // 2028-02-29.
        assert_eq!(next("0 0 29 2 *", at(20_819, 0, 0)), at(21_243, 0, 0));
        // Either day field, when both are restricted.
        assert_eq!(next("0 0 10 * sun", 0), at(3, 0, 0));
        assert_eq!(next("0 0 2 * sun", 0), at(1, 0, 0));
        // Both, when one starts with `*`.
        assert_eq!(next("0 0 */10 * sun", 0), at(10, 0, 0));
    }

    #[test]
    fn rejects_bad_expressions() {
        for expression in [
            "",
            "* * * *",
            "60 * * * *",
            "* 24 * * *",
            "* * 0 * *",
            "* * * 13 *",
            "* * * * 8",
            "*/0 * * * *",
            "5-1 * * * *",
            "a * * * *",
            "0 0 30 2 *",
        ] {
            assert!(Cron::parse(expression).is_err(), "{expression}");
        }
    }
}
