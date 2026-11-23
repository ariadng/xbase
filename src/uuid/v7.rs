// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The version 7 generator and its one shared state.
//!
//! RFC 9562 section 6.2, method 1: a counter of fixed length in the 12
//! bits after the version. The step, with `last` and `counter` as the
//! state, `high` as the largest clock reading seen, and `seed` as 11
//! random bits:
//!
//! ```text
//! time = clock()?                          // Err before 1970 or past 2^48 - 1
//! if first call or time > last  { last = time; counter = seed }
//! else if high - time > 10 s    { last = time; counter = seed }   // the clock was corrected
//! else if counter < 0xFFF       { counter += 1 }
//! else if last == 2^48 - 1      { return Err(exhausted) }
//! else                          { last += 1; counter = seed }
//! high = time on a correction, else max(high, time)
//! ```
//!
//! Every path that returns `Ok`, but the second, gives a pair (`last`,
//! `counter`) above the pair before it, and the pair is the top 64 bits
//! of the UUID apart from the fixed version bits. So each UUID is above
//! the one before, whatever the 62 random bits behind it are. Every path
//! that returns `Err` leaves the state as it was.
//!
//! # A clock that was wrong
//!
//! The second path is there so that one wrong reading of the clock is
//! not kept for good (finding S4 of the security review). A clock that
//! reads a little behind the largest reading seen (up to 10 seconds) is
//! a clock that stepped back: the time of the last UUID is kept and the
//! counter goes up. A clock that reads **more than 10 seconds** behind
//! the largest reading seen is a clock that was wrong and has been set
//! right: the generator starts again from that reading, with a fresh
//! counter. **The order of UUIDs holds except across such a correction**:
//! the UUIDs made after it are below the ones made while the clock was
//! ahead. Without this rule, one reading far in the future would set
//! the time of every later UUID until the program ends, and a reading at
//! the last millisecond would leave the generator returning
//! `xbase.uuid.exhausted` for ever.
//!
//! "The largest reading seen" is kept apart from the time of the last
//! UUID on purpose. The time of the last UUID runs ahead of the clock
//! when a counter is full; that is not a wrong clock and never starts
//! the generator again.
//!
//! # After a `fork`
//!
//! One more rule, for [`Uuid::v7`] and [`UuidV7Generator::next`] only:
//! the state remembers the ID of the running program that used it last.
//! When a call finds another ID, the state is a copy that a `fork` made.
//! The call then does not count on from the copied counter: it takes the
//! step of a full counter (the time moves 1 millisecond past the copied
//! time, the counter is set from fresh random bits), or the step of a
//! new millisecond when the clock is already past the copied time. Both
//! give a pair above the copied one.

use std::sync::{Mutex, PoisonError};

use super::Uuid;
use crate::error::{Error, ErrorKind, Result, codes};
use crate::limits::ID_CLOCK_BACK_MILLIS;
use crate::random;
use crate::util::clock::{self, MAX_UNIX_MILLIS};

/// The largest value of the 12-bit counter.
const COUNTER_MAX: u16 = 0x0FFF;

/// The bits of a fresh counter: 11 of the 12. The top bit starts as
/// zero, so at least 2 048 more UUIDs fit into the same millisecond.
const SEED_MASK: u16 = 0x07FF;

/// The number the operating system gives the running program. A state
/// that was last used under another number is a copy made by a `fork`.
///
/// This is the one place of the library that asks for it; the ULID
/// generator calls this function too.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub(crate) fn program_id() -> u32 {
    std::process::id()
}

/// On wasm without an operating system there is no such number, and std
/// would stop the program when asked for one. There is no `fork` there
/// either, so one fixed number is right.
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
pub(crate) fn program_id() -> u32 {
    0
}

/// The state behind [`Uuid::v7`], one for the whole program.
static SHARED: Mutex<UuidV7Generator> = Mutex::new(UuidV7Generator::new());

