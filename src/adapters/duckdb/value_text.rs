//! The text of a value where it has a rule of its own: a decimal's digits, a
//! UUID, a date, a time, a timestamp and an interval, as `kurama data` has
//! always printed them.
use super::engine_type::TimeUnit;
use chrono::{DateTime, NaiveTime};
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

/// What stands in a cell whose date or time is outside what a calendar date
/// can express here (the engine's `infinity`, or a year past 262142): the
/// text the Arrow reader left there.
fn cast_error(value: impl fmt::Display, kind: &str, ty: impl fmt::Display) -> String {
    format!("ERROR: Cast error: Failed to convert {value} to {kind} for {ty}")
}

pub(super) fn date_text(days: i32) -> String {
    match DateTime::from_timestamp(i64::from(days) * 86_400, 0) {
        Some(date) => format!("{:?}", date.naive_utc().date()),
        None => cast_error(days, "temporal", "Date32"),
    }
}

/// How many of a unit make a second.
fn per_second(unit: TimeUnit) -> i64 {
    match unit {
        TimeUnit::Second => 1,
        TimeUnit::Millisecond => 1_000,
        TimeUnit::Microsecond => 1_000_000,
        TimeUnit::Nanosecond => 1_000_000_000,
    }
}

pub(super) fn time_text(value: i64, unit: TimeUnit) -> String {
    let per_second = per_second(unit);
    let time = u32::try_from(value / per_second).ok().and_then(|seconds| {
        let nanoseconds = u32::try_from(value % per_second * (1_000_000_000 / per_second)).ok()?;
        NaiveTime::from_num_seconds_from_midnight_opt(seconds, nanoseconds)
    });
    match time {
        Some(time) => format!("{time:?}"),
        None => cast_error(value, "temporal", format_args!("Time64({unit})")),
    }
}

pub(super) fn timestamp_text(value: i64, unit: TimeUnit) -> String {
    let per_second = per_second(unit);
    let nanoseconds = value.rem_euclid(per_second) * (1_000_000_000 / per_second);
    match DateTime::from_timestamp(value.div_euclid(per_second), nanoseconds as u32) {
        Some(timestamp) => format!("{:?}", timestamp.naive_utc()),
        None => cast_error(value, "datetime", format_args!("Timestamp({unit})")),
    }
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
