// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! UUIDs as in RFC 9562.
//!
//! ```
//! use xbase::Uuid;
//! use xbase::uuid::Version;
//!
//! let parsed: Uuid = "017f22e2-79b0-7cc3-98c4-dc0c0c07398f".parse()?;
//! assert_eq!(parsed.version(), Some(Version::V7));
//! assert_eq!(parsed.unix_millis(), Some(1_645_557_742_000));
//! assert_eq!(parsed.to_string(), "017f22e2-79b0-7cc3-98c4-dc0c0c07398f");
//!
//! // Without a clock or a random source: the caller gives both.
//! let id = Uuid::v7_from_parts(1_645_557_742_000, [0xAB; 10])?;
//! assert_eq!(id.to_string(), "017f22e2-79b0-7bab-abab-abababababab");
//! # Ok::<(), xbase::Error>(())
//! ```
//!
//! # What is here
//!
//! - Versions 4 ([`Uuid::v4`]) and 7 ([`Uuid::v7`]) are generated.
//!   Version 8 is built from bytes the caller gives
//!   ([`Uuid::v8_from_bytes`]). Versions 1, 3, 5 and 6 are not generated.
//! - Every UUID can be parsed, printed and inspected, whatever its
//!   version.
//! - The order of two UUIDs is the order of their 16 bytes. That is also
//!   the order of their lower-case text and of [`Uuid::to_u128`].
//!
//! # A UUID is not a secret
//!
//! A UUID names a thing; it does not guard it. A version 4 UUID has 122
//! random bits, but a version 7 UUID shows when it was made, and UUIDs
//! are printed, logged and put into addresses as a matter of course. For
//! session keys, reset links and anything else that must not be guessed,
//! use `xbase::random::token`.
//!
//! # What version 7 promises
//!
//! [`Uuid::v7`] follows RFC 9562 section 6.2, method 1: 48 bits of Unix
//! time in milliseconds, a 12-bit counter, and 62 fresh random bits in
//! every UUID.
//!
//! - **Inside one running program, each UUID from [`Uuid::v7`] is above
//!   every one made before it**, on every thread, **except across a
//!   correction of the clock by more than 10 seconds backwards** (the
//!   next point but one). A [`UuidV7Generator`] promises the same for
//!   the UUIDs it made itself.
//! - **The time in the UUID can differ from the clock.** When the system
//!   clock steps back by up to 10 seconds, the generator keeps the last
//!   time it used and goes on counting, so the time in the UUID does
//!   not go back; it is the clock again once the clock has caught up.
//!   When more UUIDs are asked for in one millisecond than the counter
//!   has room for (2 049 at least), the time in the UUID moves one
//!   millisecond ahead of the clock. Nothing waits and nothing fails. A
//!   program that wants the true time more than the order uses
//!   [`Uuid::v7_from_parts`].
//! - **A clock that was wrong does not decide the UUIDs for good.** A
//!   clock that reads more than 10 seconds behind the largest reading
//!   the generator has seen is taken as a clock that was wrong and has
//!   been set right. The generator starts again from that reading, with
//!   a fresh counter. The UUIDs made from then on are below the ones
//!   made while the clock was ahead; among themselves they go up again.
//!   So one reading far in the future (a bad time source at boot, a
//!   virtual machine that resumes, a wrong setting that is corrected)
//!   changes the UUIDs only until the clock is right again. The same
//!   rule ends the state "the counter is full at the last millisecond a
//!   UUID can hold".
//! - **Nothing is promised across programs.** Two programs can make
//!   UUIDs with the same time and counter; the 62 random bits keep them
//!   apart. Their UUIDs are ordered by the millisecond only.
//! - **After a `fork`** the child has a copy of the generator's state.
//!   [`Uuid::v7`] and [`UuidV7Generator::next`] see that they run in
//!   another program and do not count on from the copied counter: the
//!   time moves 1 millisecond past the copied time and the counter is
//!   set afresh. The UUIDs of the child stay above those made before
//!   the `fork`; between parent and child only the random bits are
//!   promised to differ. The check compares the IDs the operating
//!   system gives to running programs, so it cannot see a child that
//!   was given the very ID its parent had (a new ID space, or an ID
//!   that came round again); the 62 random bits still differ there.
//! - **Do not `fork` a program with several threads while another
//!   thread may be making an ID.** That thread can hold a lock of the
//!   generator or of the random source at the instant of the `fork`;
//!   in the child the lock is then never given back, and the child's
//!   next call waits for ever. Call `fork` while the program has one
//!   thread. (This is the general rule for `fork` and threads.)
//! - The clock must be between 1970 and the year 10889 (48 bits of
//!   milliseconds); outside, the call fails with `xbase.clock.before_epoch`
//!   or `xbase.clock.too_far`. `xbase.uuid.exhausted` is returned when the
//!   counter is full at the very last millisecond.
//!
//! # Platforms
//!
//! Generation ([`Uuid::v4`], [`Uuid::v7`], [`UuidV7Generator::next`])
//! needs the random source of the operating system. On Windows, wasm and
//! every other system that is not Unix there is none that xbase can
//! reach, and these three functions return an error with the code
//! `xbase.random.unsupported`. Everything else works everywhere: parsing,
//! printing, inspection, and building UUIDs from bytes and times the
//! caller supplies ([`Uuid::v4_from_bytes`], [`Uuid::v7_from_parts`],
//! [`Uuid::v8_from_bytes`], [`UuidV7Generator::next_from_parts`]).
//!
//! # Errors
//!
//! | Code | Kind | When |
//! |---|---|---|
//! | `xbase.uuid.invalid_length` | `InvalidInput` | The text, or the slice, does not have the length of a UUID. Attribute `length`: the length in bytes of what was given. |
//! | `xbase.uuid.invalid_format` | `InvalidInput` | A hyphen is missing or misplaced; in the lenient form, one brace without the other or a wrong prefix. |
//! | `xbase.uuid.invalid_char` | `InvalidInput` | A byte that is not a hex digit. Attribute `position`: its byte offset in the text given. |
//! | `xbase.uuid.exhausted` | `Exhausted` | Version 7: the counter is full at the last millisecond. |
//! | `xbase.clock.before_epoch` | `OutOfRange` | Version 7: the system clock is before 1970. |
//! | `xbase.clock.too_far` | `OutOfRange` | Version 7: the time is 2^48 milliseconds or more. |
//! | `xbase.random.*` | | The random source failed; see [`random`](crate::random#error-codes). |
//!
//! An error never holds a byte of the text that was read, only
//! positions and lengths.

