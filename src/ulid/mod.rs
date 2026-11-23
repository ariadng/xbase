// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! ULIDs: 48 bits of time and 80 random bits, written as 26 characters
//! that sort by time.
//!
//! ```
//! use xbase::Ulid;
//!
//! let id: Ulid = "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse()?;
//! assert_eq!(id.unix_millis(), 1_469_922_850_259);
//! assert_eq!(id.to_string(), "01ARZ3NDEKTSV4RRFFQ69G5FAV");
//!
//! // A ULID from parts the caller gives works on every platform.
//! let first = Ulid::from_parts(1_469_922_850_259, 7)?;
//! let second = Ulid::from_parts(1_469_922_850_260, 0)?;
//! assert!(first < second);
//! assert!(first.to_string() < second.to_string());
//! # Ok::<(), xbase::Error>(())
//! ```
//!
//! # Layout and text
//!
//! A ULID is one 128-bit number: the top 48 bits are the time in
//! milliseconds since 1970, the low 80 bits are random. The text is 26
//! characters of Crockford's alphabet, `0123456789ABCDEFGHJKMNPQRSTVWXYZ`,
//! most significant first. 26 characters could hold 130 bits, so the
//! first character holds only 3 bits and is `0` to `7`. This is not the
//! same text as [`base32::CROCKFORD`](crate::base32) gives for the 16
//! bytes: that codec puts its spare bits at the end.
//!
//! The order of two ULIDs ([`Ord`]) is the order of their numbers, of
//! their bytes ([`Ulid::to_bytes`]) and of their text.
//!
//! # Two ways to make one
//!
//! - [`Ulid::new`] takes the time and 80 fresh random bits for every ID.
//!   Nothing about the next ID can be guessed from the ones before. IDs
//!   made inside the same millisecond are in random order.
//! - [`Ulid::monotonic`] and [`UlidGenerator`] follow the monotonic rule
//!   of the ULID spec: inside one millisecond, or when the clock went
//!   back by up to 10 seconds, the new ID is **the last one plus 1**.
//!   Each ID is above the one before, across all threads. The price:
//!   **whoever sees one ID knows the next one.** When the 80 random
//!   bits are full the call fails with `xbase.ulid.exhausted`; it works
//!   again once the clock has passed the time of the last ID.
//!
//! # A clock that was wrong
//!
//! "When the clock went back" has a bound. A clock that reads **more
//! than 10 seconds** behind the largest reading the generator has seen
//! is taken as a clock that was wrong and has been set right: the
//! generator starts again from that reading and 80 fresh random bits.
//! The IDs made from then on are below the ones made while the clock
//! was ahead; among themselves they go up again. **So the order of the
//! monotonic form holds except across a correction of the clock by
//! more than 10 seconds backwards.**
//!
//! Without this bound, one reading of a clock that is far ahead (a bad
//! time source at boot, a virtual machine that resumes, a wrong setting
//! that is corrected a second later) would make every later ID of the
//! program "the one before plus 1", with no fresh random bit, for as
//! long as the real clock is behind, which can be years. Within the 10
//! seconds that is still what happens: in that span a monotonic ULID
//! holds no new random bits.
//!
//! # Order, and what a `fork` does to it
//!
//! The order of the monotonic form is promised **inside one running
//! program only**. Two programs, or one program before and after a
//! restart, share nothing.
//!
//! The child of a `fork` has a copy of the generator's state, and "the
//! last ID plus 1" would be the same ID in the parent and in the child.
//! So the state remembers which running program used it last. When
//! [`Ulid::monotonic`] or [`UlidGenerator::next`] finds itself in
//! another program, it does not count on. It takes the step that the
//! UUID version 7 generator takes: the time moves 1 millisecond past
//! the copied time (or to the clock, when that is later), with 80 fresh
//! random bits. **So the first ID of the child is above every ID made
//! before the `fork`.** Between the parent and the child nothing is
//! promised but that their IDs differ in the random bits. (At the last
//! millisecond a ULID can hold, in the year 10889, the time cannot move
//! on; there the first ID of a child has that time and fresh random
//! bits, and can be below.)
//! [`UlidGenerator::next_from_parts`] does not make this check: its
//! time and random value are the caller's.
//!
//! The check compares the IDs the operating system gives to running
//! programs. It cannot see a child that was given the very ID its
//! parent had (a new ID space, or an ID that came round again). Where
//! that can happen, make the first ID of the child with [`Ulid::new`].
//!
//! **Do not `fork` a program with several threads while another thread
//! may be making an ID.** That thread can hold a lock of the generator
//! or of the random source at the instant of the `fork`; in the child
//! the lock is then never given back, and the child's next call waits
//! for ever. Call `fork` while the program has one thread. (This is
//! the general rule for `fork` and threads.)
//!
//! # A ULID is not a secret
//!
//! A ULID is made to be unique, not to be hidden. It carries the time it
//! was made, it ends up in logs and URLs, and in the monotonic form the
//! next one can be worked out from the last. Do not use one as a session
//! token, a reset link or a key. For those use
//! [`random::token`].
//!
//! # Reading text
//!
//! - [`Ulid::parse`] is strict about the form and reads both cases:
//!   exactly 26 characters, each one of the 32 symbols in upper or lower
//!   case. `I`, `L`, `O` and `U`, hyphens, spaces and every other byte
//!   are errors, and so is a first character above `7`.
//! - [`Ulid::parse_lenient`] adds Crockford's rule for text typed by
//!   hand: `I`, `i`, `L`, `l` read as 1, and `O`, `o` as 0. `U` stays an
//!   error. With this rule one ULID has many spellings, so it is never
//!   the default.
//! - The checks run in a fixed order: the length, then the first
//!   character that is not allowed (the lowest position), then the
//!   overflow of the first character.
//! - Text that is written is always upper case.
//! - An error never holds a byte of the text that was read, only
//!   positions and lengths.
//!
//! # Platforms
//!
//! On Windows and wasm xbase has no random source, so [`Ulid::new`],
//! [`Ulid::monotonic`] and [`UlidGenerator::next`] return an error
//! (`xbase.random.unsupported`). Everything else works there:
//! [`Ulid::from_parts`] and [`UlidGenerator::next_from_parts`] build
//! ULIDs from a time and random bits the program got elsewhere.
//!
//! # Error codes
//!
//! | Code | Kind | When |
//! |---|---|---|
//! | `xbase.ulid.invalid_length` | `InvalidInput` | The text does not have the length of a ULID, 26 bytes. Attribute `length`: the length in bytes of what was given. |
//! | `xbase.ulid.invalid_char` | `InvalidInput` | A byte that is not a symbol of the alphabet. Attribute `position`: its byte offset in the text given. |
//! | `xbase.ulid.overflow` | `InvalidInput` | The first character is above `7`: the value does not fit 128 bits. |
//! | `xbase.ulid.invalid_parts` | `InvalidArgument` | A random value of 2^80 or more was given. |
//! | `xbase.ulid.exhausted` | `Exhausted` | Monotonic: the 80 random bits are full in this millisecond. |
//! | `xbase.clock.before_epoch` | `OutOfRange` | The system clock is before 1970. |
//! | `xbase.clock.too_far` | `OutOfRange` | The time is 2^48 milliseconds or more. |
//! | `xbase.random.*` | | The random source failed; see [`random`](crate::random#error-codes). |

