// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The clock of the ID generators. Outside of logging, this is the only
//! place in the crate that reads the system time.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{Error, Result, codes};

/// The largest time a UUID version 7 or a ULID can hold: 2^48 - 1
/// milliseconds after 1970, which is 10889-08-02T05:31:50.655Z.
pub(crate) const MAX_UNIX_MILLIS: u64 = 0xFFFF_FFFF_FFFF;

/// Now, as milliseconds since 1970-01-01T00:00:00Z.
///
/// Errors: `xbase.clock.before_epoch` when the system clock is before
/// 1970, `xbase.clock.too_far` when the time is past [`MAX_UNIX_MILLIS`].
pub(crate) fn unix_millis() -> Result<u64> {
    millis_of(SystemTime::now())
}

/// The time as milliseconds since 1970, with the errors of
/// [`unix_millis`]. Parts of a millisecond are cut off.
pub(crate) fn millis_of(time: SystemTime) -> Result<u64> {
    let since = time.duration_since(UNIX_EPOCH).map_err(|_| {
        Error::out_of_range(codes::CLOCK_BEFORE_EPOCH, "the system clock is before 1970")
    })?;
    check_millis(since.as_millis())
}

/// Checks a millisecond count against [`MAX_UNIX_MILLIS`].
pub(crate) fn check_millis(millis: u128) -> Result<u64> {
    match u64::try_from(millis) {
        Ok(millis) if millis <= MAX_UNIX_MILLIS => Ok(millis),
        _ => Err(Error::out_of_range(
            codes::CLOCK_TOO_FAR,
            "the time does not fit 48 bits of milliseconds",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;
    use std::time::Duration;

    #[test]
    fn the_limit_is_48_bits() {
        assert_eq!(MAX_UNIX_MILLIS, (1u64 << 48) - 1);
        assert_eq!(MAX_UNIX_MILLIS, 281_474_976_710_655);
    }

    #[test]
    fn now_is_a_sane_time() {
        let now = unix_millis().unwrap();
        // After 2020-01-01 and inside the 48 bits.
        assert!(now > 1_577_836_800_000);
        assert!(now <= MAX_UNIX_MILLIS);
    }

    #[test]
    fn zero_and_the_limit_are_fine() {
        assert_eq!(millis_of(UNIX_EPOCH).unwrap(), 0);
        assert_eq!(
            millis_of(UNIX_EPOCH + Duration::new(0, 999_999)).unwrap(),
            0
        );
        assert_eq!(
            millis_of(UNIX_EPOCH + Duration::from_millis(1_469_922_850_259)).unwrap(),
            1_469_922_850_259
        );
        assert_eq!(
            millis_of(UNIX_EPOCH + Duration::from_millis(MAX_UNIX_MILLIS)).unwrap(),
            MAX_UNIX_MILLIS
        );
        assert_eq!(check_millis(0).unwrap(), 0);
        assert_eq!(
            check_millis(u128::from(MAX_UNIX_MILLIS)).unwrap(),
            MAX_UNIX_MILLIS
        );
    }

    #[test]
    fn before_1970_is_an_error() {
        for before in [Duration::new(0, 1), Duration::from_secs(86_400 * 365 * 50)] {
            let error = millis_of(UNIX_EPOCH - before).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::OutOfRange);
            assert_eq!(error.code(), "xbase.clock.before_epoch");
        }
    }

    #[test]
    fn past_the_limit_is_an_error() {
        let past = UNIX_EPOCH + Duration::from_millis(MAX_UNIX_MILLIS + 1);
        let error = millis_of(past).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::OutOfRange);
        assert_eq!(error.code(), "xbase.clock.too_far");
        for millis in [
            u128::from(MAX_UNIX_MILLIS) + 1,
            u128::from(u64::MAX),
            u128::from(u64::MAX) + 1,
            u128::MAX,
        ] {
            assert_eq!(
                check_millis(millis).unwrap_err().code(),
                "xbase.clock.too_far"
            );
        }
    }
}
