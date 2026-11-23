// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The monotonic ULID generator and its one shared state.
//!
//! The rule is the one of the ULID spec: a call in the same millisecond
//! as the last one, or with a clock that went back, gives the last ULID
//! plus 1. When the 80 random bits are full the call fails and the state
//! stays as it was.
//!
//! # A clock that was wrong
//!
//! "A clock that went back" has a bound (finding S4 of the security
//! review). A clock that reads up to 10 seconds behind the largest
//! reading seen is a clock that stepped back: the last ULID plus 1. A
//! clock that reads **more than 10 seconds** behind it is a clock that
//! was wrong and has been set right: the generator starts again from
//! that reading and the 80 fresh random bits of the call. **The order
//! of ULIDs holds except across such a correction.** Without this rule,
//! one reading far in the future would turn every later ULID of the
//! program into "the one before plus 1", with no fresh random bit, for
//! as long as the real clock is behind, which can be years.
//!
//! # After a `fork`
//!
//! One more rule, for [`Ulid::monotonic`] and [`UlidGenerator::next`]
//! only: the state remembers the ID of the running program that used it
//! last. When a call finds another ID, the state is a copy that a `fork`
//! made, and "the last ULID plus 1" would be the same value in the
//! parent and in the child. The call then takes the step that the UUID
//! version 7 generator takes: the time moves 1 millisecond past the
//! copied time (or to the clock, when that is later), with the 80 fresh
//! random bits of the call. So the first ULID of a child is above every
//! ULID made before the `fork`, and parent and child do not share it.
//! At the last millisecond a ULID can hold (the year 10889) there is no
//! later one: there the child keeps that time and takes the fresh
//! random bits, and its first ULID can be below the ones before.

use std::sync::{Mutex, PoisonError};

use super::{RANDOM_MASK, Ulid, check_random, fresh_random};
use crate::error::{Error, ErrorKind, Result, codes};
use crate::limits::ID_CLOCK_BACK_MILLIS;
use crate::util::clock::{MAX_UNIX_MILLIS, check_millis, unix_millis};
use crate::uuid::program_id;

/// The state behind [`Ulid::monotonic`], one for the whole program.
static SHARED: Mutex<UlidGenerator> = Mutex::new(UlidGenerator::new());

impl Ulid {
    /// A new ULID that is above every one this function gave before in
    /// this program, across all threads, except across a correction of
    /// the clock by more than 10 seconds backwards (see below).
    ///
    /// Inside one millisecond, and when the clock went back by up to 10
    /// seconds, the new ID is the last one plus 1, as the ULID spec
    /// says. **So the next ID can be worked out from the last.** Use
    /// [`Ulid::new`] when that matters, and never use either as a
    /// secret.
    ///
    /// The order holds inside one running program. Two programs, or the
    /// same program after a restart, do not share the state.
    ///
    /// # When the clock was wrong
    ///
    /// A clock that reads more than 10 seconds behind the largest
    /// reading this function has seen is taken as a clock that was wrong
    /// and has been set right. The generator starts again from that
    /// reading and 80 fresh random bits. The IDs made from then on are
    /// **below** the ones made while the clock was ahead; among
    /// themselves they go up again. So one wrong reading of the clock,
    /// far ahead, does not turn every later ID of the program into "the
    /// one before plus 1".
    ///
    /// # After a `fork`
    ///
    /// The child of a `fork` gets a copy of the state, and "the last ID
    /// plus 1" would be the same ID in the parent and in the child. So
    /// the state remembers which running program used it last, and the
    /// first call in the child does not count on: it moves the time 1
    /// millisecond past the copied time (or to the clock, when that is
    /// later) and takes 80 fresh random bits. **So the first ID of the
    /// child is above every ID made before the `fork`**, and the IDs of
    /// the child go up from there. Between the parent and the child
    /// nothing is promised but that their IDs differ in the random
    /// bits. (At the last millisecond a ULID can hold, in the year
    /// 10889, the time cannot move on; there the first ID of a child
    /// has that time and fresh random bits and can be below.)
    ///
    /// The check goes by the process ID. It cannot see a child that was
    /// given the very ID its parent had: the first program of a new ID
    /// space whose parent was the first of its own, or an ID that came
    /// round again. Make the first ID of such a child with
    /// [`Ulid::new`].
    ///
    /// **Do not `fork` a program with several threads while another
    /// thread may be making an ID.** That thread can hold the lock of
    /// the shared state, or of the random source, at the instant of the
    /// `fork`; the copy in the child then stays locked and the child's
    /// next call waits for ever. Call `fork` while the program has one
    /// thread, or make the IDs of the child with a [`UlidGenerator`] of
    /// its own: that takes the lock of the shared state out of the
    /// matter, and [`next_from_parts`](UlidGenerator::next_from_parts)
    /// with a time and random bits the child got elsewhere takes no
    /// lock at all.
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
        shared_next(&SHARED, fresh_random(), program_id, unix_millis)
    }
}

