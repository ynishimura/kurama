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

#[test]
fn data_result_dates_and_times_outside_the_calendar_say_so_in_the_cell() {
    assert_eq!(date_text(-1), "1969-12-31");
    assert_eq!(date_text(-719_528), "0000-01-01");
    assert_eq!(date_text(-719_529), "-0001-12-31");
    assert_eq!(
        date_text(i32::MAX),
        "ERROR: Cast error: Failed to convert 2147483647 to temporal for Date32"
    );
    assert_eq!(
        time_text(45_296_500_000, TimeUnit::Microsecond),
        "12:34:56.500"
    );
    assert_eq!(time_text(1, TimeUnit::Nanosecond), "00:00:00.000000001");
    assert_eq!(
        time_text(86_400_000_000, TimeUnit::Microsecond),
        "ERROR: Cast error: Failed to convert 86400000000 to temporal for Time64(µs)"
    );
    assert_eq!(
        timestamp_text(-1, TimeUnit::Microsecond),
        "1969-12-31T23:59:59.999999"
    );
    assert_eq!(
        timestamp_text(1_704_067_200_120, TimeUnit::Millisecond),
        "2024-01-01T00:00:00.120"
    );
    assert_eq!(
        timestamp_text(1_704_067_201, TimeUnit::Second),
        "2024-01-01T00:00:01"
    );
    assert_eq!(
        timestamp_text(i64::MAX, TimeUnit::Microsecond),
        "ERROR: Cast error: Failed to convert 9223372036854775807 to datetime for Timestamp(µs)"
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
