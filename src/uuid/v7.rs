// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The version 7 generator and its one shared state.
//!
//! RFC 9562 section 6.2, method 1: a counter of fixed length in the 12
//! bits after the version. The step, with `last` and `counter` as the
//! state and `seed` as 11 random bits:
//!
//! ```text
//! time = clock()?                          // Err before 1970 or past 2^48 - 1
//! if first call or time > last  { last = time; counter = seed }
//! else if counter < 0xFFF       { counter += 1 }
//! else if last == 2^48 - 1      { return Err(exhausted) }
//! else                          { last += 1; counter = seed }
//! ```
//!
//! Every path that returns `Ok` gives a pair (`last`, `counter`) above
//! the pair before it, and the pair is the top 64 bits of the UUID apart
//! from the fixed version bits. So each UUID is above the one before,
//! whatever the 62 random bits behind it are. Every path that returns
//! `Err` leaves the state as it was.

use std::sync::{Mutex, PoisonError};

use super::Uuid;
use crate::error::{Error, ErrorKind, Result, codes};
use crate::random;
use crate::util::clock::{self, MAX_UNIX_MILLIS};

/// The largest value of the 12-bit counter.
const COUNTER_MAX: u16 = 0x0FFF;

/// The bits of a fresh counter: 11 of the 12. The top bit starts as
/// zero, so at least 2 048 more UUIDs fit into the same millisecond.
const SEED_MASK: u16 = 0x07FF;

/// The state behind [`Uuid::v7`], one for the whole program.
static SHARED: Mutex<UuidV7Generator> = Mutex::new(UuidV7Generator::new());

impl Uuid {
    /// A new version 7 UUID: the time of the system clock in
    /// milliseconds, a 12-bit counter and 62 fresh random bits.
    ///
    /// **Each UUID is above every UUID this function returned before, on
    /// any thread of this program.** The price is that the time inside
    /// can differ from the clock: it stays behind after the clock stepped
    /// back, and it runs ahead when more UUIDs are made in one
    /// millisecond than the counter has room for. Nothing is promised
    /// between two programs. See the [module documentation](crate::uuid).
    ///
    /// The random bytes are read before the lock on the shared state is
    /// taken; the lock is held for the clock reading and a few integer
    /// steps only.
    ///
    /// # Errors
    ///
    /// - The errors of `xbase::random::fill`. On Windows and wasm that is
    ///   always `xbase.random.unsupported`; use
    ///   [`v7_from_parts`](Uuid::v7_from_parts) there.
    /// - `xbase.clock.before_epoch`, `xbase.clock.too_far`: the system
    ///   clock is before 1970 or past 2^48 - 1 milliseconds.
    /// - `xbase.uuid.exhausted`: the counter is full and the time in use
    ///   is 2^48 - 1.
    ///
    /// A call that fails changes nothing: the next UUID is still above
    /// all earlier ones.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    /// use xbase::uuid::Version;
    ///
    /// # #[cfg(unix)] {
    /// let first = Uuid::v7()?;
    /// let second = Uuid::v7()?;
    /// assert!(second > first);
    /// assert!(second.to_string() > first.to_string());
    /// assert_eq!(first.version(), Some(Version::V7));
    /// # }
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn v7() -> Result<Uuid> {
        shared_next(&SHARED, random::array::<10>(), clock::unix_millis)
    }
}

/// One step on a shared state. `random` was read by the caller, so no
/// lock is held while the operating system is asked for bytes.
fn shared_next(
    shared: &Mutex<UuidV7Generator>,
    random: Result<[u8; 10]>,
    clock: impl FnOnce() -> Result<u64>,
) -> Result<Uuid> {
    let random = random?;
    // A thread that died while it held the lock leaves a valid state
    // behind: `advance` writes it in one go, after everything that can
    // fail. So the poison mark is dropped and the state is used.
    let mut state = shared.lock().unwrap_or_else(PoisonError::into_inner);
    shared.clear_poison();
    let millis = clock()?;
    state.advance(millis, random)
}

