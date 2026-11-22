// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Days to year, month and day, and the RFC 3339 timestamp of log lines.
//!
//! Everything is UTC in the proleptic Gregorian calendar. `SystemTime`
//! has no leap seconds, so neither has this file.

use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds in one day.
const DAY_SECONDS: i128 = 86_400;

/// The timestamp for any time before year 0.
const BEFORE_YEAR_0: [u8; 24] = *b"0000-01-01T00:00:00.000Z";

/// The timestamp for any time after year 9999.
const AFTER_YEAR_9999: [u8; 24] = *b"9999-12-31T23:59:59.999Z";

/// Turns a count of days since 1970-01-01 into (year, month, day).
///
/// Right for every `i64`: there is no input that overflows or panics.
/// Month is 1 to 12, day is 1 to 31. Year 0 is the year before year 1
/// (there is no "1 BC" here), and years before it are negative.
///
/// This is the well-known era-based algorithm: 400 years are always
/// 146 097 days.
pub(crate) fn civil_from_days(days: i64) -> (i64, u8, u8) {
    // All steps are done in i128. The input is at most 2^63 in size, so
    // no step below can overflow; the wrapping calls only say so to the
    // lints. Day 0 of an era is March 1 of a year divisible by 400.
    let shifted = i128::from(days).wrapping_add(719_468);
    let era = shifted.div_euclid(146_097);
    // Day of the era: 0 to 146 096.
    let doe = shifted.rem_euclid(146_097);
    // Year of the era: 0 to 399.
    let yoe = doe
        .wrapping_sub(doe.wrapping_div(1_460))
        .wrapping_add(doe.wrapping_div(36_524))
        .wrapping_sub(doe.wrapping_div(146_096))
        .wrapping_div(365);
    // Day of the year, counted from March 1: 0 to 365.
    let doy = doe.wrapping_sub(
        yoe.wrapping_mul(365)
            .wrapping_add(yoe.wrapping_div(4))
            .wrapping_sub(yoe.wrapping_div(100)),
    );
    // Month, counted from March: 0 to 11.
    let mp = doy.wrapping_mul(5).wrapping_add(2).wrapping_div(153);
    let day = doy
        .wrapping_sub(mp.wrapping_mul(153).wrapping_add(2).wrapping_div(5))
        .wrapping_add(1);
    let month = if mp < 10 {
        mp.wrapping_add(3)
    } else {
        mp.wrapping_sub(9)
    };
    let mut year = yoe.wrapping_add(era.wrapping_mul(400));
    if month <= 2 {
        year = year.wrapping_add(1);
    }
    (
        i64::try_from(year).unwrap_or(if year < 0 { i64::MIN } else { i64::MAX }),
        u8::try_from(month).unwrap_or(1),
        u8::try_from(day).unwrap_or(1),
    )
}

/// The RFC 3339 text of a time, in UTC with milliseconds:
/// `2026-11-21T15:36:02.123Z`. Always 24 ASCII bytes.
///
/// - Times before 1970 work.
/// - Parts of a millisecond are cut off, never rounded up.
/// - A time before year 0 gives `0000-01-01T00:00:00.000Z`; a time after
///   year 9999 gives `9999-12-31T23:59:59.999Z`. RFC 3339 has four-digit
///   years only, and a broken clock must still give a well-formed line.
pub(crate) fn rfc3339_millis(time: SystemTime) -> [u8; 24] {
    let (seconds, millis) = match time.duration_since(UNIX_EPOCH) {
        Ok(after) => (i128::from(after.as_secs()), after.subsec_millis()),
        Err(error) => {
            // `before` is how far the time lies before 1970. Round down:
            // 0.25 s before 1970 is second -1 plus 750 ms.
            let before = error.duration();
            let whole = i128::from(before.as_secs()).wrapping_neg();
            let nanos = before.subsec_nanos();
            if nanos == 0 {
                (whole, 0)
            } else {
                let rest = 1_000_000_000u32.saturating_sub(nanos);
                (whole.wrapping_sub(1), rest.wrapping_div(1_000_000))
            }
        }
    };
    rfc3339_from_unix(seconds, millis)
}

