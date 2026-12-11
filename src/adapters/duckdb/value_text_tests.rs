//! The text of a value where it has a rule of its own: decimals, intervals,
//! dates and times, UUIDs. Every engine type is read end to end against the
//! pinned document in `engine_types_tests.rs`.

use super::*;

#[test]
fn data_result_decimal_text_keeps_every_digit_of_the_scale() {
    for (unscaled, scale, text) in [
        (-15, 1, "-1.5"),
        (500, 4, "0.0500"),
        (-1, 6, "-0.000001"),
        (0, 2, "0.00"),
        (0, 0, "0"),
        (-7, 0, "-7"),
        (5, 1, "0.5"),
        (-5, 1, "-0.5"),
        (i128::MIN, 0, "-170141183460469231731687303715884105728"),
        (12345, 5, "0.12345"),
        (123456, 5, "1.23456"),
    ] {
        assert_eq!(Decimal(unscaled, scale).to_string(), text);
    }
}

#[test]
fn data_result_interval_text_prints_only_the_parts_that_are_not_zero() {
    let text = |months, days, microseconds: i64| {
        Interval {
            months,
            days,
            nanoseconds: microseconds * 1_000,
        }
        .to_string()
    };
    assert_eq!(text(0, 0, 0), "0 secs");
    assert_eq!(text(12, 0, 0), "12 mons");
    assert_eq!(
        text(14, 3, 14_706_789_000),
        "14 mons 3 days 4 hours 5 mins 6.789000000 secs"
    );
    assert_eq!(text(0, -1, 0), "-1 days");
    assert_eq!(text(0, 0, 5_400_000_000), "1 hours 30 mins");
    assert_eq!(text(0, 0, 1), "0.000001000 secs");
    assert_eq!(
        text(-1, -1, -1_000_000),
        "-1 mons -1 days -1.000000000 secs"
    );
    assert_eq!(text(0, 0, -500_000), "-0.500000000 secs");
    assert_eq!(
        text(0, 0, -3_661_500_000),
        "-1 hours -1 mins -1.500000000 secs"
    );
}

/// Every date the engine stores has a year, a month and a day: the ISO year
/// numbering runs through 1 BC (`0000`) and past four digits with a sign.
#[test]
fn data_result_date_text_covers_every_year_the_engine_stores() {
    for (days, text) in [
        (0, "1970-01-01"),
        (-1, "1969-12-31"),
        (19_782, "2024-02-29"),
        // A year that 100 divides is a leap year only when 400 does too.
        (11_016, "2000-02-29"),
        (11_017, "2000-03-01"),
        (-25_509, "1900-02-28"),
        (-25_508, "1900-03-01"),
        (59, "1970-03-01"),
        (47_541, "2100-03-01"),
        (-719_162, "0001-01-01"),
        (-719_528, "0000-01-01"),
        (-719_529, "-0001-12-31"),
        (2_932_896, "9999-12-31"),
        (2_932_897, "+10000-01-01"),
        // The first and the last day the engine has.
        (-2_147_483_646, "-5877641-06-25"),
        (2_147_483_646, "+5881580-07-10"),
    ] {
        assert_eq!(date_text(days), text, "{days}");
    }
    assert_eq!(date_text(i32::MAX), "infinity");
    assert_eq!(date_text(-i32::MAX), "-infinity");
}

#[test]
fn data_result_time_text_keeps_the_fewest_fraction_digits_that_lose_nothing() {
    assert_eq!(time_text(0, TimeUnit::Microsecond), "00:00:00");
    assert_eq!(
        time_text(45_296_500_000, TimeUnit::Microsecond),
        "12:34:56.500"
    );
    assert_eq!(
        time_text(86_399_999_999, TimeUnit::Microsecond),
        "23:59:59.999999"
    );
    assert_eq!(time_text(1, TimeUnit::Nanosecond), "00:00:00.000000001");
    // The engine's last time of a day.
    assert_eq!(time_text(86_400_000_000, TimeUnit::Microsecond), "24:00:00");
    // No file should hold these, and none of them is worth a panic.
    assert_eq!(time_text(-1, TimeUnit::Microsecond), "-1:59:59.999999");
    assert_eq!(
        time_text(i64::MAX, TimeUnit::Microsecond),
        "2562047788:00:54.775807"
    );
    assert_eq!(
        time_text(i64::MIN, TimeUnit::Nanosecond),
        "-2562048:12:43.145224192"
    );
}

/// The offset is stored subtracted from 15:59:59, below the microseconds.
#[test]
fn data_result_zoned_time_text_keeps_its_offset() {
    let bits = |microseconds: u64, offset: i64| microseconds << 24 | (57_599 - offset) as u64;
    assert_eq!(
        zoned_time_text(bits(45_296_000_000, 9 * 3_600)),
        "12:34:56+09:00"
    );
    assert_eq!(
        zoned_time_text(bits(3_723_500_000, -(3 * 3_600 + 1_800))),
        "01:02:03.500-03:30"
    );
    assert_eq!(zoned_time_text(bits(0, 0)), "00:00:00+00:00");
    assert_eq!(zoned_time_text(bits(0, 57_599)), "00:00:00+15:59:59");
    assert_eq!(
        zoned_time_text(bits(86_400_000_000, -57_599)),
        "24:00:00-15:59:59"
    );
}

#[test]
fn data_result_timestamp_text_is_the_date_a_t_and_the_time() {
    let text = |value, unit| timestamp_text(value, unit, false);
    assert_eq!(
        text(-1, TimeUnit::Microsecond),
        "1969-12-31T23:59:59.999999"
    );
    assert_eq!(
        text(1_704_067_200_120, TimeUnit::Millisecond),
        "2024-01-01T00:00:00.120"
    );
    assert_eq!(text(1_704_067_201, TimeUnit::Second), "2024-01-01T00:00:01");
    assert_eq!(
        text(1_704_067_200_123_456_789, TimeUnit::Nanosecond),
        "2024-01-01T00:00:00.123456789"
    );
    // The two infinities are the same numbers in every unit.
    for unit in [
        TimeUnit::Second,
        TimeUnit::Millisecond,
        TimeUnit::Microsecond,
        TimeUnit::Nanosecond,
    ] {
        assert_eq!(text(i64::MAX, unit), "infinity");
        assert_eq!(text(-i64::MAX, unit), "-infinity");
        assert_eq!(timestamp_text(-i64::MAX, unit, true), "-infinity");
    }
    // The number below them is a date like any other.
    assert_eq!(
        text(i64::MIN, TimeUnit::Nanosecond),
        "1677-09-21T00:12:43.145224192"
    );
    // The last microsecond the engine has, past the year 262142.
    assert_eq!(
        text(i64::MAX - 1, TimeUnit::Microsecond),
        "+294247-01-10T04:00:54.775806"
    );
    // A TIMESTAMP WITH TIME ZONE is an instant, in UTC.
    assert_eq!(
        timestamp_text(1_709_210_096_123_456, TimeUnit::Microsecond, true),
        "2024-02-29T12:34:56.123456Z"
    );
    assert_eq!(
        timestamp_text(i64::MAX, TimeUnit::Microsecond, true),
        "infinity"
    );
}

#[test]
fn data_result_uuid_text_restores_the_bit_the_engine_flips() {
    assert_eq!(
        Uuid(0, 1).to_string(),
        "00000000-0000-0000-0000-000000000001"
    );
    assert_eq!(
        Uuid(0x1234_5678_9abc_def0, 0x0fed_cba9_8765_4321).to_string(),
        "12345678-9abc-def0-0fed-cba987654321"
    );
}