/// Puts the fields of a version 7 UUID together. Only the low 48 bits of
/// `millis`, the low 12 bits of `rand_a` and the low 62 bits of `rand_b`
/// are used.
pub(super) const fn compose(millis: u64, rand_a: u16, rand_b: [u8; 8]) -> Uuid {
    let [_, _, t0, t1, t2, t3, t4, t5] = millis.to_be_bytes();
    let [a0, a1] = rand_a.to_be_bytes();
    let [b0, b1, b2, b3, b4, b5, b6, b7] = rand_b;
    Uuid([
        t0,
        t1,
        t2,
        t3,
        t4,
        t5,
        0x70 | (a0 & 0x0F),
        a1,
        0x80 | (b0 & 0x3F),
        b1,
        b2,
        b3,
        b4,
        b5,
        b6,
        b7,
    ])
}

/// A version 7 generator as a value: the same rules as [`Uuid::v7`], with
/// its own state. Use it for one generator per shard, or with your own
/// clock and random bytes through
/// [`next_from_parts`](UuidV7Generator::next_from_parts).
///
/// Each UUID from one generator is above the ones it made before. Two
/// generators know nothing of each other.
///
/// # Examples
///
/// ```
/// use xbase::uuid::UuidV7Generator;
///
/// let mut generator = UuidV7Generator::new();
/// let first = generator.next_from_parts(1_645_557_742_000, [1; 10])?;
/// let second = generator.next_from_parts(1_645_557_742_000, [2; 10])?;
/// // The clock steps back: the time of the last UUID is kept.
/// let third = generator.next_from_parts(1_645_557_000_000, [3; 10])?;
/// assert!(first < second && second < third);
/// assert_eq!(third.unix_millis(), Some(1_645_557_742_000));
/// # Ok::<(), xbase::Error>(())
/// ```
#[derive(Debug)]
pub struct UuidV7Generator {
    /// The time in the last UUID. Never above `MAX_UNIX_MILLIS`.
    last_millis: u64,
    /// The counter in the last UUID. Never above `COUNTER_MAX`.
    counter: u16,
    /// False until the first UUID was made.
    started: bool,
}

impl UuidV7Generator {
    /// A generator that has made no UUID yet.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::uuid::UuidV7Generator;
    ///
    /// let mut generator = UuidV7Generator::new();
    /// let id = generator.next_from_parts(0, [0; 10])?;
    /// assert_eq!(id.to_string(), "00000000-0000-7000-8000-000000000000");
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub const fn new() -> UuidV7Generator {
        UuidV7Generator {
            last_millis: 0,
            counter: 0,
            started: false,
        }
    }

