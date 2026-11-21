// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The monotonic ULID generator and its one shared state.
//!
//! The rule is the one of the ULID spec: a call in the same millisecond
//! as the last one, or with a clock that went back, gives the last ULID
//! plus 1. When the 80 random bits are full the call fails and the state
//! stays as it was.

use std::sync::{Mutex, PoisonError};

use super::{RANDOM_MASK, Ulid, check_random, fresh_random};
use crate::error::{Error, ErrorKind, Result, codes};
use crate::util::clock::{check_millis, unix_millis};

/// The state behind [`Ulid::monotonic`], one for the whole program.
static SHARED: Mutex<UlidGenerator> = Mutex::new(UlidGenerator::new());

impl Ulid {
    /// A new ULID that is above every one this function gave before in
    /// this program, across all threads.
    ///
    /// Inside one millisecond, and when the clock went back, the new ID
    /// is the last one plus 1, as the ULID spec says. **So the next ID
    /// can be worked out from the last.** Use [`Ulid::new`] when that
    /// matters, and never use either as a secret.
    ///
    /// The order holds inside one running program. Two programs, or the
    /// same program after a restart, do not share the state.
    ///
    /// # Errors
    ///
    /// - `xbase.ulid.exhausted` when the 80 random bits are full: the
    ///   last ID of this millisecond ended in all ones. The state is not
    ///   changed, and calls work again once the clock has passed the time
    ///   of the last ID.
    /// - The `xbase.random.*` codes when the random source fails (always
    ///   `xbase.random.unsupported` on Windows and wasm).
    /// - `xbase.clock.before_epoch` and `xbase.clock.too_far` for a
    ///   system clock outside 1970 to 10889.
    ///
    /// # Examples
    ///
    /// ```
    /// # #[cfg(unix)]
    /// # fn main() -> xbase::Result<()> {
    /// use xbase::Ulid;
    ///
    /// let a = Ulid::monotonic()?;
    /// let b = Ulid::monotonic()?;
    /// assert!(a < b);
    /// assert!(a.to_string() < b.to_string());
    /// # Ok(())
    /// # }
    /// # #[cfg(not(unix))]
    /// # fn main() {}
    /// ```
    pub fn monotonic() -> Result<Ulid> {
        // The random bytes are read before the lock is taken: the lock
        // is held only for the clock read and a few integer steps.
        let random = fresh_random()?;
        // A thread cannot stop half-way through a change of the state
        // (the change is three plain stores at the end of a step), so the
        // state of a poisoned lock is still good.
        let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        let millis = unix_millis()?;
        shared.next_from_parts(millis, random)
    }
}

/// A monotonic ULID generator as a value: the same rules as
/// [`Ulid::monotonic`], with its own state.
///
/// Use it where the order is needed inside one stream of IDs and not
/// across the whole program, or with a clock and random values of your
/// own through [`next_from_parts`](UlidGenerator::next_from_parts),
/// which works on every platform.
///
/// The next ID can be worked out from the last one. Do not use these
/// IDs as secrets.
///
/// # Examples
///
/// ```
/// use xbase::ulid::UlidGenerator;
///
/// let mut ids = UlidGenerator::new();
/// let a = ids.next_from_parts(1_469_922_850_259, 500)?;
/// let b = ids.next_from_parts(1_469_922_850_259, 7)?; // the same millisecond
/// assert_eq!(b.to_u128(), a.to_u128() + 1);
/// let c = ids.next_from_parts(1_469_922_850_260, 7)?; // a new millisecond
/// assert_eq!(c.random(), 7);
/// assert!(a < b && b < c);
/// # Ok::<(), xbase::Error>(())
/// ```
#[derive(Debug)]
pub struct UlidGenerator {
    last_millis: u64,
    last_random: u128,
    started: bool,
}