use core::str::FromStr;

use crate::error::{Error, Result, codes};
use crate::random;
use crate::util::clock;

mod fmt;
mod inspect;
mod parse;
mod v7;

pub use inspect::{Variant, Version};
pub use v7::UuidV7Generator;
pub(crate) use v7::program_id;

/// A UUID: 16 bytes in the order of RFC 9562.
///
/// The order of two UUIDs is the order of their bytes, which is also the
/// order of their lower-case text and of [`to_u128`](Uuid::to_u128).
///
/// # Examples
///
/// ```
/// use xbase::Uuid;
///
/// let low = Uuid::parse("00000000-0000-4000-8000-000000000001")?;
/// let high = Uuid::parse("00000000-0000-4000-8000-000000000002")?;
/// assert!(low < high);
/// assert!(low.to_string() < high.to_string());
/// assert_eq!(format!("{low:?}"), "Uuid(00000000-0000-4000-8000-000000000001)");
/// # Ok::<(), xbase::Error>(())
/// ```
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Uuid([u8; 16]);

impl Uuid {
    /// The nil UUID: all bits zero.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// assert_eq!(Uuid::NIL.to_string(), "00000000-0000-0000-0000-000000000000");
    /// assert_eq!(Uuid::default(), Uuid::NIL);
    /// ```
    pub const NIL: Uuid = Uuid([0x00; 16]);

    /// The max UUID: all bits one.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// assert_eq!(Uuid::MAX.to_string(), "ffffffff-ffff-ffff-ffff-ffffffffffff");
    /// ```
    pub const MAX: Uuid = Uuid([0xFF; 16]);