    /// The next UUID, from the system clock and the random source of the
    /// operating system. Each one is above the one before.
    ///
    /// # Errors
    ///
    /// Those of [`Uuid::v7`]. A call that fails changes nothing in the
    /// generator.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::uuid::UuidV7Generator;
    ///
    /// # #[cfg(unix)] {
    /// let mut generator = UuidV7Generator::new();
    /// let first = generator.next()?;
    /// let second = generator.next()?;
    /// assert!(second > first);
    /// # }
    /// # Ok::<(), xbase::Error>(())
    /// ```
    // The name is fixed by the plan. This is not an iterator: it can fail,
    // and it never ends.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Uuid> {
        self.next_with(random::array::<10>(), clock::unix_millis)
    }

    /// The next UUID, from a time in milliseconds since 1970 and ten
    /// random bytes the caller gives. Each one is above the one before,
    /// also when the time goes back.
    ///
    /// - A time above the time of the last UUID starts a new millisecond:
    ///   the counter is set to the low 11 bits of the first two bytes of
    ///   `random`.
    /// - A time equal to it or below it keeps the time of the last UUID
    ///   and adds 1 to the counter. The first two bytes of `random` are
    ///   not used.
    /// - When the counter is full (`0xFFF`), the time moves 1 millisecond
    ///   past the time of the last UUID and the counter is set as for a
    ///   new millisecond.
    /// - The last eight bytes of `random` fill the 62 bits after the
    ///   variant, as in [`Uuid::v7_from_parts`].
    ///
    /// # Errors
    ///
    /// - `xbase.clock.too_far`: `unix_millis` is above 2^48 - 1.
    /// - `xbase.uuid.exhausted`: the counter is full and the time of the
    ///   last UUID is 2^48 - 1.
    ///
    /// A call that fails changes nothing in the generator.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::uuid::UuidV7Generator;
    ///
    /// let mut generator = UuidV7Generator::new();
    /// let random = [0x01, 0x23, 0, 0, 0, 0, 0, 0, 0, 0xAA];
    /// let first = generator.next_from_parts(5, random)?;
    /// let second = generator.next_from_parts(5, random)?;
    /// assert_eq!(first.to_string(), "00000000-0005-7123-8000-0000000000aa");
    /// assert_eq!(second.to_string(), "00000000-0005-7124-8000-0000000000aa");
    ///
    /// let error = generator.next_from_parts(1 << 48, random).unwrap_err();
    /// assert_eq!(error.code(), "xbase.clock.too_far");
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn next_from_parts(&mut self, unix_millis: u64, random: [u8; 10]) -> Result<Uuid> {
        self.advance(unix_millis, random)
    }

    /// `next` with the two sources given by the caller. The random bytes
    /// come first, as in the shared form, so that a platform with no
    /// random source fails before its clock is read.
    fn next_with(
        &mut self,
        random: Result<[u8; 10]>,
        clock: impl FnOnce() -> Result<u64>,
    ) -> Result<Uuid> {
        let random = random?;
        let millis = clock()?;
        self.advance(millis, random)
    }

    /// The state step. The state is written at the end, after every
    /// check, so an error leaves it as it was.
    fn advance(&mut self, millis: u64, random: [u8; 10]) -> Result<Uuid> {
        let millis = clock::check_millis(u128::from(millis))?;
        let [a0, a1, rand_b @ ..] = random;
        let seed = u16::from_be_bytes([a0, a1]) & SEED_MASK;
        let (time, counter) = if !self.started || millis > self.last_millis {
            (millis, seed)
        } else if self.counter < COUNTER_MAX {
            (self.last_millis, self.counter.saturating_add(1))
        } else if self.last_millis >= MAX_UNIX_MILLIS {
            return Err(Error::new(
                ErrorKind::Exhausted,
                codes::UUID_EXHAUSTED,
                "the counter is full at the last millisecond a UUID can hold",
            ));
        } else {
            (self.last_millis.saturating_add(1), seed)
        };
        self.last_millis = time;
        self.counter = counter;
        self.started = true;
        Ok(compose(time, counter, rand_b))
    }
}

/// The same as [`UuidV7Generator::new`].
impl Default for UuidV7Generator {
    fn default() -> UuidV7Generator {
        UuidV7Generator::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::{Duration, UNIX_EPOCH};

    fn failing_random() -> Result<[u8; 10]> {
        Err(Error::new(
            ErrorKind::Unavailable,
            codes::RANDOM_READ_FAILED,
            "injected",
        ))
    }

    fn counter_of(uuid: Uuid) -> u16 {
        let bytes = uuid.to_bytes();
        u16::from_be_bytes([bytes[6] & 0x0F, bytes[7]])
    }

    #[test]
    fn a_random_failure_changes_nothing() {
        // U15
        let mut generator = UuidV7Generator::new();
        // Before the first UUID: the clock must not even be read.
        let error = generator
            .next_with(failing_random(), || panic!("the clock was read"))
            .unwrap_err();
        assert_eq!(error.code(), codes::RANDOM_READ_FAILED);
        assert!(!generator.started);

        let first = generator.next_with(Ok([0x01; 10]), || Ok(1_000)).unwrap();
        assert_eq!(counter_of(first), 0x101);
        let before = (generator.last_millis, generator.counter, generator.started);
        for _ in 0..3 {
            let error = generator
                .next_with(failing_random(), || panic!("the clock was read"))
                .unwrap_err();
            assert_eq!(error.code(), codes::RANDOM_READ_FAILED);
        }
        assert_eq!(
            before,
            (generator.last_millis, generator.counter, generator.started)
        );
        // The next good call neither skips a counter value nor repeats one.
        let second = generator.next_with(Ok([0x02; 10]), || Ok(1_000)).unwrap();
        assert_eq!(counter_of(second), 0x102);
        assert!(second > first);

        // The same through the shared form.
        let shared = Mutex::new(UuidV7Generator::new());
        let a = shared_next(&shared, Ok([0x03; 10]), || Ok(7)).unwrap();
        let error =
            shared_next(&shared, failing_random(), || panic!("the clock was read")).unwrap_err();
        assert_eq!(error.code(), codes::RANDOM_READ_FAILED);
        assert!(!shared.is_poisoned());
        let b = shared_next(&shared, Ok([0x04; 10]), || Ok(7)).unwrap();
        assert_eq!(counter_of(b), counter_of(a) + 1);
    }

    #[test]
    fn a_clock_failure_changes_nothing() {
        // U13
        let before_epoch = || clock::millis_of(UNIX_EPOCH - Duration::from_millis(1));
        let too_far = || clock::millis_of(UNIX_EPOCH + Duration::from_millis(MAX_UNIX_MILLIS + 1));

        let mut generator = UuidV7Generator::new();
        let error = generator.next_with(Ok([0; 10]), before_epoch).unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_BEFORE_EPOCH);
        assert_eq!(error.kind(), ErrorKind::OutOfRange);
        let error = generator.next_with(Ok([0; 10]), too_far).unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_TOO_FAR);
        assert_eq!(error.kind(), ErrorKind::OutOfRange);
        assert!(!generator.started);

