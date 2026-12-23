//! UTC instants and signed intervals for credentials, cache entries and audit records.
//! Clock reads and the two uses of local calendar dates live outside the domain.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use std::fmt::{self, Write};
use std::ops::{Add, Sub};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const NANOS: i128 = 1_000_000_000;
const DAY: i64 = 86_400;

/// The fields are in sort order. An explicit :60 sorts after every fraction
/// of :59, which shares its Unix second, and before the following minute.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timestamp {
    seconds: i64,
    leap: bool,
    nanos: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TimeDelta(i128);

impl TimeDelta {
    pub const ZERO: Self = Self(0);

    pub const fn seconds(seconds: i64) -> Self {
        Self(seconds as i128 * NANOS)
    }

    pub const fn minutes(minutes: i64) -> Self {
        Self(minutes as i128 * 60 * NANOS)
    }

    #[cfg(test)]
    pub const fn hours(hours: i64) -> Self {
        Self(hours as i128 * 3600 * NANOS)
    }

    pub const fn days(days: i64) -> Self {
        Self(days as i128 * DAY as i128 * NANOS)
    }

    pub const fn microseconds(micros: i64) -> Self {
        Self(micros as i128 * 1000)
    }

    pub fn num_seconds(self) -> i64 {
        (self.0 / NANOS) as i64
    }

    pub fn num_minutes(self) -> i64 {
        (self.0 / (60 * NANOS)) as i64
    }

    pub fn num_hours(self) -> i64 {
        (self.0 / (3600 * NANOS)) as i64
    }
}

impl Add<TimeDelta> for Timestamp {
    type Output = Self;

    fn add(self, delta: TimeDelta) -> Self {
        self.shift(delta.0)
    }
}

impl Sub<TimeDelta> for Timestamp {
    type Output = Self;

    fn sub(self, delta: TimeDelta) -> Self {
        self.shift(-delta.0)
    }
}

impl Sub for Timestamp {
    type Output = TimeDelta;

    fn sub(self, other: Self) -> TimeDelta {
        // Only count a leap second explicitly present in either operand.
        let difference = self.posix_nanos() - other.posix_nanos();
        if other.leap && self.seconds > other.seconds {
            TimeDelta(difference + NANOS)
        } else if self.leap && self.seconds < other.seconds {
            TimeDelta(difference - NANOS)
        } else {
            TimeDelta(difference)
        }
    }
}

impl From<SystemTime> for Timestamp {
    fn from(time: SystemTime) -> Self {
        match time.duration_since(UNIX_EPOCH) {
            Ok(elapsed) => Self::from_nanos(elapsed.as_nanos() as i128),
            Err(error) => Self::from_nanos(-(error.duration().as_nanos() as i128)),
        }
    }
}

impl From<Timestamp> for SystemTime {
    fn from(time: Timestamp) -> Self {
        let unix = time.posix_nanos();
        let ns = unix.abs();
        let elapsed = Duration::new((ns / NANOS) as u64, (ns % NANOS) as u32);
        if unix < 0 {
            UNIX_EPOCH - elapsed
        } else {
            UNIX_EPOCH + elapsed
        }
    }
}

impl Timestamp {
    pub const UNIX_EPOCH: Self = Self {
        seconds: 0,
        leap: false,
        nanos: 0,
    };

    pub fn from_timestamp(seconds: i64, nanos: u32) -> Option<Self> {
        if nanos >= 1_000_000_000 {
            return None;
        }
        Self {
            seconds,
            leap: false,
            nanos,
        }
        .in_range()
    }

    fn from_nanos(ns: i128) -> Self {
        Self {
            seconds: ns.div_euclid(NANOS) as i64,
            leap: false,
            nanos: ns.rem_euclid(NANOS) as u32,
        }
    }

    fn posix_nanos(self) -> i128 {
        (i128::from(self.seconds) + i128::from(self.leap)) * NANOS + i128::from(self.nanos)
    }

    fn shift(self, delta: i128) -> Self {
        let mut ns = self.posix_nanos() + delta;
        if self.leap {
            let fraction = i128::from(self.nanos) + delta;
            if (0..NANOS).contains(&fraction) {
                return Self {
                    nanos: fraction as u32,
                    ..self
                };
            }
            if fraction >= NANOS {
                ns -= NANOS;
            }
        }
        Self::from_nanos(ns)
    }

    /// Preserve the supported year range for binary database values and SDK inputs.
    pub fn in_range(self) -> Option<Self> {
        let day = self.seconds.div_euclid(DAY);
        (unix_days(-262143, 1, 1)..unix_days(262143, 1, 1))
            .contains(&day)
            .then_some(self)
    }

