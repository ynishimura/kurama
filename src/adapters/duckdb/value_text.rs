//! The text of a value where it has a rule of its own: a decimal's digits, a
//! UUID, a date, a time, a timestamp and an interval.
use super::engine_type::TimeUnit;
use std::fmt::{self, Write as _};

/// An unscaled integer and how many of its digits are the fraction.
pub(super) struct Decimal(pub(super) i128, pub(super) u8);

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(unscaled, scale) = *self;
        let scale = usize::from(scale);
        let digits = unscaled.unsigned_abs().to_string();
        if scale == 0 {
            return write!(f, "{unscaled}");
        }
        if unscaled < 0 {
            f.write_char('-')?;
        }
        if digits.len() > scale {
            let (whole, fraction) = digits.split_at(digits.len() - scale);
            write!(f, "{whole}.{fraction}")
        } else {
            write!(f, "0.{digits:0>scale$}")
        }
    }
}

pub(super) struct Uuid(pub(super) u64, pub(super) u64);

impl fmt::Display for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(upper, lower) = *self;
        write!(
            f,
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            upper >> 32,
            (upper >> 16) & 0xffff,
            upper & 0xffff,
            lower >> 48,
            lower & 0xffff_ffff_ffff
        )
    }
}

/// The year, month and day of a count of days from 1970-01-01, in the
/// proleptic Gregorian calendar, for every year the engine can store.
fn civil_date(days: i64) -> (i64, i64, i64) {
    // Days since 0000-03-01, in 400-year eras that all have the same length.
    let days = days + 719_468;
    let (era, day_of_era) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    (year_of_era + era * 400 + i64::from(month <= 2), month, day)
}

/// An ISO 8601 date: four digits for a year from 0 to 9999, and a sign with
/// at least four digits for any other, as the calendar year (1 BC is `0000`).
struct Date(i64);

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (year, month, day) = civil_date(self.0);
        if (0..=9_999).contains(&year) {
            write!(f, "{year:04}-{month:02}-{day:02}")
        } else {
            write!(f, "{year:+05}-{month:02}-{day:02}")
        }
    }
}

/// A time of day, `12:34:56`, with the fraction of a second in three, six or
/// nine digits, whichever is the fewest that lose nothing. The engine's last
/// time of a day is `24:00:00`.
struct TimeOfDay {
    seconds: i64,
    nanoseconds: i64,
}

impl TimeOfDay {
    /// Of a count of `unit`s since midnight. It divides before it multiplies,
    /// so no count overflows, whatever a file claims to store.
    fn of(count: i64, unit: TimeUnit) -> Self {
        let per_second = 1_000_000_000 / nanoseconds_per(unit);
        Self {
            seconds: count.div_euclid(per_second),
            nanoseconds: count.rem_euclid(per_second) * nanoseconds_per(unit),
        }
    }
}

impl fmt::Display for TimeOfDay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            seconds,
            nanoseconds,
        } = *self;
        write!(
            f,
            "{:02}:{:02}:{:02}",
            seconds.div_euclid(3_600),
            seconds.rem_euclid(3_600) / 60,
            seconds.rem_euclid(60)
        )?;
        match nanoseconds {
            0 => Ok(()),
            _ if nanoseconds % 1_000_000 == 0 => write!(f, ".{:03}", nanoseconds / 1_000_000),
            _ if nanoseconds % 1_000 == 0 => write!(f, ".{:06}", nanoseconds / 1_000),
            _ => write!(f, ".{nanoseconds:09}"),
        }
    }
}

/// The engine's name for its two values outside the calendar, which every
/// date and timestamp type stores as its largest number and that negated.
fn name_infinity<T: Copy + PartialEq + std::ops::Neg<Output = T>>(
    value: T,
    largest: T,
) -> Option<&'static str> {
    if value == largest {
        Some("infinity")
    } else if value == -largest {
        Some("-infinity")
    } else {
        None
    }
}

pub(super) fn date_text(days: i32) -> String {
    match name_infinity(days, i32::MAX) {
        Some(name) => name.into(),
        None => Date(i64::from(days)).to_string(),
    }
}

fn nanoseconds_per(unit: TimeUnit) -> i64 {
    match unit {
        TimeUnit::Second => 1_000_000_000,
        TimeUnit::Millisecond => 1_000_000,
        TimeUnit::Microsecond => 1_000,
        TimeUnit::Nanosecond => 1,
    }
}

pub(super) fn time_text(count: i64, unit: TimeUnit) -> String {
    TimeOfDay::of(count, unit).to_string()
}

/// A TIME WITH TIME ZONE packs its microseconds above its offset, and stores
/// the offset subtracted from the largest one there is. The time is printed
/// as it was written, with the offset it was written in.
pub(super) fn zoned_time_text(bits: u64) -> String {
    const LARGEST_OFFSET: i64 = 16 * 60 * 60 - 1;
    let offset = LARGEST_OFFSET - (bits & 0xff_ffff) as i64;
    let (sign, offset) = (if offset < 0 { '-' } else { '+' }, offset.abs());
    let mut text = format!(
        "{}{sign}{:02}:{:02}",
        TimeOfDay::of((bits >> 24) as i64, TimeUnit::Microsecond),
        offset / 3_600,
        offset / 60 % 60
    );
    if offset % 60 != 0 {
        let _ = write!(text, ":{:02}", offset % 60);
    }
    text
}

/// `2024-02-29T12:34:56.500`-style text of a count of `unit`s since 1970. A
/// TIMESTAMP WITH TIME ZONE is an instant, printed in UTC with `Z`: the engine
/// has no other zone without its ICU extension.
pub(super) fn timestamp_text(count: i64, unit: TimeUnit, zoned: bool) -> String {
    if let Some(name) = name_infinity(count, i64::MAX) {
        return name.into();
    }
    let per_day = 86_400 * (1_000_000_000 / nanoseconds_per(unit));
    format!(
        "{}T{}{}",
        Date(count.div_euclid(per_day)),
        TimeOfDay::of(count.rem_euclid(per_day), unit),
        if zoned { "Z" } else { "" }
    )
}

/// Months, days and the rest in nanoseconds, each printed only when it is
/// not zero: `14 mons 3 days 4 hours 5 mins 6.789000000 secs`.
pub(super) struct Interval {
    pub(super) months: i32,
    pub(super) days: i32,
    pub(super) nanoseconds: i64,
}

impl fmt::Display for Interval {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            months,
            days,
            nanoseconds,
        } = *self;
        if months == 0 && days == 0 && nanoseconds == 0 {
            return f.write_str("0 secs");
        }
        let seconds = nanoseconds / 1_000_000_000;
        let minutes = seconds / 60;
        let hours = minutes / 60;
        let (seconds, minutes) = (seconds - minutes * 60, minutes - hours * 60);
        let fraction = nanoseconds % 1_000_000_000;
        let mut separator = "";
        let mut part = |f: &mut fmt::Formatter<'_>, value: i64, name: &str| {
            if value == 0 {
                return Ok(());
            }
            write!(f, "{separator}{value} {name}")?;
            separator = " ";
            Ok(())
        };
        part(f, i64::from(months), "mons")?;
        part(f, i64::from(days), "days")?;
        part(f, hours, "hours")?;
        part(f, minutes, "mins")?;
        if seconds != 0 || fraction != 0 {
            let sign = if seconds < 0 || fraction < 0 { "-" } else { "" };
            write!(
                f,
                "{separator}{sign}{}.{:09} secs",
                seconds.abs(),
                fraction.abs()
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "value_text_tests.rs"]
mod tests;