        let first = generator.next_with(Ok([0x01; 10]), || Ok(50)).unwrap();
        assert!(generator.next_with(Ok([0; 10]), before_epoch).is_err());
        assert!(generator.next_with(Ok([0; 10]), too_far).is_err());
        let second = generator.next_with(Ok([0x01; 10]), || Ok(50)).unwrap();
        assert_eq!(counter_of(second), counter_of(first) + 1);

        let shared = Mutex::new(UuidV7Generator::new());
        let a = shared_next(&shared, Ok([0x03; 10]), || Ok(7)).unwrap();
        let error = shared_next(&shared, Ok([0; 10]), before_epoch).unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_BEFORE_EPOCH);
        let error = shared_next(&shared, Ok([0; 10]), too_far).unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_TOO_FAR);
        let b = shared_next(&shared, Ok([0x04; 10]), || Ok(7)).unwrap();
        assert_eq!(counter_of(b), counter_of(a) + 1);
    }

    #[test]
    fn a_poisoned_lock_is_recovered() {
        // U16
        let shared = Arc::new(Mutex::new(UuidV7Generator::new()));
        let first = shared_next(&shared, Ok([0x05; 10]), || Ok(9)).unwrap();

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
        let second = shared_next(&shared, Ok([0x06; 10]), || Ok(9)).unwrap();
        assert!(!shared.is_poisoned());
        let inside = Arc::clone(&shared);
        let died = std::thread::spawn(move || {
            let _ = shared_next(&inside, Ok([0x07; 10]), || -> Result<u64> {
                panic!("dying inside the clock (this message belongs to the test)")
            });
        })
        .join();
        assert!(died.is_err());
        assert!(shared.is_poisoned());

        let third = shared_next(&shared, Ok([0x08; 10]), || Ok(9)).unwrap();
        assert!(!shared.is_poisoned());
        assert!(first < second && second < third);
        // No value was skipped or repeated.
        assert_eq!(counter_of(second), counter_of(first) + 1);
        assert_eq!(counter_of(third), counter_of(second) + 1);
    }

    #[cfg(unix)]
    #[test]
    fn the_real_shared_state_survives_poison() {
        // U16
        let before = Uuid::v7().unwrap();
        let died = std::thread::spawn(|| {
            let _guard = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
            panic!("dying with the shared lock held (this message belongs to the test)");
        })
        .join();
        assert!(died.is_err());
        let after = Uuid::v7().unwrap();
        let again = Uuid::v7().unwrap();
        assert!(before < after && after < again);
    }

    #[test]
    fn the_clock_is_read_inside_the_lock() {
        // The order of the clock readings is the order of the UUIDs only
        // if the reading is taken with the lock held.
        let shared = Mutex::new(UuidV7Generator::new());
        let uuid = shared_next(&shared, Ok([0; 10]), || {
            assert!(shared.try_lock().is_err(), "the lock is not held");
            Ok(3)
        })
        .unwrap();
        assert_eq!(uuid.unix_millis(), Some(3));
    }

    #[test]
    fn compose_masks_its_parts() {
        let uuid = compose(u64::MAX, 0xFFFF, [0xFF; 8]);
        assert_eq!(uuid.to_string(), "ffffffff-ffff-7fff-bfff-ffffffffffff");
        let uuid = compose(0, 0, [0; 8]);
        assert_eq!(uuid.to_string(), "00000000-0000-7000-8000-000000000000");
    }
}