impl Uuid {
    /// A new version 7 UUID: the time of the system clock in
    /// milliseconds, a 12-bit counter and 62 fresh random bits.
    ///
    /// **Each UUID is above every UUID this function returned before, on
    /// any thread of this program, except across a correction of the
    /// clock by more than 10 seconds backwards** (see below). The price
    /// is that the time inside can differ from the clock: it does not go
    /// back when the clock steps back by up to 10 seconds, and it runs
    /// ahead when more UUIDs are made in one millisecond than the
    /// counter has room for. Nothing is promised between two programs.
    /// See the [module documentation](crate::uuid).
    ///
    /// # When the clock was wrong
    ///
    /// A clock that reads more than 10 seconds behind the largest
    /// reading this function has seen is taken as a clock that was wrong
    /// and has been set right. The generator starts again from that
    /// reading, with a fresh counter. The UUIDs made from then on are
    /// **below** the ones made while the clock was ahead; among
    /// themselves they go up again. So one wrong reading of the clock,
    /// far ahead, changes the UUIDs only until the clock is right again,
    /// and not for the rest of the program's life.
    ///
    /// The random bytes are read before the lock on the shared state is
    /// taken; the lock is held for the clock reading and a few integer
    /// steps only.
    ///
    /// # After a `fork`
    ///
    /// The child of a `fork` gets a copy of the shared state. Its first
    /// call sees that and does not count on from the copied counter: it
    /// moves the time 1 millisecond past the copied time (or to the
    /// clock, when that is later) and sets the counter from fresh random
    /// bits. So the UUIDs of the child stay above every UUID made before
    /// the `fork`. Between the parent and the child nothing is promised
    /// but that their UUIDs differ in the random bits.
    ///
    /// **Do not `fork` a program with several threads while another
    /// thread may be making an ID.** That thread can hold the lock of
    /// the shared state, or of the random source, at the instant of the
    /// `fork`; the copy in the child then stays locked and the child's
    /// next call waits for ever. Call `fork` while the program has one
    /// thread, or make the IDs of the child with a [`UuidV7Generator`]
    /// of its own: that takes the lock of the shared state out of the
    /// matter, and [`next_from_parts`](UuidV7Generator::next_from_parts)
    /// with a time and bytes the child got elsewhere takes no lock at
    /// all.
    ///
    /// # Errors
    ///
    /// - The errors of `xbase::random::fill`. On Windows and wasm that is
    ///   always `xbase.random.unsupported`; use
    ///   [`v7_from_parts`](Uuid::v7_from_parts) there.
    /// - `xbase.clock.before_epoch`, `xbase.clock.too_far`: the system
    ///   clock is before 1970 or past 2^48 - 1 milliseconds.
    /// - `xbase.uuid.exhausted`: the counter is full and the time in use
    ///   is 2^48 - 1. Calls work again once the clock reads more than 10
    ///   seconds below that.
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
        shared_next(
            &SHARED,
            random::array::<10>(),
            program_id,
            clock::unix_millis,
        )
    }
}