impl UlidGenerator {
    /// A generator that has made no ULID yet.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::ulid::UlidGenerator;
    ///
    /// let mut ids = UlidGenerator::new();
    /// let first = ids.next_from_parts(0, 0)?;
    /// assert_eq!(first, xbase::Ulid::MIN);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub const fn new() -> UlidGenerator {
        UlidGenerator {
            last_millis: 0,
            last_random: 0,
            started: false,
        }
    }

    /// The next ULID, from the system clock and the random source of the
    /// operating system. Each one is above the one before.
    ///
    /// # Errors
    ///
    /// As [`Ulid::monotonic`]. No error changes the state.
    ///
    /// # Examples
    ///
    /// ```
    /// # #[cfg(unix)]
    /// # fn main() -> xbase::Result<()> {
    /// use xbase::ulid::UlidGenerator;
    ///
    /// let mut ids = UlidGenerator::new();
    /// let a = ids.next()?;
    /// let b = ids.next()?;
    /// assert!(a < b);
    /// # Ok(())
    /// # }
    /// # #[cfg(not(unix))]
    /// # fn main() {}
    /// ```
    // The name is fixed by the plan. This is not an iterator: it can fail,
    // and it never ends.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Ulid> {
        let random = fresh_random()?;
        let millis = unix_millis()?;
        self.next_from_parts(millis, random)
    }

    /// The next ULID, from a time and a random value the caller gives.
    /// Each one is above the one before, also when the time goes back.
    ///
    /// - The first call, and every call with a time above the time of
    ///   the last ULID: that time and `random` as given.
    /// - A time equal to or below the time of the last ULID: the last
    ///   ULID plus 1. `random` is checked but not used. The time part
    ///   never changes by this step.
    ///
    /// # Errors
    ///
    /// Checked in this order; none of them changes the state:
    ///
    /// 1. `xbase.clock.too_far` when the time is 2^48 or more.
    /// 2. `xbase.ulid.invalid_parts` when `random` is 2^80 or more.
    /// 3. `xbase.ulid.exhausted` when the last ULID plus 1 is asked for
    ///    and its random part is already 2^80 - 1. Calls work again with
    ///    a time above the time of the last ULID.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Ulid;
    /// use xbase::ulid::UlidGenerator;
    ///
    /// // The example of the ULID spec.
    /// let first = Ulid::parse("01BX5ZZKBKACTAV9WEVGEMMVRZ")?;
    /// let mut ids = UlidGenerator::new();
    /// assert_eq!(ids.next_from_parts(first.unix_millis(), first.random())?, first);
    /// let second = ids.next_from_parts(first.unix_millis(), 0)?;
    /// assert_eq!(second.to_string(), "01BX5ZZKBKACTAV9WEVGEMMVS0");
    ///
    /// // The clock went back: the last time is kept.
    /// let third = ids.next_from_parts(5, 0)?;
    /// assert_eq!(third.to_string(), "01BX5ZZKBKACTAV9WEVGEMMVS1");
    ///
    /// // Full: an error, until the time moves on.
    /// let mut ids = UlidGenerator::new();
    /// ids.next_from_parts(10, (1 << 80) - 1)?;
    /// let error = ids.next_from_parts(10, 0).unwrap_err();
    /// assert_eq!(error.code(), "xbase.ulid.exhausted");
    /// assert_eq!(ids.next_from_parts(11, 3)?, Ulid::from_parts(11, 3)?);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn next_from_parts(&mut self, unix_millis: u64, random: u128) -> Result<Ulid> {
        let millis = check_millis(u128::from(unix_millis))?;
        let random = check_random(random)?;
        let (millis, random) = if !self.started || millis > self.last_millis {
            (millis, random)
        } else if self.last_random >= RANDOM_MASK {
            return Err(Error::new(
                ErrorKind::Exhausted,
                codes::ULID_EXHAUSTED,
                "the 80 random bits of this millisecond are used up",
            ));
        } else {
            // Below the mask, so the sum fits 80 bits and the time part
            // is not touched.
            (self.last_millis, self.last_random.wrapping_add(1))
        };
        let ulid = Ulid::from_parts(millis, random)?;
        self.last_millis = millis;
        self.last_random = random;
        self.started = true;
        Ok(ulid)
    }
}

/// The same as [`UlidGenerator::new`].
///
/// # Examples
///
/// ```
/// use xbase::ulid::UlidGenerator;
///
/// let mut ids = UlidGenerator::default();
/// assert!(ids.next_from_parts(1, 1).is_ok());
/// ```
impl Default for UlidGenerator {
    fn default() -> UlidGenerator {
        UlidGenerator::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::clock::millis_of;
    use std::time::{Duration, UNIX_EPOCH};

    fn state(generator: &UlidGenerator) -> (u64, u128, bool) {
        (
            generator.last_millis,
            generator.last_random,
            generator.started,
        )
    }

    #[test]
    fn no_error_changes_the_state() {
        let mut ids = UlidGenerator::new();
        assert!(ids.next_from_parts(1 << 48, 0).is_err());
        assert!(ids.next_from_parts(0, 1 << 80).is_err());
        assert_eq!(state(&ids), (0, 0, false));

        ids.next_from_parts(7, RANDOM_MASK).unwrap();
        let before = state(&ids);
        assert_eq!(before, (7, RANDOM_MASK, true));
        for (millis, random) in [(7, 0), (0, 5), (1 << 48, 0), (9, 1 << 80), (u64::MAX, 0)] {
            assert!(ids.next_from_parts(millis, random).is_err());
            assert_eq!(state(&ids), before);
        }
        ids.next_from_parts(8, 1).unwrap();
        assert_eq!(state(&ids), (8, 1, true));
    }

    #[test]
    fn a_clock_error_is_handed_on_before_the_state_is_touched() {
        // The path of `next` and `Ulid::monotonic`: the clock is read
        // with `?` before the step, so its two errors leave the state
        // alone. The clock cannot be set from a test; its checks are
        // called here on times that are out of range.
        let before_1970 = millis_of(UNIX_EPOCH - Duration::from_millis(1)).unwrap_err();
        assert_eq!(before_1970.code(), "xbase.clock.before_epoch");
        let too_far = millis_of(UNIX_EPOCH + Duration::from_millis(1 << 48)).unwrap_err();
        assert_eq!(too_far.code(), "xbase.clock.too_far");
    }

    #[cfg(unix)]
    #[test]
    fn a_poisoned_lock_is_recovered() {
        let result = std::thread::spawn(|| {
            let _held = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
            panic!("poison the lock on purpose");
        })
        .join();
        assert!(result.is_err());
        let a = Ulid::monotonic().unwrap();
        let b = Ulid::monotonic().unwrap();
        assert!(a < b);
    }
}