    /// A new version 4 UUID: 122 random bits from the operating system.
    ///
    /// # Errors
    ///
    /// The errors of `xbase::random::fill`. On Windows and wasm that is
    /// always `xbase.random.unsupported`; use
    /// [`v4_from_bytes`](Uuid::v4_from_bytes) there.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    /// use xbase::uuid::{Variant, Version};
    ///
    /// # #[cfg(unix)] {
    /// let id = Uuid::v4()?;
    /// assert_eq!(id.version(), Some(Version::V4));
    /// assert_eq!(id.variant(), Variant::Rfc);
    /// assert_ne!(id, Uuid::v4()?);
    /// # }
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn v4() -> Result<Uuid> {
        Ok(Uuid::v4_from_bytes(random::array::<16>()?))
    }

    /// A version 4 UUID from 16 bytes the caller gives. The version and
    /// variant bits are set; the other 122 bits are kept.
    ///
    /// The UUID is only as hard to guess as the bytes are.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// let id = Uuid::v4_from_bytes([0xFF; 16]);
    /// assert_eq!(id.to_string(), "ffffffff-ffff-4fff-bfff-ffffffffffff");
    /// ```
    pub const fn v4_from_bytes(random: [u8; 16]) -> Uuid {
        Uuid(with_version(random, 0x40))
    }

    /// A version 7 UUID from a time in milliseconds since 1970 and ten
    /// bytes the caller gives. It keeps no state, so two calls with the
    /// same arguments give the same UUID.
    ///
    /// The first two bytes fill the 12 bits after the version (the top
    /// four bits of the first byte are dropped). The last eight fill the
    /// 62 bits after the variant (the top two bits of the third byte are
    /// dropped).
    ///
    /// # Errors
    ///
    /// `xbase.clock.too_far` when the time is above 2^48 - 1.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// let random = [0xFC, 0xC3, 0x18, 0xC4, 0xDC, 0x0C, 0x0C, 0x07, 0x39, 0x8F];
    /// let id = Uuid::v7_from_parts(0x017F_22E2_79B0, random)?;
    /// assert_eq!(id.to_string(), "017f22e2-79b0-7cc3-98c4-dc0c0c07398f");
    ///
    /// assert!(Uuid::v7_from_parts(1 << 48, random).is_err());
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn v7_from_parts(unix_millis: u64, random: [u8; 10]) -> Result<Uuid> {
        let millis = clock::check_millis(u128::from(unix_millis))?;
        let [a0, a1, tail @ ..] = random;
        Ok(v7::compose(millis, u16::from_be_bytes([a0, a1]), tail))
    }

    /// A version 8 UUID from 16 bytes the caller gives. The version and
    /// variant bits are set; the other 122 bits are kept. What they mean
    /// is up to the caller.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// let id = Uuid::v8_from_bytes([0; 16]);
    /// assert_eq!(id.to_string(), "00000000-0000-8000-8000-000000000000");
    /// ```
    pub const fn v8_from_bytes(custom: [u8; 16]) -> Uuid {
        Uuid(with_version(custom, 0x80))
    }

    /// A UUID from its 16 bytes, as they are, whatever the version.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// let id = Uuid::from_bytes([0x11; 16]);
    /// assert_eq!(id.to_string(), "11111111-1111-1111-1111-111111111111");
    /// ```
    pub const fn from_bytes(bytes: [u8; 16]) -> Uuid {
        Uuid(bytes)
    }

    /// A UUID from a slice, which must be 16 bytes long. The bytes are
    /// taken as they are.
    ///
    /// # Errors
    ///
    /// `xbase.uuid.invalid_length` for any other length. The attribute
    /// `length` is the length of the slice.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// let bytes = vec![0x22u8; 16];
    /// assert_eq!(Uuid::from_slice(&bytes)?, Uuid::from_bytes([0x22; 16]));
    /// assert!(Uuid::from_slice(&bytes[..15]).is_err());
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn from_slice(bytes: &[u8]) -> Result<Uuid> {
        match <[u8; 16]>::try_from(bytes) {
            Ok(bytes) => Ok(Uuid(bytes)),
            Err(_) => Err(Error::invalid_input(
                codes::UUID_INVALID_LENGTH,
                "the slice does not have the length of a UUID",
            )
            .with_attr("length", bytes.len())),
        }
    }