/// One step on a shared state. `random` was read by the caller, so no
/// lock is held while the operating system is asked for bytes. `user`
/// gives the ID of the running program; it is asked only when there are
/// random bytes.
fn shared_next(
    shared: &Mutex<UuidV7Generator>,
    random: Result<[u8; 10]>,
    user: impl FnOnce() -> u32,
    clock: impl FnOnce() -> Result<u64>,
) -> Result<Uuid> {
    let random = random?;
    let user = user();
    // A thread that died while it held the lock leaves a valid state
    // behind: `advance` writes it in one go, after everything that can
    // fail. So the poison mark is dropped and the state is used.
    let mut state = shared.lock().unwrap_or_else(PoisonError::into_inner);
    shared.clear_poison();
    let millis = clock()?;
    state.advance(Some(user), millis, random)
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
/// Each UUID from one generator is above the ones it made before, except
/// across a correction of the clock by more than 10 seconds backwards
/// (see [`Uuid::v7`]). Two generators know nothing of each other.
///
/// # After a `fork`
///
/// A `fork` copies a generator like all other memory. [`next`] notes the
/// ID of the running program in the generator, and when it finds itself
/// in another program it does not count on from the copied counter; see
/// [`Uuid::v7`]. [`next_from_parts`] does not look at where it runs: the
/// time and the bytes are the caller's, and so is the care after a
/// `fork`. With the same time and bytes, parent and child get the same
/// UUID from it.
///
/// [`next`]: UuidV7Generator::next
/// [`next_from_parts`]: UuidV7Generator::next_from_parts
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
/// let third = generator.next_from_parts(1_645_557_741_000, [3; 10])?;
/// assert!(first < second && second < third);
/// assert_eq!(third.unix_millis(), Some(1_645_557_742_000));
/// // More than 10 seconds back: the clock was wrong and was set right.
/// // The generator starts again from the new time.
/// let fourth = generator.next_from_parts(1_645_557_000_000, [4; 10])?;
/// assert!(fourth < first);
/// assert_eq!(fourth.unix_millis(), Some(1_645_557_000_000));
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
    /// The largest clock reading given so far, or the reading that
    /// started the generator again after a correction of the clock.
    clock_high: u64,
    /// The ID of the running program at the last UUID that `next` or
    /// `Uuid::v7` made. `None` until then; `next_from_parts` leaves it
    /// alone.
    user: Option<u32>,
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
            clock_high: 0,
            user: None,
        }
    }

    /// The next UUID, from the system clock and the random source of the
    /// operating system. Each one is above the one before, except across
    /// a correction of the clock by more than 10 seconds backwards (see
    /// [`Uuid::v7`]).
    ///
    /// # Errors
    ///
    /// Those of [`Uuid::v7`]. A call that fails changes nothing in the
    /// generator.
    ///
    /// After a `fork` the first call in the child does not count on from
    /// the copied counter, as described at [`Uuid::v7`].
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
        self.next_with(random::array::<10>(), program_id, clock::unix_millis)
    }

    /// The next UUID, from a time in milliseconds since 1970 and ten
    /// random bytes the caller gives. Each one is above the one before,
    /// also when the time goes back by up to 10 seconds.
    ///
    /// - A time above the time of the last UUID starts a new millisecond:
    ///   the counter is set to the low 11 bits of the first two bytes of
    ///   `random`.
    /// - A time equal to it or below it keeps the time of the last UUID
    ///   and adds 1 to the counter. The first two bytes of `random` are
    ///   not used.
    /// - **A time more than 10 seconds below the largest time this
    ///   generator was ever given** is taken as a clock that was wrong
    ///   and has been set right: the generator starts again from that
    ///   time, with the counter set as for a new millisecond. The UUID is
    ///   then below the ones before it. This is the one case in which
    ///   the order does not hold. It is the same rule as in
    ///   [`Uuid::v7`], because this is the same state step with the
    ///   caller's clock.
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
    /// This function looks at nothing but its arguments and the UUIDs
    /// made before: not at the clock, not at the random source, and not
    /// at which program it runs in. After a `fork`, parent and child
    /// that give the same time and bytes get the same UUID.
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
        self.advance(None, unix_millis, random)
    }

    /// `next` with the three sources given by the caller. The random
    /// bytes come first, as in the shared form, so that a platform with
    /// no random source fails before anything else is asked.
    fn next_with(
        &mut self,
        random: Result<[u8; 10]>,
        user: impl FnOnce() -> u32,
        clock: impl FnOnce() -> Result<u64>,
    ) -> Result<Uuid> {
        let random = random?;
        let user = user();
        let millis = clock()?;
        self.advance(Some(user), millis, random)
    }

    /// The state step. The state is written at the end, after every
    /// check, so an error leaves it as it was.
    ///
    /// `user` is the ID of the running program, or `None` for a call
    /// with the caller's own time and bytes. When it differs from the ID
    /// the state holds, the state was copied by a `fork`, and the copied
    /// counter is not counted on: the step is the one of a full counter.
    /// At the last millisecond that step does not exist, so the counter
    /// goes on there; the 62 random bits still tell parent and child
    /// apart.
    fn advance(&mut self, user: Option<u32>, millis: u64, random: [u8; 10]) -> Result<Uuid> {
        let millis = clock::check_millis(u128::from(millis))?;
        let [a0, a1, rand_b @ ..] = random;
        let seed = u16::from_be_bytes([a0, a1]) & SEED_MASK;
        let copied = match (user, self.user) {
            (Some(here), Some(there)) => here != there,
            _ => false,
        };
        // More than ten seconds behind the largest reading seen: the
        // clock was wrong and has been set right. See the top of the
        // file.
        let corrected =
            self.started && self.clock_high.saturating_sub(millis) > ID_CLOCK_BACK_MILLIS;
        let (time, counter) = if !self.started || corrected || millis > self.last_millis {
            (millis, seed)
        } else if copied && self.last_millis < MAX_UNIX_MILLIS {
            (self.last_millis.saturating_add(1), seed)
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
        self.clock_high = if corrected || !self.started {
            millis
        } else {
            self.clock_high.max(millis)
        };
        self.started = true;
        if user.is_some() {
            self.user = user;
        }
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
            .next_with(
                failing_random(),
                || panic!("the program ID was read"),
                || panic!("the clock was read"),
            )
            .unwrap_err();
        assert_eq!(error.code(), codes::RANDOM_READ_FAILED);
        assert!(!generator.started);

        let first = generator
            .next_with(Ok([0x01; 10]), || 1, || Ok(1_000))
            .unwrap();
        assert_eq!(counter_of(first), 0x101);
        let before = (generator.last_millis, generator.counter, generator.started);
        for _ in 0..3 {
            let error = generator
                .next_with(
                    failing_random(),
                    || panic!("the program ID was read"),
                    || panic!("the clock was read"),
                )
                .unwrap_err();
            assert_eq!(error.code(), codes::RANDOM_READ_FAILED);
        }
        assert_eq!(
            before,
            (generator.last_millis, generator.counter, generator.started)
        );
        // The next good call neither skips a counter value nor repeats one.
        let second = generator
            .next_with(Ok([0x02; 10]), || 1, || Ok(1_000))
            .unwrap();
        assert_eq!(counter_of(second), 0x102);
        assert!(second > first);

        // The same through the shared form.
        let shared = Mutex::new(UuidV7Generator::new());
        let a = shared_next(&shared, Ok([0x03; 10]), || 1, || Ok(7)).unwrap();
        let error = shared_next(
            &shared,
            failing_random(),
            || panic!("the program ID was read"),
            || panic!("the clock was read"),
        )
        .unwrap_err();
        assert_eq!(error.code(), codes::RANDOM_READ_FAILED);
        assert!(!shared.is_poisoned());
        let b = shared_next(&shared, Ok([0x04; 10]), || 1, || Ok(7)).unwrap();
        assert_eq!(counter_of(b), counter_of(a) + 1);
    }

    #[test]
    fn a_clock_failure_changes_nothing() {
        // U13
        let before_epoch = || clock::millis_of(UNIX_EPOCH - Duration::from_millis(1));
        let too_far = || clock::millis_of(UNIX_EPOCH + Duration::from_millis(MAX_UNIX_MILLIS + 1));

        let mut generator = UuidV7Generator::new();
        let error = generator
            .next_with(Ok([0; 10]), || 1, before_epoch)
            .unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_BEFORE_EPOCH);
        assert_eq!(error.kind(), ErrorKind::OutOfRange);
        let error = generator.next_with(Ok([0; 10]), || 1, too_far).unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_TOO_FAR);
        assert_eq!(error.kind(), ErrorKind::OutOfRange);
        assert!(!generator.started);

        let first = generator
            .next_with(Ok([0x01; 10]), || 1, || Ok(50))
            .unwrap();
        assert!(
            generator
                .next_with(Ok([0; 10]), || 1, before_epoch)
                .is_err()
        );
        assert!(generator.next_with(Ok([0; 10]), || 1, too_far).is_err());
        let second = generator
            .next_with(Ok([0x01; 10]), || 1, || Ok(50))
            .unwrap();
        assert_eq!(counter_of(second), counter_of(first) + 1);

        let shared = Mutex::new(UuidV7Generator::new());
        let a = shared_next(&shared, Ok([0x03; 10]), || 1, || Ok(7)).unwrap();
        let error = shared_next(&shared, Ok([0; 10]), || 1, before_epoch).unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_BEFORE_EPOCH);
        let error = shared_next(&shared, Ok([0; 10]), || 1, too_far).unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_TOO_FAR);
        let b = shared_next(&shared, Ok([0x04; 10]), || 1, || Ok(7)).unwrap();
        assert_eq!(counter_of(b), counter_of(a) + 1);
    }

    #[test]
    fn a_poisoned_lock_is_recovered() {
        // U16
        let shared = Arc::new(Mutex::new(UuidV7Generator::new()));
        let first = shared_next(&shared, Ok([0x05; 10]), || 1, || Ok(9)).unwrap();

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
        let second = shared_next(&shared, Ok([0x06; 10]), || 1, || Ok(9)).unwrap();
        assert!(!shared.is_poisoned());
        let inside = Arc::clone(&shared);
        let died = std::thread::spawn(move || {
            let _ = shared_next(
                &inside,
                Ok([0x07; 10]),
                || 1,
                || -> Result<u64> {
                    panic!("dying inside the clock (this message belongs to the test)")
                },
            );
        })
        .join();
        assert!(died.is_err());
        assert!(shared.is_poisoned());

        let third = shared_next(&shared, Ok([0x08; 10]), || 1, || Ok(9)).unwrap();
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
        let uuid = shared_next(
            &shared,
            Ok([0; 10]),
            || {
                assert!(shared.try_lock().is_ok(), "the lock is held too early");
                1
            },
            || {
                assert!(shared.try_lock().is_err(), "the lock is not held");
                Ok(3)
            },
        )
        .unwrap();
        assert_eq!(uuid.unix_millis(), Some(3));
    }

    /// The program IDs of the fork tests: a parent and two children.
    const PARENT: u32 = 4_000;
    const CHILD: u32 = 4_001;
    const OTHER_CHILD: u32 = 4_002;

    type State = (u64, u16, bool, Option<u32>);

    fn state(generator: &UuidV7Generator) -> State {
        (
            generator.last_millis,
            generator.counter,
            generator.started,
            generator.user,
        )
    }

    /// What a `fork` does to a generator: the same memory, twice.
    fn forked(generator: &UuidV7Generator) -> UuidV7Generator {
        UuidV7Generator {
            last_millis: generator.last_millis,
            counter: generator.counter,
            started: generator.started,
            clock_high: generator.clock_high,
            user: generator.user,
        }
    }

    fn time_of(uuid: Uuid) -> u64 {
        let [t0, t1, t2, t3, t4, t5, ..] = uuid.to_bytes();
        u64::from_be_bytes([0, 0, t0, t1, t2, t3, t4, t5])
    }

    /// Ten bytes with this counter seed in front.
    fn seeded(seed: u16, tail: u8) -> [u8; 10] {
        let [a0, a1] = seed.to_be_bytes();
        [a0, a1, tail, tail, tail, tail, tail, tail, tail, tail]
    }

    #[test]
    fn a_child_of_a_fork_does_not_count_on() {
        // U46
        // Review finding C1, for version 7. The copied counter is not
        // used again: the time moves 1 millisecond on and the counter is
        // set from the random bytes of the call.
        let mut parent = UuidV7Generator::new();
        let before = parent
            .next_with(Ok(seeded(0x300, 1)), || PARENT, || Ok(1_000))
            .unwrap();
        assert_eq!((time_of(before), counter_of(before)), (1_000, 0x300));
        let mut child = forked(&parent);
        let mut other = forked(&parent);

        let in_parent = parent
            .next_with(Ok(seeded(0x111, 2)), || PARENT, || Ok(1_000))
            .unwrap();
        let in_child = child
            .next_with(Ok(seeded(0x022, 3)), || CHILD, || Ok(1_000))
            .unwrap();
        let in_other = other
            .next_with(Ok(seeded(0x7FF, 4)), || OTHER_CHILD, || Ok(1_000))
            .unwrap();
        assert_eq!((time_of(in_parent), counter_of(in_parent)), (1_000, 0x301));
        assert_eq!((time_of(in_child), counter_of(in_child)), (1_001, 0x022));
        assert_eq!((time_of(in_other), counter_of(in_other)), (1_001, 0x7FF));
        // Every side is above what was made before the `fork`.
        assert!(in_parent > before && in_child > before && in_other > before);
        assert_eq!(state(&child), (1_001, 0x022, true, Some(CHILD)));

        // From then on each side counts for itself.
        let next = child
            .next_with(Ok(seeded(0x555, 5)), || CHILD, || Ok(1_000))
            .unwrap();
        assert_eq!((time_of(next), counter_of(next)), (1_001, 0x023));
        let next = parent
            .next_with(Ok(seeded(0x555, 5)), || PARENT, || Ok(1_000))
            .unwrap();
        assert_eq!((time_of(next), counter_of(next)), (1_000, 0x302));
    }

    #[test]
    fn a_child_stays_above_the_copied_state_for_every_clock() {
        // U46
        for (clock, time) in [
            (0, 1_001),
            (999, 1_001),
            (1_000, 1_001),
            (1_001, 1_001),
            (1_002, 1_002),
            (MAX_UNIX_MILLIS, MAX_UNIX_MILLIS),
        ] {
            let mut parent = UuidV7Generator::new();
            let before = parent
                .next_with(Ok(seeded(0x7FF, 1)), || PARENT, || Ok(1_000))
                .unwrap();
            let mut child = forked(&parent);
            let id = child
                .next_with(Ok(seeded(0x004, 2)), || CHILD, || Ok(clock))
                .unwrap();
            assert_eq!((time_of(id), counter_of(id)), (time, 0x004), "{clock}");
            assert!(id > before);
            assert_eq!(state(&child), (time, 0x004, true, Some(CHILD)));
        }

        // Through the shared form, and a child of the child.
        let shared = Mutex::new(UuidV7Generator::new());
        let a = shared_next(&shared, Ok(seeded(0x300, 1)), || PARENT, || Ok(50)).unwrap();
        let b = shared_next(&shared, Ok(seeded(0x001, 1)), || PARENT, || Ok(50)).unwrap();
        let c = shared_next(&shared, Ok(seeded(0x002, 1)), || CHILD, || Ok(50)).unwrap();
        let d = shared_next(&shared, Ok(seeded(0x003, 1)), || CHILD, || Ok(50)).unwrap();
        let e = shared_next(&shared, Ok(seeded(0x004, 1)), || OTHER_CHILD, || Ok(7)).unwrap();
        assert_eq!((time_of(b), counter_of(b)), (50, 0x301));
        assert_eq!((time_of(c), counter_of(c)), (51, 0x002));
        assert_eq!((time_of(d), counter_of(d)), (51, 0x003));
        assert_eq!((time_of(e), counter_of(e)), (52, 0x004));
        assert!(a < b && b < c && c < d && d < e);
    }

    #[test]
    fn a_child_at_the_last_millisecond() {
        // U46
        // There is no later millisecond to move to. The counter goes on,
        // and the 62 random bits tell parent and child apart.
        let mut parent = UuidV7Generator::new();
        let before = parent
            .next_with(Ok(seeded(0x7FE, 1)), || PARENT, || Ok(MAX_UNIX_MILLIS))
            .unwrap();
        let mut child = forked(&parent);
        let id = child
            .next_with(Ok(seeded(0x004, 2)), || CHILD, || Ok(MAX_UNIX_MILLIS - 5))
            .unwrap();
        assert_eq!((time_of(id), counter_of(id)), (MAX_UNIX_MILLIS, 0x7FF));
        assert!(id > before);
        assert_eq!(state(&child), (MAX_UNIX_MILLIS, 0x7FF, true, Some(CHILD)));
        // A clock more than 10 seconds behind is a corrected clock, in a
        // child as in a parent: the generator starts again from it.
        let mut child = forked(&parent);
        let id = child
            .next_with(Ok(seeded(0x004, 2)), || CHILD, || Ok(5))
            .unwrap();
        assert_eq!((time_of(id), counter_of(id)), (5, 0x004));
        assert!(id < before);

        // A full counter there is the same error as in the parent, and
        // the copy stays as it was.
        let mut full = UuidV7Generator {
            last_millis: MAX_UNIX_MILLIS,
            counter: COUNTER_MAX,
            started: true,
            clock_high: 0,
            user: Some(PARENT),
        };
        let before = state(&full);
        let error = full
            .next_with(Ok(seeded(0, 0)), || CHILD, || Ok(5))
            .unwrap_err();
        assert_eq!(error.code(), codes::UUID_EXHAUSTED);
        assert_eq!(state(&full), before);
        // A clock failure in a child changes nothing either.
        let mut child = forked(&parent);
        let before = state(&child);
        let error = child
            .next_with(
                Ok(seeded(0, 0)),
                || CHILD,
                || clock::millis_of(UNIX_EPOCH - Duration::from_millis(1)),
            )
            .unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_BEFORE_EPOCH);
        assert_eq!(state(&child), before);
    }

    #[test]
    fn next_from_parts_does_not_look_at_the_program() {
        // U47
        // The caller's own clock and bytes: the step is the same in a
        // parent and in a child, by design, and it leaves the note of
        // `next` alone.
        let mut parent = UuidV7Generator::new();
        parent
            .next_with(Ok(seeded(0x300, 1)), || PARENT, || Ok(1_000))
            .unwrap();
        let mut child = forked(&parent);
        let in_parent = parent.next_from_parts(1_000, seeded(0x111, 9)).unwrap();
        let in_child = child.next_from_parts(1_000, seeded(0x111, 9)).unwrap();
        assert_eq!(in_parent, in_child);
        assert_eq!(counter_of(in_child), 0x301);
        assert_eq!(state(&child), (1_000, 0x301, true, Some(PARENT)));
        // `next` in the child still sees that it is a child.
        let fresh = child
            .next_with(Ok(seeded(0x005, 1)), || CHILD, || Ok(1_000))
            .unwrap();
        assert_eq!((time_of(fresh), counter_of(fresh)), (1_001, 0x005));

        // A state that only `next_from_parts` built has no note. The
        // first `next` counts on and writes one.
        let mut generator = UuidV7Generator::new();
        generator.next_from_parts(1_000, seeded(0x300, 1)).unwrap();
        assert_eq!(state(&generator), (1_000, 0x300, true, None));
        let next = generator
            .next_with(Ok(seeded(0x005, 1)), || CHILD, || Ok(1_000))
            .unwrap();
        assert_eq!((time_of(next), counter_of(next)), (1_000, 0x301));
        assert_eq!(state(&generator), (1_000, 0x301, true, Some(CHILD)));
    }

    #[cfg(unix)]
    #[test]
    fn the_real_calls_note_the_real_program() {
        // U46
        assert_eq!(program_id(), std::process::id());
        let mut generator = UuidV7Generator::new();
        let a = generator.next().unwrap();
        assert_eq!(generator.user, Some(std::process::id()));
        let b = generator.next().unwrap();
        assert!(a < b);
        // A note of another program, as a `fork` would leave it in a
        // child, with a time far ahead of the clock.
        let ahead = MAX_UNIX_MILLIS - 10;
        let mut copied = UuidV7Generator {
            last_millis: ahead,
            counter: 0x123,
            started: true,
            // The time ran ahead by full counters; the clock itself was
            // never read that high.
            clock_high: 0,
            user: Some(std::process::id() ^ 1),
        };
        let fresh = copied.next().unwrap();
        assert_eq!(time_of(fresh), ahead + 1);
        assert_eq!(copied.user, Some(std::process::id()));
        // The same program again: the counter goes on.
        let next = copied.next().unwrap();
        assert_eq!(time_of(next), ahead + 1);
        assert_eq!(counter_of(next), counter_of(fresh) + 1);

        Uuid::v7().unwrap();
        let shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(shared.user, Some(std::process::id()));
    }

    #[test]
    fn compose_masks_its_parts() {
        let uuid = compose(u64::MAX, 0xFFFF, [0xFF; 8]);
        assert_eq!(uuid.to_string(), "ffffffff-ffff-7fff-bfff-ffffffffffff");
        let uuid = compose(0, 0, [0; 8]);
        assert_eq!(uuid.to_string(), "00000000-0000-7000-8000-000000000000");
    }
}