use core::str::FromStr;

use crate::error::{Error, Result, codes};
use crate::random;
use crate::util::clock::{MAX_UNIX_MILLIS, check_millis, unix_millis};
use crate::uuid::Uuid;

mod codec;
mod monotonic;

pub use monotonic::UlidGenerator;

/// The 80 low bits: the random part of a ULID, and its largest value.
const RANDOM_MASK: u128 = u128::MAX >> 48;

/// A ULID: one 128-bit number, with the time in the top 48 bits.
///
/// The order of two ULIDs is the order of their numbers, which is also
/// the order of their text.
///
/// # Examples
///
/// ```
/// use xbase::Ulid;
///
/// let id = Ulid::parse("01ARZ3NDEKTSV4RRFFQ69G5FAV")?;
/// assert_eq!(id.to_u128(), 0x01563E3AB5D3D6764C61EFB99302BD5B);
/// assert_eq!(format!("{id}"), "01ARZ3NDEKTSV4RRFFQ69G5FAV");
/// assert_eq!(format!("{id:?}"), "Ulid(01ARZ3NDEKTSV4RRFFQ69G5FAV)");
/// # Ok::<(), xbase::Error>(())
/// ```
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ulid(u128);

impl Ulid {
    /// The smallest ULID: `00000000000000000000000000`.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Ulid;
    ///
    /// assert_eq!(Ulid::MIN.to_string(), "00000000000000000000000000");
    /// assert_eq!(Ulid::MIN.to_u128(), 0);
    /// ```
    pub const MIN: Ulid = Ulid(0);