/// As [`rfc3339_millis`], from seconds since 1970 (rounded down) and the
/// milliseconds inside that second (0 to 999; larger values are cut to
/// their last three digits).
pub(crate) fn rfc3339_from_unix(seconds: i128, millis: u32) -> [u8; 24] {
    let days = seconds.div_euclid(DAY_SECONDS);
    // Second of the day: 0 to 86 399.
    let second_of_day = u64::try_from(seconds.rem_euclid(DAY_SECONDS)).unwrap_or(0);
    let days = match i64::try_from(days) {
        Ok(days) => days,
        Err(_) if days < 0 => return BEFORE_YEAR_0,
        Err(_) => return AFTER_YEAR_9999,
    };
    let (year, month, day) = civil_from_days(days);
    let year = match u64::try_from(year) {
        Ok(year) if year <= 9_999 => year,
        Ok(_) => return AFTER_YEAR_9999,
        Err(_) => return BEFORE_YEAR_0,
    };
    let hour = second_of_day.wrapping_div(3_600);
    let minute = second_of_day.wrapping_div(60).rem_euclid(60);
    let second = second_of_day.rem_euclid(60);
    let millis = u64::from(millis);
    let month = u64::from(month);
    let day = u64::from(day);
    [
        digit(year, 1_000),
        digit(year, 100),
        digit(year, 10),
        digit(year, 1),
        b'-',
        digit(month, 10),
        digit(month, 1),
        b'-',
        digit(day, 10),
        digit(day, 1),
        b'T',
        digit(hour, 10),
        digit(hour, 1),
        b':',
        digit(minute, 10),
        digit(minute, 1),
        b':',
        digit(second, 10),
        digit(second, 1),
        b'.',
        digit(millis, 100),
        digit(millis, 10),
        digit(millis, 1),
        b'Z',
    ]
}