/// One step on a shared state. `random` was read by the caller, so no
/// lock is held while the operating system is asked for bytes: the lock
/// is held only for the clock read and a few integer steps. `user` gives
/// the ID of the running program; it is asked only when there are random
/// bits.
fn shared_next(
    shared: &Mutex<UlidGenerator>,
    random: Result<u128>,
    user: impl FnOnce() -> u32,
    clock: impl FnOnce() -> Result<u64>,
) -> Result<Ulid> {
    let random = random?;
    let user = user();
    // A thread that died while it held the lock leaves a valid state
    // behind: `step` writes it in one go, after everything that can
    // fail. So the poison mark is dropped and the state is used.
    let mut state = shared.lock().unwrap_or_else(PoisonError::into_inner);
    shared.clear_poison();
    let millis = clock()?;
    state.step(Some(user), millis, random)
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
/// # After a `fork`
///
/// A `fork` copies a generator like all other memory. [`next`] notes the
/// ID of the running program in the generator, and when it finds itself
/// in another program it does not count on: it moves the time 1
/// millisecond past the copied time and takes fresh random bits; see
/// [`Ulid::monotonic`]. [`next_from_parts`] does not look at where it
/// runs: the time and the random value are the caller's, and so is the
/// care after a `fork`. In the same millisecond, parent and child get
/// the same ULID from it.
///
/// [`next`]: UlidGenerator::next
/// [`next_from_parts`]: UlidGenerator::next_from_parts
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
    /// The largest clock reading given so far, or the reading that
    /// started the generator again after a correction of the clock.
    clock_high: u64,
    /// The ID of the running program at the last ULID that `next` or
    /// `Ulid::monotonic` made. `None` until then; `next_from_parts`
    /// leaves it alone.
    user: Option<u32>,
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
            clock_high: 0,
            user: None,
        }
    }

    /// The next ULID, from the system clock and the random source of the
    /// operating system. Each one is above the one before, except across
    /// a correction of the clock by more than 10 seconds backwards (see
    /// [`Ulid::monotonic`]).
    ///
    /// # Errors
    ///
    /// As [`Ulid::monotonic`]. No error changes the state.
    ///
    /// After a `fork` the first call in the child moves the time 1
    /// millisecond past the copied time and takes fresh random bits, as
    /// described at [`Ulid::monotonic`].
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
        self.next_with(fresh_random(), program_id, unix_millis)
    }

    /// The next ULID, from a time and a random value the caller gives.
    /// Each one is above the one before, also when the time goes back
    /// by up to 10 seconds.
    ///
    /// - The first call, and every call with a time above the time of
    ///   the last ULID: that time and `random` as given.
    /// - A time equal to or below the time of the last ULID: the last
    ///   ULID plus 1. `random` is checked but not used. The time part
    ///   never changes by this step.
    /// - **A time more than 10 seconds below the largest time this
    ///   generator was ever given** is taken as a clock that was wrong
    ///   and has been set right: that time and `random` as given, as on
    ///   a first call. The ULID is then below the ones before it. This
    ///   is the one case in which the order does not hold. It is the
    ///   same rule as in [`Ulid::monotonic`], because this is the same
    ///   state step with the caller's clock.
    ///
    /// This function looks at nothing but its arguments and the ULIDs
    /// made before: not at the clock, not at the random source, and not
    /// at which program it runs in. After a `fork`, parent and child
    /// that give a time at or below the time of the last ULID get the
    /// same ULID.
    ///
    /// # Errors
    ///
    /// Checked in this order; none of them changes the state:
    ///
    /// 1. `xbase.clock.too_far` when the time is 2^48 or more.
    /// 2. `xbase.ulid.invalid_parts` when `random` is 2^80 or more.
    /// 3. `xbase.ulid.exhausted` when the last ULID plus 1 is asked for
    ///    and its random part is already 2^80 - 1. Calls work again with
    ///    a time above the time of the last ULID, or more than 10
    ///    seconds below the largest time given so far.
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
    /// // The clock went back a little: the last time is kept.
    /// let third = ids.next_from_parts(first.unix_millis() - 5, 0)?;
    /// assert_eq!(third.to_string(), "01BX5ZZKBKACTAV9WEVGEMMVS1");
    ///
    /// // More than 10 seconds back: the clock was wrong and was set
    /// // right. The generator starts again from the new time.
    /// let fourth = ids.next_from_parts(5, 0)?;
    /// assert_eq!(fourth, Ulid::from_parts(5, 0)?);
    /// assert!(fourth < first);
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
        self.step(None, unix_millis, random)
    }

    /// `next` with the three sources given by the caller. The random
    /// bits come first, as in the shared form, so that a platform with
    /// no random source fails before anything else is asked.
    fn next_with(
        &mut self,
        random: Result<u128>,
        user: impl FnOnce() -> u32,
        clock: impl FnOnce() -> Result<u64>,
    ) -> Result<Ulid> {
        let random = random?;
        let user = user();
        let millis = clock()?;
        self.step(Some(user), millis, random)
    }

    /// The state step. The state is written at the end, after every
    /// check, so an error leaves it as it was.
    ///
    /// `user` is the ID of the running program, or `None` for a call
    /// with the caller's own time and random value. When it differs
    /// from the ID the state holds, the state was copied by a `fork`,
    /// and the copied sequence is not counted on: the time moves 1
    /// millisecond past the copied time, with the random bits of the
    /// call. At the last millisecond that step does not exist; the time
    /// stays and the random bits of the call are taken.
    fn step(&mut self, user: Option<u32>, unix_millis: u64, random: u128) -> Result<Ulid> {
        let millis = check_millis(u128::from(unix_millis))?;
        let random = check_random(random)?;
        let copied = match (user, self.user) {
            (Some(here), Some(there)) => here != there,
            _ => false,
        };
        // More than ten seconds behind the largest reading seen: the
        // clock was wrong and has been set right. See the top of the
        // file.
        let corrected =
            self.started && self.clock_high.saturating_sub(millis) > ID_CLOCK_BACK_MILLIS;
        let (time, random) = if !self.started || corrected || millis > self.last_millis {
            (millis, random)
        } else if copied {
            (
                self.last_millis.saturating_add(1).min(MAX_UNIX_MILLIS),
                random,
            )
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
        let ulid = Ulid::from_parts(time, random)?;
        self.clock_high = if corrected || !self.started {
            millis
        } else {
            self.clock_high.max(millis)
        };
        self.last_millis = time;
        self.last_random = random;
        self.started = true;
        if user.is_some() {
            self.user = user;
        }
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
    use crate::util::clock::{MAX_UNIX_MILLIS, millis_of};
    use std::sync::Arc;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    /// The program IDs of the tests: a parent and two children.
    const PARENT: u32 = 4_000;
    const CHILD: u32 = 4_001;
    const OTHER_CHILD: u32 = 4_002;

    type State = (u64, u128, bool, Option<u32>);

    fn state(generator: &UlidGenerator) -> State {
        (
            generator.last_millis,
            generator.last_random,
            generator.started,
            generator.user,
        )
    }

    /// What a `fork` does to a generator: the same memory, twice.
    fn forked(generator: &UlidGenerator) -> UlidGenerator {
        UlidGenerator {
            last_millis: generator.last_millis,
            last_random: generator.last_random,
            started: generator.started,
            clock_high: generator.clock_high,
            user: generator.user,
        }
    }

    fn failing_random() -> Result<u128> {
        Err(Error::new(
            ErrorKind::Unavailable,
            codes::RANDOM_READ_FAILED,
            "injected",
        ))
    }

    fn before_epoch() -> Result<u64> {
        millis_of(UNIX_EPOCH - Duration::from_millis(1))
    }

    fn too_far() -> Result<u64> {
        millis_of(UNIX_EPOCH + Duration::from_millis(MAX_UNIX_MILLIS + 1))
    }

    /// The time the furthest from 1970 that a `SystemTime` of this
    /// platform can hold, on the side that `step` walks to.
    fn far_end(step: fn(SystemTime, Duration) -> Option<SystemTime>) -> SystemTime {
        // Hops of 2^63 seconds down to 1 second, then of 2^29
        // nanoseconds down to 1; each is taken when it still fits.
        let mut time = UNIX_EPOCH;
        for shift in (0..64).rev() {
            if let Some(further) = step(time, Duration::from_secs(1 << shift)) {
                time = further;
            }
        }
        for shift in (0..30).rev() {
            if let Some(further) = step(time, Duration::from_nanos(1 << shift)) {
                time = further;
            }
        }
        time
    }

    #[test]
    fn no_error_changes_the_state() {
        let mut ids = UlidGenerator::new();
        assert!(ids.next_from_parts(1 << 48, 0).is_err());
        assert!(ids.next_from_parts(0, 1 << 80).is_err());
        assert_eq!(state(&ids), (0, 0, false, None));

        ids.next_from_parts(7, RANDOM_MASK).unwrap();
        let before = state(&ids);
        assert_eq!(before, (7, RANDOM_MASK, true, None));
        for (millis, random) in [(7, 0), (0, 5), (1 << 48, 0), (9, 1 << 80), (u64::MAX, 0)] {
            assert!(ids.next_from_parts(millis, random).is_err());
            assert_eq!(state(&ids), before);
        }
        ids.next_from_parts(8, 1).unwrap();
        assert_eq!(state(&ids), (8, 1, true, None));
    }

    #[test]
    fn a_random_failure_changes_nothing() {
        // L26
        let mut ids = UlidGenerator::new();
        // Before the first ULID: neither the program ID nor the clock
        // may even be asked.
        let error = ids
            .next_with(
                failing_random(),
                || panic!("the program ID was read"),
                || panic!("the clock was read"),
            )
            .unwrap_err();
        assert_eq!(error.code(), codes::RANDOM_READ_FAILED);
        assert_eq!(state(&ids), (0, 0, false, None));

        let first = ids.next_with(Ok(500), || PARENT, || Ok(1_000)).unwrap();
        assert_eq!(first, Ulid::from_parts(1_000, 500).unwrap());
        let before = state(&ids);
        assert_eq!(before, (1_000, 500, true, Some(PARENT)));
        for _ in 0..3 {
            let error = ids
                .next_with(
                    failing_random(),
                    || panic!("the program ID was read"),
                    || panic!("the clock was read"),
                )
                .unwrap_err();
            assert_eq!(error.code(), codes::RANDOM_READ_FAILED);
            assert_eq!(state(&ids), before);
        }
        // The next good call neither skips a value nor repeats one.
        let second = ids.next_with(Ok(9), || PARENT, || Ok(1_000)).unwrap();
        assert_eq!(second.to_u128(), first.to_u128() + 1);

        // The same through the shared form.
        let shared = Mutex::new(UlidGenerator::new());
        let a = shared_next(&shared, Ok(70), || PARENT, || Ok(7)).unwrap();
        let error = shared_next(
            &shared,
            failing_random(),
            || panic!("the program ID was read"),
            || panic!("the clock was read"),
        )
        .unwrap_err();
        assert_eq!(error.code(), codes::RANDOM_READ_FAILED);
        assert!(!shared.is_poisoned());
        let b = shared_next(&shared, Ok(3), || PARENT, || Ok(7)).unwrap();
        assert_eq!(b.to_u128(), a.to_u128() + 1);
    }

    #[test]
    fn a_clock_failure_changes_nothing() {
        // L19
        // The real path of `next` and `Ulid::monotonic`, with a clock
        // before 1970 and a clock past the limit.
        let mut ids = UlidGenerator::new();
        let error = ids.next_with(Ok(1), || PARENT, before_epoch).unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_BEFORE_EPOCH);
        assert_eq!(error.kind(), ErrorKind::OutOfRange);
        let error = ids.next_with(Ok(1), || PARENT, too_far).unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_TOO_FAR);
        assert_eq!(error.kind(), ErrorKind::OutOfRange);
        assert_eq!(state(&ids), (0, 0, false, None));

        let first = ids.next_with(Ok(40), || PARENT, || Ok(50)).unwrap();
        let before = state(&ids);
        assert!(ids.next_with(Ok(1), || PARENT, before_epoch).is_err());
        assert!(ids.next_with(Ok(1), || PARENT, too_far).is_err());
        // Also in a child: the error leaves the copied state as it was,
        // owner and all, so the next good call still starts again.
        assert!(ids.next_with(Ok(1), || CHILD, before_epoch).is_err());
        assert!(ids.next_with(Ok(1), || CHILD, too_far).is_err());
        assert_eq!(state(&ids), before);
        let second = ids.next_with(Ok(1), || PARENT, || Ok(50)).unwrap();
        assert_eq!(second.to_u128(), first.to_u128() + 1);

        let shared = Mutex::new(UlidGenerator::new());
        let a = shared_next(&shared, Ok(70), || PARENT, || Ok(7)).unwrap();
        let error = shared_next(&shared, Ok(1), || PARENT, before_epoch).unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_BEFORE_EPOCH);
        let error = shared_next(&shared, Ok(1), || PARENT, too_far).unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_TOO_FAR);
        assert!(!shared.is_poisoned());
        let b = shared_next(&shared, Ok(1), || PARENT, || Ok(7)).unwrap();
        assert_eq!(b.to_u128(), a.to_u128() + 1);
    }

    #[test]
    fn an_exhausted_call_through_the_real_path_changes_nothing() {
        // L16
        let mut ids = UlidGenerator::new();
        ids.next_with(Ok(RANDOM_MASK), || PARENT, || Ok(9)).unwrap();
        let before = state(&ids);
        for clock in [9, 8, 0] {
            let error = ids.next_with(Ok(1), || PARENT, || Ok(clock)).unwrap_err();
            assert_eq!(error.code(), codes::ULID_EXHAUSTED);
            assert_eq!(error.kind(), ErrorKind::Exhausted);
            assert_eq!(state(&ids), before);
        }
        let next = ids.next_with(Ok(1), || PARENT, || Ok(10)).unwrap();
        assert_eq!(next, Ulid::from_parts(10, 1).unwrap());
    }

    #[test]
    fn the_clock_at_its_limits() {
        // L30
        // Not in the catalogue. The last nanosecond a ULID can hold is
        // taken, the next one is not, and parts of a millisecond are cut
        // off, through the real path.
        let last =
            UNIX_EPOCH + Duration::from_millis(MAX_UNIX_MILLIS) + Duration::from_nanos(999_999);
        let mut ids = UlidGenerator::new();
        let id = ids.next_with(Ok(3), || PARENT, || millis_of(last)).unwrap();
        assert_eq!(id, Ulid::from_parts(MAX_UNIX_MILLIS, 3).unwrap());
        let before = state(&ids);
        let error = ids
            .next_with(
                Ok(3),
                || PARENT,
                || millis_of(last + Duration::from_nanos(1)),
            )
            .unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_TOO_FAR);
        assert_eq!(state(&ids), before);

        let mut ids = UlidGenerator::new();
        let error = ids
            .next_with(
                Ok(3),
                || PARENT,
                || millis_of(UNIX_EPOCH - Duration::from_nanos(1)),
            )
            .unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_BEFORE_EPOCH);
        let id = ids
            .next_with(
                Ok(3),
                || PARENT,
                || millis_of(UNIX_EPOCH + Duration::from_nanos(999_999)),
            )
            .unwrap();
        assert_eq!(id, Ulid::from_parts(0, 3).unwrap());

        // The two far ends of what a `SystemTime` can hold here.
        let latest = far_end(|time, hop| time.checked_add(hop));
        let earliest = far_end(|time, hop| time.checked_sub(hop));
        assert!(latest.checked_add(Duration::from_nanos(1)).is_none());
        assert!(earliest.checked_sub(Duration::from_nanos(1)).is_none());
        let mut ids = UlidGenerator::new();
        let error = ids
            .next_with(Ok(3), || PARENT, || millis_of(latest))
            .unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_TOO_FAR);
        let error = ids
            .next_with(Ok(3), || PARENT, || millis_of(earliest))
            .unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_BEFORE_EPOCH);
        assert_eq!(state(&ids), (0, 0, false, None));
        let shared = Mutex::new(UlidGenerator::new());
        assert!(shared_next(&shared, Ok(3), || PARENT, || millis_of(latest)).is_err());
        assert!(shared_next(&shared, Ok(3), || PARENT, || millis_of(earliest)).is_err());
        assert_eq!(state(&shared.lock().unwrap()), (0, 0, false, None));
    }

    #[test]
    fn parent_and_child_of_a_fork_do_not_share_the_next_id() {
        // L27
        // Review finding C1. Before the fix both sides returned the last
        // ID plus 1.
        let mut parent = UlidGenerator::new();
        let before = parent.next_with(Ok(500), || PARENT, || Ok(1_000)).unwrap();
        let plus_one = before.to_u128() + 1;
        let mut child = forked(&parent);
        let mut other = forked(&parent);

        // The same millisecond on all three sides.
        let in_parent = parent.next_with(Ok(11), || PARENT, || Ok(1_000)).unwrap();
        let in_child = child.next_with(Ok(22), || CHILD, || Ok(1_000)).unwrap();
        let in_other = other
            .next_with(Ok(33), || OTHER_CHILD, || Ok(1_000))
            .unwrap();
        // The parent counts on. Each child moves 1 millisecond past the
        // copied time, with its own random bits: above every ID made
        // before the fork (the ruling after the wave 2 fix round; the
        // first fix started again from the clock, and the first ID of a
        // child could be below).
        assert_eq!(in_parent.to_u128(), plus_one);
        assert_eq!(in_child, Ulid::from_parts(1_001, 22).unwrap());
        assert_eq!(in_other, Ulid::from_parts(1_001, 33).unwrap());
        assert_ne!(in_child.to_u128(), plus_one);
        assert_ne!(in_other.to_u128(), plus_one);
        assert!(in_child > before && in_other > before);
        assert_eq!(state(&child), (1_001, 22, true, Some(CHILD)));

        // From then on each side counts for itself.
        let next = child.next_with(Ok(99), || CHILD, || Ok(1_000)).unwrap();
        assert_eq!(next.to_u128(), in_child.to_u128() + 1);
        let next = parent.next_with(Ok(99), || PARENT, || Ok(1_000)).unwrap();
        assert_eq!(next.to_u128(), plus_one + 1);
    }

    #[test]
    fn a_child_is_above_the_copied_id_whatever_the_clock_says() {
        // L27
        // The window of the finding was as wide as a step back of the
        // clock: for every clock at or below the copied time the old
        // code gave the copied ID plus 1. Now the child's first ID has
        // the copied time plus 1 millisecond, or the clock when that is
        // later, and the random bits of the call.
        let copied = 100_000u64;
        for (clock, time) in [
            (copied - 10_000, copied + 1),
            (copied - 999, copied + 1),
            (copied - 1, copied + 1),
            (copied, copied + 1),
            (copied + 1, copied + 1),
            (copied + 2, copied + 2),
            (MAX_UNIX_MILLIS, MAX_UNIX_MILLIS),
        ] {
            let mut parent = UlidGenerator::new();
            let before = parent.next_with(Ok(500), || PARENT, || Ok(copied)).unwrap();
            let mut child = forked(&parent);
            let id = child.next_with(Ok(77), || CHILD, || Ok(clock)).unwrap();
            assert_eq!(id, Ulid::from_parts(time, 77).unwrap(), "clock {clock}");
            assert!(id > before, "clock {clock}");
            assert_ne!(id.to_u128(), before.to_u128() + 1);
            assert_eq!(state(&child), (time, 77, true, Some(CHILD)));
            // From there the child counts on for itself.
            let next = child.next_with(Ok(1), || CHILD, || Ok(clock)).unwrap();
            assert_eq!(next.to_u128(), id.to_u128() + 1);
        }
        // A clock more than 10 seconds behind is a corrected clock, in a
        // child as in a parent: the generator starts again from it.
        for clock in [0, 1, copied - 10_001] {
            let mut parent = UlidGenerator::new();
            let before = parent.next_with(Ok(500), || PARENT, || Ok(copied)).unwrap();
            let mut child = forked(&parent);
            let id = child.next_with(Ok(77), || CHILD, || Ok(clock)).unwrap();
            assert_eq!(id, Ulid::from_parts(clock, 77).unwrap(), "clock {clock}");
            assert!(id < before);
        }
        // At the last millisecond there is no later one: the time
        // stays, the random bits of the call are taken, and the ID is
        // not the copied one plus 1.
        let mut parent = UlidGenerator::new();
        let before = parent
            .next_with(Ok(500), || PARENT, || Ok(MAX_UNIX_MILLIS))
            .unwrap();
        let mut child = forked(&parent);
        let id = child
            .next_with(Ok(77), || CHILD, || Ok(MAX_UNIX_MILLIS))
            .unwrap();
        assert_eq!(id, Ulid::from_parts(MAX_UNIX_MILLIS, 77).unwrap());
        assert_ne!(id.to_u128(), before.to_u128() + 1);
        let in_parent = parent
            .next_with(Ok(77), || PARENT, || Ok(MAX_UNIX_MILLIS))
            .unwrap();
        assert_eq!(in_parent.to_u128(), before.to_u128() + 1);

        // A full state is no error in the child: nothing is counted on.
        let mut parent = UlidGenerator::new();
        parent
            .next_with(Ok(RANDOM_MASK), || PARENT, || Ok(1_000))
            .unwrap();
        let mut child = forked(&parent);
        let error = parent
            .next_with(Ok(5), || PARENT, || Ok(1_000))
            .unwrap_err();
        assert_eq!(error.code(), codes::ULID_EXHAUSTED);
        let id = child.next_with(Ok(5), || CHILD, || Ok(1_000)).unwrap();
        assert_eq!(id, Ulid::from_parts(1_001, 5).unwrap());

        // The random value of the child is checked like any other, and
        // the error leaves the copy as it was.
        let mut child = forked(&parent);
        let before = state(&child);
        let error = child
            .next_with(Ok(1 << 80), || CHILD, || Ok(1_000))
            .unwrap_err();
        assert_eq!(error.code(), codes::ULID_INVALID_PARTS);
        assert_eq!(state(&child), before);
    }

    #[test]
    fn the_shared_state_of_a_child_moves_on() {
        // L27
        // The path of `Ulid::monotonic`: one state, used under one
        // program ID and then under another.
        let shared = Mutex::new(UlidGenerator::new());
        let before = shared_next(&shared, Ok(500), || PARENT, || Ok(1_000)).unwrap();
        let second = shared_next(&shared, Ok(1), || PARENT, || Ok(1_000)).unwrap();
        assert_eq!(second.to_u128(), before.to_u128() + 1);
        let in_child = shared_next(&shared, Ok(22), || CHILD, || Ok(1_000)).unwrap();
        assert_eq!(in_child, Ulid::from_parts(1_001, 22).unwrap());
        assert!(in_child > second);
        let next = shared_next(&shared, Ok(1), || CHILD, || Ok(999)).unwrap();
        assert_eq!(next.to_u128(), in_child.to_u128() + 1);
        // A child of the child: one more millisecond.
        let deeper = shared_next(&shared, Ok(7), || OTHER_CHILD, || Ok(998)).unwrap();
        assert_eq!(deeper, Ulid::from_parts(1_002, 7).unwrap());
        assert!(deeper > next);
    }

    #[test]
    fn random_runs_with_forks_never_give_the_copied_next_id() {
        // L27
        // Many states, each copied into a child at a clock at or below
        // the copied time. The child never returns what the parent
        // returns, and never the copied ID plus 1; its ID has the copied
        // time plus 1 millisecond and is above the parent's.
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut draw = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for round in 0..2_000 {
            let millis = draw() % (1 << 40);
            let mut parent = UlidGenerator::new();
            let mut last = parent
                .next_with(Ok(u128::from(draw())), || PARENT, || Ok(millis))
                .unwrap();
            for _ in 0..(round % 5) {
                last = parent
                    .next_with(Ok(u128::from(draw())), || PARENT, || Ok(millis))
                    .unwrap();
            }
            let mut child = forked(&parent);
            let clock = millis - draw() % (millis + 1).min(3);
            let child_random = u128::from(draw()) << 16 | 0xFFFF;
            let in_parent = parent
                .next_with(Ok(u128::from(draw())), || PARENT, || Ok(clock))
                .unwrap();
            let in_child = child
                .next_with(Ok(child_random), || CHILD, || Ok(clock))
                .unwrap();
            assert_eq!(in_parent.to_u128(), last.to_u128() + 1);
            assert_ne!(in_child, in_parent);
            assert_eq!(in_child.random(), child_random);
            assert_eq!(in_child.unix_millis(), millis + 1);
            assert!(in_child > last && in_child > in_parent);
        }
    }

    #[test]
    fn next_from_parts_does_not_look_at_the_program() {
        // L28
        // The caller's own clock and random value: the step is the same
        // in a parent and in a child, by design, and it leaves the note
        // of `next` alone.
        let mut parent = UlidGenerator::new();
        let before = parent.next_with(Ok(500), || PARENT, || Ok(1_000)).unwrap();
        let mut child = forked(&parent);
        let in_parent = parent.next_from_parts(1_000, 1).unwrap();
        let in_child = child.next_from_parts(1_000, 2).unwrap();
        assert_eq!(in_parent, in_child);
        assert_eq!(in_child.to_u128(), before.to_u128() + 1);
        assert_eq!(state(&child), (1_000, 501, true, Some(PARENT)));
        // `next` in the child still sees that it is a child.
        let fresh = child.next_with(Ok(8), || CHILD, || Ok(1_000)).unwrap();
        assert_eq!(fresh, Ulid::from_parts(1_001, 8).unwrap());

        // A state that only `next_from_parts` built has no note. The
        // first `next` counts on and writes one.
        let mut ids = UlidGenerator::new();
        let a = ids.next_from_parts(1_000, 5).unwrap();
        assert_eq!(state(&ids), (1_000, 5, true, None));
        let b = ids.next_with(Ok(9), || CHILD, || Ok(1_000)).unwrap();
        assert_eq!(b.to_u128(), a.to_u128() + 1);
        assert_eq!(state(&ids), (1_000, 6, true, Some(CHILD)));
    }

    #[cfg(unix)]
    #[test]
    fn the_real_calls_note_the_real_program() {
        // L27
        let mut ids = UlidGenerator::new();
        let a = ids.next().unwrap();
        assert_eq!(ids.user, Some(std::process::id()));
        assert_eq!(program_id(), std::process::id());
        // The same program: the sequence goes on.
        let b = ids.next().unwrap();
        assert!(a < b);
        // A note of another program, as a `fork` would leave it in a
        // child, with a time far ahead of the clock: the old code would
        // return that ULID plus 1.
        let mut copied = UlidGenerator {
            last_millis: MAX_UNIX_MILLIS,
            last_random: 5,
            started: true,
            clock_high: MAX_UNIX_MILLIS,
            user: Some(std::process::id() ^ 1),
        };
        let fresh = copied.next().unwrap();
        assert!(fresh.unix_millis() < MAX_UNIX_MILLIS);
        assert_eq!(copied.user, Some(std::process::id()));

        Ulid::monotonic().unwrap();
        let shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(shared.user, Some(std::process::id()));
    }

    #[test]
    fn a_poisoned_lock_is_recovered() {
        // L29
        let shared = Arc::new(Mutex::new(UlidGenerator::new()));
        let first = shared_next(&shared, Ok(5), || PARENT, || Ok(9)).unwrap();

        // One thread dies with the lock held ...
        let held = Arc::clone(&shared);
        let died = std::thread::spawn(move || {
            let _guard = held.lock().unwrap();
            panic!("dying with the lock held (this message belongs to the test)");
        })
        .join();
        assert!(died.is_err());
        assert!(shared.is_poisoned());

        // ... and one dies inside the clock, in the middle of a step.
        let second = shared_next(&shared, Ok(6), || PARENT, || Ok(9)).unwrap();
        assert!(!shared.is_poisoned());
        let inside = Arc::clone(&shared);
        let died = std::thread::spawn(move || {
            let _ = shared_next(
                &inside,
                Ok(7),
                || PARENT,
                || -> Result<u64> {
                    panic!("dying inside the clock (this message belongs to the test)")
                },
            );
        })
        .join();
        assert!(died.is_err());
        assert!(shared.is_poisoned());

        let third = shared_next(&shared, Ok(8), || PARENT, || Ok(9)).unwrap();
        assert!(!shared.is_poisoned());
        // No value was skipped or repeated.
        assert_eq!(second.to_u128(), first.to_u128() + 1);
        assert_eq!(third.to_u128(), second.to_u128() + 1);
    }

    #[cfg(unix)]
    #[test]
    fn the_real_shared_state_survives_poison() {
        // L29
        let before = Ulid::monotonic().unwrap();
        let died = std::thread::spawn(|| {
            let _held = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
            panic!("dying with the shared lock held (this message belongs to the test)");
        })
        .join();
        assert!(died.is_err());
        let a = Ulid::monotonic().unwrap();
        assert!(!SHARED.is_poisoned());
        let b = Ulid::monotonic().unwrap();
        assert!(before < a && a < b);
    }

    #[test]
    fn the_clock_is_read_inside_the_lock() {
        // The order of the clock readings is the order of the ULIDs only
        // if the reading is taken with the lock held. The random bits
        // and the program ID are read before it is taken.
        let shared = Mutex::new(UlidGenerator::new());
        let id = shared_next(
            &shared,
            Ok(1),
            || {
                assert!(shared.try_lock().is_ok(), "the lock is held too early");
                PARENT
            },
            || {
                assert!(shared.try_lock().is_err(), "the lock is not held");
                Ok(3)
            },
        )
        .unwrap();
        assert_eq!(id.unix_millis(), 3);
    }
}