    /// The largest ULID: `7ZZZZZZZZZZZZZZZZZZZZZZZZZ`.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Ulid;
    ///
    /// assert_eq!(Ulid::MAX.to_string(), "7ZZZZZZZZZZZZZZZZZZZZZZZZZ");
    /// assert_eq!(Ulid::MAX.to_u128(), u128::MAX);
    /// ```
    pub const MAX: Ulid = Ulid(u128::MAX);

    /// The largest time a ULID can hold, in milliseconds since 1970:
    /// 2^48 - 1, which is in the year 10889.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Ulid;
    ///
    /// assert_eq!(Ulid::MAX_UNIX_MILLIS, 281_474_976_710_655);
    /// assert_eq!(Ulid::MAX.unix_millis(), Ulid::MAX_UNIX_MILLIS);
    /// ```
    pub const MAX_UNIX_MILLIS: u64 = MAX_UNIX_MILLIS;

    /// A new ULID: the time now and 80 fresh random bits.
    ///
    /// Nothing about the next ID can be guessed from this one. Two IDs
    /// made inside the same millisecond are in random order; use
    /// [`Ulid::monotonic`] when each must be above the one before.
    ///
    /// A ULID is not a secret: it holds the time, and it is made to be
    /// unique, not hidden.
    ///
    /// # Errors
    ///
    /// The `xbase.random.*` codes when the random source fails (always
    /// `xbase.random.unsupported` on Windows and wasm),
    /// `xbase.clock.before_epoch` when the system clock is before 1970,
    /// and `xbase.clock.too_far` when it is past
    /// [`MAX_UNIX_MILLIS`](Ulid::MAX_UNIX_MILLIS).
    ///
    /// # Examples
    ///
    /// ```
    /// # #[cfg(unix)]
    /// # fn main() -> xbase::Result<()> {
    /// use xbase::Ulid;
    ///
    /// let a = Ulid::new()?;
    /// let b = Ulid::new()?;
    /// assert_ne!(a, b);
    /// assert_eq!(a.to_string().len(), 26);
    /// # Ok(())
    /// # }
    /// # #[cfg(not(unix))]
    /// # fn main() {}
    /// ```
    pub fn new() -> Result<Ulid> {
        let random = fresh_random()?;
        Ulid::from_parts(unix_millis()?, random)
    }

    /// A ULID from a time in milliseconds since 1970 and a random value.
    ///
    /// Nothing is read from the system, so this works on every platform.
    ///
    /// # Errors
    ///
    /// `xbase.clock.too_far` when the time is 2^48 or more, then
    /// `xbase.ulid.invalid_parts` when the random value is 2^80 or more.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Ulid;
    ///
    /// let id = Ulid::from_parts(1_469_918_176_385, 0)?;
    /// assert_eq!(id.to_string(), "01ARYZ6S410000000000000000");
    /// assert_eq!(id.unix_millis(), 1_469_918_176_385);
    /// assert_eq!(id.random(), 0);
    ///
    /// let error = Ulid::from_parts(1 << 48, 0).unwrap_err();
    /// assert_eq!(error.code(), "xbase.clock.too_far");
    /// let error = Ulid::from_parts(0, 1 << 80).unwrap_err();
    /// assert_eq!(error.code(), "xbase.ulid.invalid_parts");
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn from_parts(unix_millis: u64, random: u128) -> Result<Ulid> {
        let millis = check_millis(u128::from(unix_millis))?;
        let random = check_random(random)?;
        Ok(Ulid((u128::from(millis) << 80) | random))
    }