/// The ASCII digit of `value` at the decimal place `place` (1, 10, 100, ...).
fn digit(value: u64, place: u64) -> u8 {
    let digit = value.checked_div(place).unwrap_or(0).rem_euclid(10);
    b'0'.wrapping_add(u8::try_from(digit).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn text(seconds: i128, millis: u32) -> String {
        String::from_utf8(rfc3339_from_unix(seconds, millis).to_vec()).unwrap()
    }

    fn of(time: SystemTime) -> String {
        String::from_utf8(rfc3339_millis(time).to_vec()).unwrap()
    }

    fn is_leap(year: i64) -> bool {
        (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
    }

    fn month_length(year: i64, month: u8) -> u8 {
        match month {
            4 | 6 | 9 | 11 => 30,
            2 if is_leap(year) => 29,
            2 => 28,
            _ => 31,
        }
    }

    /// One day forward, the slow and obvious way.
    fn next_day((year, month, day): (i64, u8, u8)) -> (i64, u8, u8) {
        if day < month_length(year, month) {
            (year, month, day + 1)
        } else if month < 12 {
            (year, month + 1, 1)
        } else {
            (year + 1, 1, 1)
        }
    }

    /// Days from 1970-01-01 to January 1 of `year`, by counting years.
    fn days_to_year(year: i64) -> i64 {
        let mut days = 0i64;
        if year >= 1970 {
            for y in 1970..year {
                days += if is_leap(y) { 366 } else { 365 };
            }
        } else {
            for y in year..1970 {
                days -= if is_leap(y) { 366 } else { 365 };
            }
        }
        days
    }

    #[test]
    fn exact_values() {
        // G45
        assert_eq!(text(0, 0), "1970-01-01T00:00:00.000Z");
        assert_eq!(text(-1, 999), "1969-12-31T23:59:59.999Z");
        assert_eq!(text(951_782_400, 0), "2000-02-29T00:00:00.000Z");
        assert_eq!(text(1_709_164_800, 0), "2024-02-29T00:00:00.000Z");
        assert_eq!(text(4_107_542_400, 0), "2100-03-01T00:00:00.000Z");
        assert_eq!(text(4_107_542_399, 0), "2100-02-28T23:59:59.000Z");
        assert_eq!(text(253_402_300_799, 999), "9999-12-31T23:59:59.999Z");
        assert_eq!(text(-62_167_219_200, 0), "0000-01-01T00:00:00.000Z");
        assert_eq!(text(1_795_275_362, 123), "2026-11-21T15:36:02.123Z");
    }

    #[test]
    fn exact_values_from_system_time() {
        // G45
        assert_eq!(of(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
        assert_eq!(
            of(UNIX_EPOCH - Duration::from_millis(1)),
            "1969-12-31T23:59:59.999Z"
        );
        assert_eq!(
            of(UNIX_EPOCH + Duration::from_secs(951_782_400)),
            "2000-02-29T00:00:00.000Z"
        );
        assert_eq!(
            of(UNIX_EPOCH + Duration::new(253_402_300_799, 999_000_000)),
            "9999-12-31T23:59:59.999Z"
        );
        assert_eq!(
            of(UNIX_EPOCH - Duration::from_secs(62_167_219_200)),
            "0000-01-01T00:00:00.000Z"
        );
        assert_eq!(
            of(UNIX_EPOCH - Duration::new(62_167_219_199, 750_000_000)),
            "0000-01-01T00:00:00.250Z"
        );
    }

    #[test]
    fn out_of_range_times_are_clamped() {
        // G46
        const LOW: &str = "0000-01-01T00:00:00.000Z";
        const HIGH: &str = "9999-12-31T23:59:59.999Z";
        assert_eq!(text(253_402_300_800, 0), HIGH);
        assert_eq!(text(-62_167_219_201, 0), LOW);
        assert_eq!(text(-62_167_219_201, 999), LOW);
        assert_eq!(text(i128::from(i64::MAX), 0), HIGH);
        assert_eq!(text(i128::from(i64::MIN), 0), LOW);
        assert_eq!(text(i128::from(u64::MAX), 999), HIGH);
        assert_eq!(text(i128::MAX, 0), HIGH);
        assert_eq!(text(i128::MIN, 0), LOW);
        assert_eq!(of(UNIX_EPOCH + Duration::from_secs(253_402_300_800)), HIGH);
        assert_eq!(of(UNIX_EPOCH - Duration::new(62_167_219_200, 1)), LOW);
        // The largest and the smallest time this platform can hold: walk
        // out in steps that halve until no step fits any more.
        let mut largest = UNIX_EPOCH;
        let mut smallest = UNIX_EPOCH;
        let mut step = Duration::from_secs(u64::MAX);
        while step > Duration::ZERO {
            while let Some(later) = largest.checked_add(step) {
                largest = later;
            }
            while let Some(earlier) = smallest.checked_sub(step) {
                smallest = earlier;
            }
            step /= 2;
        }
        assert!(largest > UNIX_EPOCH + Duration::from_secs(253_402_300_800));
        assert_eq!(of(largest), HIGH);
        assert!(smallest < UNIX_EPOCH - Duration::from_secs(62_167_219_201));
        assert_eq!(of(smallest), LOW);
    }

    #[test]
    fn every_day_matches_a_slow_counter() {
        // G47
        let mut date = (1969i64, 1u8, 1u8);
        let mut days = -365i64;
        while date != (2101, 1, 1) {
            assert_eq!(civil_from_days(days), date, "day {days}");
            date = next_day(date);
            days += 1;
        }
        assert_eq!(civil_from_days(days), (2101, 1, 1));
        assert_eq!(days, days_to_year(2101));
    }

    #[test]
    fn every_day_of_the_years_0_to_9999_matches_a_slow_counter() {
        // G47, widened (missing test 14 of the wave 1 review): the
        // whole range a line can show, 3 652 425 days, each as the date
        // and as the text of its first and of its last millisecond.
        let mut date = (0i64, 1u8, 1u8);
        let mut days = days_to_year(0);
        assert_eq!(days, -719_528);
        let mut expected = *b"0000-01-01T00:00:00.000Z";
        while date.0 < 10_000 {
            assert_eq!(civil_from_days(days), date, "day {days}");
            let (year, month, day) = date;
            let digits = [
                year / 1_000 % 10,
                year / 100 % 10,
                year / 10 % 10,
                year % 10,
                i64::from(month / 10),
                i64::from(month % 10),
                i64::from(day / 10),
                i64::from(day % 10),
            ];
            for (place, digit) in [0usize, 1, 2, 3, 5, 6, 8, 9].into_iter().zip(digits) {
                expected[place] = b'0' + u8::try_from(digit).unwrap();
            }
            let seconds = i128::from(days) * 86_400;
            expected[11..23].copy_from_slice(b"00:00:00.000");
            assert_eq!(rfc3339_from_unix(seconds, 0), expected, "day {days}");
            expected[11..23].copy_from_slice(b"23:59:59.999");
            assert_eq!(
                rfc3339_from_unix(seconds + 86_399, 999),
                expected,
                "day {days}"
            );
            date = next_day(date);
            days += 1;
        }
        assert_eq!(date, (10_000, 1, 1));
        assert_eq!(days, days_to_year(10_000));
        assert_eq!(days - days_to_year(0), 3_652_425);
    }

    #[test]
    fn every_400_year_border() {
        // G47
        let mut year = 0i64;
        while year <= 9_999 {
            let first = days_to_year(year);
            assert_eq!(civil_from_days(first), (year, 1, 1));
            assert_eq!(civil_from_days(first - 1), (year - 1, 12, 31));
            // A year divisible by 400 is a leap year.
            assert_eq!(civil_from_days(first + 58), (year, 2, 28));
            assert_eq!(civil_from_days(first + 59), (year, 2, 29));
            assert_eq!(civil_from_days(first + 60), (year, 3, 1));
            assert_eq!(civil_from_days(first + 365), (year, 12, 31));
            assert_eq!(civil_from_days(first + 366), (year + 1, 1, 1));
            year += 400;
        }
        // The other century years are not leap years.
        for year in [100i64, 1700, 1800, 1900, 2100, 2200, 9900] {
            let first = days_to_year(year);
            assert_eq!(civil_from_days(first + 58), (year, 2, 28));
            assert_eq!(civil_from_days(first + 59), (year, 3, 1));
            assert_eq!(civil_from_days(first + 364), (year, 12, 31));
        }
        assert_eq!(civil_from_days(days_to_year(9_999) + 364), (9_999, 12, 31));
        assert_eq!(civil_from_days(days_to_year(10_000)), (10_000, 1, 1));
    }

    #[test]
    fn known_days() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(47_541), (2100, 3, 1));
        assert_eq!(civil_from_days(-719_528), (0, 1, 1));
        assert_eq!(civil_from_days(-719_529), (-1, 12, 31));
        assert_eq!(civil_from_days(2_932_896), (9_999, 12, 31));
    }

    #[test]
    fn extreme_days_do_not_panic() {
        for days in [i64::MIN, i64::MIN + 1, -1, 0, 1, i64::MAX - 1, i64::MAX] {
            let (_, month, day) = civil_from_days(days);
            assert!((1..=12).contains(&month));
            assert!((1..=31).contains(&day));
        }
        assert!(civil_from_days(i64::MAX).0 > 25_000_000_000_000_000);
        assert!(civil_from_days(i64::MIN).0 < -25_000_000_000_000_000);
        // One day apart at the far ends is still one day apart.
        let (y1, m1, d1) = civil_from_days(i64::MAX - 1);
        assert_eq!(next_day((y1, m1, d1)), civil_from_days(i64::MAX));
    }

    #[test]
    fn milliseconds_are_cut_not_rounded() {
        // G48
        assert_eq!(
            of(UNIX_EPOCH + Duration::new(0, 999_999_999)),
            "1970-01-01T00:00:00.999Z"
        );
        assert_eq!(
            of(UNIX_EPOCH + Duration::new(59, 999_999_999)),
            "1970-01-01T00:00:59.999Z"
        );
        assert_eq!(
            of(UNIX_EPOCH + Duration::new(0, 1_999_999)),
            "1970-01-01T00:00:00.001Z"
        );
        assert_eq!(
            of(UNIX_EPOCH + Duration::new(0, 999_999)),
            "1970-01-01T00:00:00.000Z"
        );
        // Before 1970 the cut is still downward in time.
        assert_eq!(
            of(UNIX_EPOCH - Duration::new(0, 1)),
            "1969-12-31T23:59:59.999Z"
        );
        assert_eq!(
            of(UNIX_EPOCH - Duration::new(0, 999_999_999)),
            "1969-12-31T23:59:59.000Z"
        );
        assert_eq!(
            of(UNIX_EPOCH - Duration::new(1, 500_000)),
            "1969-12-31T23:59:58.999Z"
        );
    }

    #[test]
    fn the_text_is_always_well_formed() {
        let mut seconds: i128 = -70_000_000_000;
        while seconds < 260_000_000_000 {
            let line = text(seconds, 7);
            let bytes = line.as_bytes();
            assert_eq!(bytes.len(), 24);
            for (index, byte) in bytes.iter().enumerate() {
                match index {
                    4 | 7 => assert_eq!(*byte, b'-'),
                    10 => assert_eq!(*byte, b'T'),
                    13 | 16 => assert_eq!(*byte, b':'),
                    19 => assert_eq!(*byte, b'.'),
                    23 => assert_eq!(*byte, b'Z'),
                    _ => assert!(byte.is_ascii_digit(), "{line}"),
                }
            }
            seconds += 86_399 * 9_973;
        }
        assert_eq!(text(0, 1_234), "1970-01-01T00:00:00.234Z");
    }
}