    /// A UUID from a number, big-endian: the highest bits are the first
    /// byte.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// assert_eq!(Uuid::from_u128(1).to_string(), "00000000-0000-0000-0000-000000000001");
    /// ```
    pub const fn from_u128(value: u128) -> Uuid {
        Uuid(value.to_be_bytes())
    }

    /// The 16 bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// assert_eq!(Uuid::MAX.as_bytes(), &[0xFF; 16]);
    /// ```
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// The 16 bytes, by value.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// assert_eq!(Uuid::from_u128(0x0102).to_bytes()[14..], [0x01, 0x02]);
    /// ```
    pub const fn to_bytes(self) -> [u8; 16] {
        self.0
    }

    /// The UUID as a number, big-endian. Two UUIDs compare as their
    /// numbers do.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// let id = Uuid::parse("00000000-0000-0000-0000-0000000000ff")?;
    /// assert_eq!(id.to_u128(), 255);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub const fn to_u128(self) -> u128 {
        u128::from_be_bytes(self.0)
    }

    /// True for the nil UUID.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// assert!(Uuid::NIL.is_nil());
    /// assert!(!Uuid::MAX.is_nil());
    /// ```
    pub fn is_nil(&self) -> bool {
        self.0 == Uuid::NIL.0
    }

    /// True for the max UUID.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// assert!(Uuid::MAX.is_max());
    /// assert!(!Uuid::NIL.is_max());
    /// ```
    pub fn is_max(&self) -> bool {
        self.0 == Uuid::MAX.0
    }
}

/// Sets the version (given as the high half of byte 6) and the RFC
/// variant. The other 122 bits stay.
const fn with_version(bytes: [u8; 16], version: u8) -> [u8; 16] {
    let [b0, b1, b2, b3, b4, b5, b6, b7, b8, rest @ ..] = bytes;
    let [b9, b10, b11, b12, b13, b14, b15] = rest;
    [
        b0,
        b1,
        b2,
        b3,
        b4,
        b5,
        (b6 & 0x0F) | version,
        b7,
        (b8 & 0x3F) | 0x80,
        b9,
        b10,
        b11,
        b12,
        b13,
        b14,
        b15,
    ]
}

/// The same as [`Uuid::parse`].
///
/// ```
/// use xbase::Uuid;
///
/// let id: Uuid = "919108f7-52d1-4320-9bac-f847db4148a8".parse()?;
/// assert_eq!(id, Uuid::parse("919108F7-52D1-4320-9BAC-F847DB4148A8")?);
/// # Ok::<(), xbase::Error>(())
/// ```
impl FromStr for Uuid {
    type Err = Error;

    fn from_str(text: &str) -> Result<Uuid> {
        Uuid::parse(text)
    }
}

impl From<[u8; 16]> for Uuid {
    fn from(bytes: [u8; 16]) -> Uuid {
        Uuid::from_bytes(bytes)
    }
}

impl From<Uuid> for [u8; 16] {
    fn from(uuid: Uuid) -> [u8; 16] {
        uuid.to_bytes()
    }
}

impl From<u128> for Uuid {
    fn from(value: u128) -> Uuid {
        Uuid::from_u128(value)
    }
}

impl From<Uuid> for u128 {
    fn from(uuid: Uuid) -> u128 {
        uuid.to_u128()
    }
}

/// The same as [`Uuid::from_slice`].
impl TryFrom<&[u8]> for Uuid {
    type Error = Error;

    fn try_from(bytes: &[u8]) -> Result<Uuid> {
        Uuid::from_slice(bytes)
    }
}

/// The same as [`Uuid::parse`].
impl TryFrom<&str> for Uuid {
    type Error = Error;

    fn try_from(text: &str) -> Result<Uuid> {
        Uuid::parse(text)
    }
}

impl AsRef<[u8]> for Uuid {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// The nil UUID.
impl Default for Uuid {
    fn default() -> Uuid {
        Uuid::NIL
    }
}