    /// A ULID from its number. Every number is a ULID.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Ulid;
    ///
    /// let id = Ulid::from_u128(0x01563E3AB5D3D6764C61EFB99302BD5B);
    /// assert_eq!(id.to_string(), "01ARZ3NDEKTSV4RRFFQ69G5FAV");
    /// ```
    pub const fn from_u128(value: u128) -> Ulid {
        Ulid(value)
    }

    /// A ULID from 16 bytes, big-endian: the first byte holds the highest
    /// bits of the time.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Ulid;
    ///
    /// let mut bytes = [0u8; 16];
    /// bytes[15] = 1;
    /// assert_eq!(Ulid::from_bytes(bytes).to_u128(), 1);
    /// ```
    pub const fn from_bytes(bytes: [u8; 16]) -> Ulid {
        Ulid(u128::from_be_bytes(bytes))
    }

    /// The ULID as a number.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Ulid;
    ///
    /// let id = Ulid::from_parts(1, 2)?;
    /// assert_eq!(id.to_u128(), (1 << 80) | 2);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub const fn to_u128(self) -> u128 {
        self.0
    }

    /// The ULID as 16 bytes, big-endian. The order of the bytes is the
    /// order of the ULIDs.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Ulid;
    ///
    /// let id = Ulid::from_parts(0x0102_0304_0506, 0xFF)?;
    /// assert_eq!(
    ///     id.to_bytes(),
    ///     [1, 2, 3, 4, 5, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF]
    /// );
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub const fn to_bytes(self) -> [u8; 16] {
        self.0.to_be_bytes()
    }

    /// The time inside the ULID, in milliseconds since 1970.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Ulid;
    ///
    /// let id = Ulid::parse("01ARZ3NDEKTSV4RRFFQ69G5FAV")?;
    /// assert_eq!(id.unix_millis(), 1_469_922_850_259);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub const fn unix_millis(self) -> u64 {
        let [a, b, c, d, e, f, ..] = self.0.to_be_bytes();
        u64::from_be_bytes([0, 0, a, b, c, d, e, f])
    }

    /// The random part: the low 80 bits.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Ulid;
    ///
    /// let id = Ulid::from_parts(1_469_922_850_259, 12_345)?;
    /// assert_eq!(id.random(), 12_345);
    /// assert_eq!(Ulid::MAX.random(), (1 << 80) - 1);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub const fn random(self) -> u128 {
        self.0 & RANDOM_MASK
    }
}

/// 80 fresh random bits from the operating system, as a number below
/// 2^80.
fn fresh_random() -> Result<u128> {
    let [a, b, c, d, e, f, g, h, i, j] = random::array::<10>()?;
    Ok(u128::from_be_bytes([
        0, 0, 0, 0, 0, 0, a, b, c, d, e, f, g, h, i, j,
    ]))
}

/// The random value when it fits 80 bits, else
/// `xbase.ulid.invalid_parts`.
fn check_random(random: u128) -> Result<u128> {
    if random > RANDOM_MASK {
        return Err(Error::invalid_argument(
            codes::ULID_INVALID_PARTS,
            "the random value does not fit 80 bits",
        ));
    }
    Ok(random)
}

/// The same as [`Ulid::parse`].
///
/// # Examples
///
/// ```
/// use xbase::Ulid;
///
/// let id: Ulid = "01arz3ndektsv4rrffq69g5fav".parse()?;
/// assert_eq!(id.to_string(), "01ARZ3NDEKTSV4RRFFQ69G5FAV");
/// # Ok::<(), xbase::Error>(())
/// ```
impl FromStr for Ulid {
    type Err = Error;

    fn from_str(text: &str) -> Result<Ulid> {
        Ulid::parse(text)
    }
}