    pub fn unix_seconds(self) -> i64 {
        self.seconds
    }

    pub fn unix_micros(self) -> i128 {
        self.posix_nanos().div_euclid(1000)
    }

    pub fn is_within(self, since: Self, interval: Duration) -> bool {
        (0..interval.as_nanos() as i128).contains(&(self - since).0)
    }

    /// Parse a zoned timestamp. Old cache entries use Z with 0, 3, 6 or 9
    /// fractional digits. Extra precision from external inputs is truncated.
    pub fn parse_rfc3339(text: &str) -> Option<Self> {
        if !text.is_ascii() {
            return None;
        }
        let (date, rest) = text.split_at_checked(10)?;
        let (time, suffix) = rest.strip_prefix(['T', 't', ' '])?.split_at_checked(8)?;
        let (year, date) = date.split_once('-')?;
        let (month, day) = date.split_once('-')?;
        let (hour, time) = time.split_once(':')?;
        let (minute, second) = time.split_once(':')?;
        let (year, month, day) = (digits(year, 4)?, digits(month, 2)?, digits(day, 2)?);
        let (hour, minute, second) = (digits(hour, 2)?, digits(minute, 2)?, digits(second, 2)?);
        let days = unix_days(year, month, day);
        if civil_date(days) != (year, month, day) || hour > 23 || minute > 59 || second > 60 {
            return None;
        }
        let mut nanos = 0;
        let zone = if let Some(rest) = suffix.strip_prefix('.') {
            let len = rest.bytes().take_while(u8::is_ascii_digit).count();
            let precision = len.min(9);
            nanos = rest[..precision].parse::<u32>().ok()? * 10_u32.pow(9 - precision as u32);
            &rest[len..]
        } else {
            suffix
        };
        let offset = match zone {
            "Z" | "z" => 0,
            _ => {
                let (sign, offset) = zone.split_at_checked(1)?;
                let (h, m) = offset.split_once(':')?;
                let (h, m) = (digits(h, 2)?, digits(m, 2)?);
                if h > 23 || m > 59 {
                    return None;
                }
                let seconds = h * 3600 + m * 60;
                match sign {
                    "+" => seconds,
                    "-" => -seconds,
                    _ => return None,
                }
            }
        };
        Self {
            seconds: days * DAY + hour * 3600 + minute * 60 + second.min(59) - offset,
            leap: second == 60,
            nanos,
        }
        .in_range()
    }

    pub fn date(self) -> String {
        let (year, month, day) = civil_date(self.unix_seconds().div_euclid(DAY));
        match year {
            0..=9999 => format!("{year:04}-{month:02}-{day:02}"),
            _ => format!("{year:+05}-{month:02}-{day:02}"),
        }
    }

    pub fn clock_time(self) -> String {
        let s = self.unix_seconds().rem_euclid(DAY);
        format!(
            "{:02}:{:02}:{:02}",
            s / 3600,
            s / 60 % 60,
            s % 60 + i64::from(self.leap)
        )
    }

    fn render(self, separator: char, precision: Option<u32>, zone: &str) -> String {
        let mut result = self.date();
        result.push(separator);
        result.push_str(&self.clock_time());
        let nanos = self.nanos;
        let digits = precision.unwrap_or(match nanos {
            0 => 0,
            n if n.is_multiple_of(1_000_000) => 3,
            n if n.is_multiple_of(1000) => 6,
            _ => 9,
        });
        if digits > 0 {
            let fraction = nanos / 10_u32.pow(9 - digits);
            write!(result, ".{fraction:0width$}", width = digits as usize).unwrap();
        }
        result.push_str(zone);
        result
    }

    pub fn utc_seconds(self) -> String {
        self.render('T', Some(0), "Z")
    }

    pub fn utc_millis(self) -> String {
        self.render('T', Some(3), "Z")
    }

    pub fn utc_micros(self) -> String {
        self.render('T', Some(6), "Z")
    }

    pub fn to_rfc3339(self) -> String {
        self.render('T', None, "+00:00")
    }
}

fn digits(field: &str, width: usize) -> Option<i64> {
    if field.len() != width || !field.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    field.parse().ok()
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render(' ', None, " UTC"))
    }
}

impl fmt::Debug for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render('T', None, "Z"))
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.render('T', None, "Z"))
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::parse_rfc3339(&String::deserialize(deserializer)?)
            .ok_or_else(|| de::Error::custom("invalid RFC 3339 timestamp"))
    }
}