/// The same 128 bits. The result is a UUID of whatever version and
/// variant those bits happen to spell.
///
/// # Examples
///
/// ```
/// use xbase::{Ulid, Uuid};
///
/// let ulid = Ulid::parse("01ARZ3NDEKTSV4RRFFQ69G5FAV")?;
/// let uuid = Uuid::from(ulid);
/// assert_eq!(uuid.to_u128(), ulid.to_u128());
/// assert_eq!(Ulid::from(uuid), ulid);
/// # Ok::<(), xbase::Error>(())
/// ```
impl From<Ulid> for Uuid {
    fn from(ulid: Ulid) -> Uuid {
        Uuid::from_u128(ulid.to_u128())
    }
}

/// The same 128 bits.
///
/// # Examples
///
/// ```
/// use xbase::{Ulid, Uuid};
///
/// let ulid = Ulid::from(Uuid::MAX);
/// assert_eq!(ulid, Ulid::MAX);
/// ```
impl From<Uuid> for Ulid {
    fn from(uuid: Uuid) -> Ulid {
        Ulid::from_u128(uuid.to_u128())
    }
}

/// The same as [`Ulid::from_u128`].
impl From<u128> for Ulid {
    fn from(value: u128) -> Ulid {
        Ulid::from_u128(value)
    }
}

/// The same as [`Ulid::to_u128`].
impl From<Ulid> for u128 {
    fn from(ulid: Ulid) -> u128 {
        ulid.to_u128()
    }
}

/// The same as [`Ulid::from_bytes`].
impl From<[u8; 16]> for Ulid {
    fn from(bytes: [u8; 16]) -> Ulid {
        Ulid::from_bytes(bytes)
    }
}

/// The same as [`Ulid::to_bytes`].
impl From<Ulid> for [u8; 16] {
    fn from(ulid: Ulid) -> [u8; 16] {
        ulid.to_bytes()
    }
}

/// The same as [`Ulid::parse`].
///
/// # Examples
///
/// ```
/// use xbase::Ulid;
///
/// let id = Ulid::try_from("7ZZZZZZZZZZZZZZZZZZZZZZZZZ")?;
/// assert_eq!(id, Ulid::MAX);
/// assert!(Ulid::try_from("not a ulid").is_err());
/// # Ok::<(), xbase::Error>(())
/// ```
impl TryFrom<&str> for Ulid {
    type Error = Error;

    fn try_from(text: &str) -> Result<Ulid> {
        Ulid::parse(text)
    }
}

/// The smallest ULID, [`Ulid::MIN`].
///
/// # Examples
///
/// ```
/// use xbase::Ulid;
///
/// assert_eq!(Ulid::default(), Ulid::MIN);
/// ```
impl Default for Ulid {
    fn default() -> Ulid {
        Ulid::MIN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mask_is_80_bits() {
        assert_eq!(RANDOM_MASK, (1u128 << 80) - 1);
        assert_eq!(check_random(RANDOM_MASK).unwrap(), RANDOM_MASK);
        let error = check_random(RANDOM_MASK + 1).unwrap_err();
        assert_eq!(error.code(), "xbase.ulid.invalid_parts");
    }

    #[test]
    fn the_parts_come_back_for_every_bit() {
        for bit in 0..48 {
            let id = Ulid::from_parts(1u64 << bit, 0).unwrap();
            assert_eq!(id.unix_millis(), 1u64 << bit);
            assert_eq!(id.random(), 0);
            assert_eq!(id.to_u128(), 1u128 << (80 + bit));
        }
        for bit in 0..80 {
            let id = Ulid::from_parts(0, 1u128 << bit).unwrap();
            assert_eq!(id.unix_millis(), 0);
            assert_eq!(id.random(), 1u128 << bit);
            assert_eq!(id.to_u128(), 1u128 << bit);
        }
    }

    #[cfg(unix)]
    #[test]
    fn fresh_random_fits_80_bits_and_reaches_the_top_byte() {
        // 64 draws: the top byte of the 80 bits is zero every time with
        // a chance of 2^-512, and so is the lowest byte.
        let mut top = 0u128;
        let mut low = 0u128;
        for _ in 0..64 {
            let random = fresh_random().unwrap();
            assert!(random <= RANDOM_MASK);
            top |= random >> 72;
            low |= random & 0xFF;
        }
        assert_ne!(top, 0);
        assert_ne!(low, 0);
    }
}