// Gregorian calendar arithmetic following Howard Hinnant's civil calendar
// algorithms. Starting each year in March puts the leap day at the end.
// 1970-01-01 is 719468 days after 0000-03-01. Each 400 years repeat exactly.
fn unix_days(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let march_month = if month > 2 { month - 3 } else { month + 9 };
    365 * year + year.div_euclid(4) - year.div_euclid(100)
        + year.div_euclid(400)
        + (153 * march_month + 2) / 5
        + day
        - 1
        - 719_468
}

fn civil_date(day: i64) -> (i64, i64, i64) {
    let day = day + 719_468;
    let cycle = day.div_euclid(146_097);
    let d = day.rem_euclid(146_097);
    let year = (d - d / 1460 + d / 36524 - d / 146096) / 365;
    let ordinal = d - (365 * year + year / 4 - year / 100);
    let march_month = (5 * ordinal + 2) / 153;
    let date = ordinal - (153 * march_month + 2) / 5 + 1;
    let month = if march_month < 10 {
        march_month + 3
    } else {
        march_month - 9
    };
    (400 * cycle + year + i64::from(month <= 2), month, date)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_and_fraction_cross_the_unix_epoch() {
        let before = Timestamp::parse_rfc3339("1970-01-01T00:59:59.999999999+01:00").unwrap();
        assert_eq!(before, Timestamp::from_timestamp(-1, 999_999_999).unwrap());
        assert_eq!(before.to_rfc3339(), "1969-12-31T23:59:59.999999999+00:00");
        assert_eq!(before.utc_micros(), "1969-12-31T23:59:59.999999Z");
        assert_eq!(before.utc_millis(), "1969-12-31T23:59:59.999Z");
        assert_eq!(
            SystemTime::from(before),
            UNIX_EPOCH - Duration::from_nanos(1)
        );
        assert_eq!(Timestamp::from(SystemTime::from(before)), before);
        assert_eq!(before.unix_micros(), -1);
    }

    #[test]
    fn formatting_preserves_the_wire_and_shell_formats() {
        for fraction in ["", ".001", ".123400", ".000000001"] {
            let wire = format!("2000-02-29T00:00:00{fraction}Z");
            let at =
                Timestamp::parse_rfc3339(&format!("2000-02-28T20:30:00{fraction}-03:30")).unwrap();
            assert_eq!(serde_json::to_value(at).unwrap(), wire);
            assert_eq!(at.to_string(), format!("2000-02-29 00:00:00{fraction} UTC"));
            assert_eq!(at.utc_seconds(), "2000-02-29T00:00:00Z");
        }
    }

    #[test]
    fn leap_second_sorts_between_its_neighbors_and_survives_serde() {
        let wire = "2016-12-31T23:59:60.125Z";
        let at: Timestamp = serde_json::from_value(serde_json::json!(wire)).unwrap();
        let before = Timestamp::parse_rfc3339("2016-12-31T23:59:59.125Z").unwrap();
        let after = Timestamp::parse_rfc3339("2017-01-01T00:00:00.125Z").unwrap();
        assert!(before < at && at < after);
        assert_eq!(at - before, TimeDelta::seconds(1));
        assert_eq!(after - at, TimeDelta::seconds(1));
        assert_eq!(at - TimeDelta::seconds(1), before);
        assert_eq!(at + TimeDelta::seconds(1), after);
        assert_eq!(serde_json::to_value(at).unwrap(), wire);
    }

    #[test]
    fn rejects_invalid_dates_times_and_offsets() {
        for text in [
            "1900-02-29T00:00:00Z",
            "2100-02-29T00:00:00Z",
            "2024-02-30T12:00:00Z",
            "2024-02-29T23:59:61Z",
            "2024-00-01T00:00:00Z",
            "2024-01-01T24:00:00Z",
            "2024-01-01T00:00:00.Z",
            "2024-01-01T00:00:00+24:00",
            "2024-01-01T00:00:00+00:60",
            "2024-01-01T00:00:00",
            "2024-01-01T00:00:00Zx",
            "2024-01-01T00:00:00.あZ",
        ] {
            assert!(Timestamp::parse_rfc3339(text).is_none(), "{text}");
        }
        assert!(Timestamp::from_timestamp(i64::MAX, 0).is_none());
        assert!(Timestamp::from_timestamp(0, 1_000_000_000).is_none());
    }

    #[test]
    fn every_day_in_a_gregorian_cycle_round_trips() {
        for day in -146_097..=0 {
            let (year, month, date) = civil_date(day);
            assert_eq!(unix_days(year, month, date), day);
        }
    }
}
