// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! ULIDs: 48 bits of time and 80 random bits, written as 26 characters
//! that sort by time.
//!
//! Not implemented yet: most functions below are stubs with their final
//! signatures (package U2). The constants and the conversions to and
//! from bytes, `u128` and `Uuid` are final.
//!
//! Rules that will hold:
//!
//! - [`Ulid::new`] has 80 fresh random bits in every ID.
//! - [`Ulid::monotonic`] follows the ULID spec: inside one millisecond
//!   the next ID is the last one plus 1, so it can be guessed from the
//!   last.
//! - Reading is strict by default; Crockford's `I`, `L`, `O` rule is
//!   only in [`Ulid::parse_lenient`].
//! - A ULID is not a secret. For secrets use `random::token`.
#![allow(dead_code, unused_variables)] // SKELETON: remove when the module is written

use core::str::FromStr;

use crate::error::{Error, Result};
use crate::util::clock::MAX_UNIX_MILLIS;
use crate::util::stub;
use crate::uuid::Uuid;

mod codec;
mod monotonic;

pub use monotonic::UlidGenerator;

/// A ULID: one 128-bit number, with the time in the top 48 bits.
///
/// The order of two ULIDs is the order of their numbers, which is also
/// the order of their text.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ulid(u128);

impl Ulid {
    /// The smallest ULID: `00000000000000000000000000`.
    pub const MIN: Ulid = Ulid(0);

    /// The largest ULID: `7ZZZZZZZZZZZZZZZZZZZZZZZZZ`.
    pub const MAX: Ulid = Ulid(u128::MAX);

    /// The largest time a ULID can hold, in milliseconds since 1970:
    /// 2^48 - 1.
    pub const MAX_UNIX_MILLIS: u64 = MAX_UNIX_MILLIS;

    /// A new ULID: the time now and 80 fresh random bits.
    pub fn new() -> Result<Ulid> {
        stub()
    }

    /// A ULID from a time in milliseconds since 1970 and a random value.
    /// An error when the time is 2^48 or more, or the random value is
    /// 2^80 or more.
    pub fn from_parts(unix_millis: u64, random: u128) -> Result<Ulid> {
        stub()
    }

    /// A ULID from its number.
    pub const fn from_u128(value: u128) -> Ulid {
        Ulid(value)
    }

    /// A ULID from 16 bytes, big-endian.
    pub const fn from_bytes(bytes: [u8; 16]) -> Ulid {
        Ulid(u128::from_be_bytes(bytes))
    }

    /// The ULID as a number.
    pub const fn to_u128(self) -> u128 {
        self.0
    }

    /// The ULID as 16 bytes, big-endian.
    pub const fn to_bytes(self) -> [u8; 16] {
        self.0.to_be_bytes()
    }

    /// The time inside the ULID, in milliseconds since 1970.
    pub const fn unix_millis(self) -> u64 {
        // STUB
        0
    }

    /// The random part: the low 80 bits.
    pub const fn random(self) -> u128 {
        // STUB
        0
    }
}

/// The same as [`Ulid::parse`].
impl FromStr for Ulid {
    type Err = Error;

    fn from_str(text: &str) -> Result<Ulid> {
        Ulid::parse(text)
    }
}

/// The same 128 bits.
impl From<Ulid> for Uuid {
    fn from(ulid: Ulid) -> Uuid {
        Uuid::from_u128(ulid.to_u128())
    }
}

/// The same 128 bits.
impl From<Uuid> for Ulid {
    fn from(uuid: Uuid) -> Ulid {
        Ulid::from_u128(uuid.to_u128())
    }
}

impl From<u128> for Ulid {
    fn from(value: u128) -> Ulid {
        Ulid::from_u128(value)
    }
}

impl From<Ulid> for u128 {
    fn from(ulid: Ulid) -> u128 {
        ulid.to_u128()
    }
}

impl From<[u8; 16]> for Ulid {
    fn from(bytes: [u8; 16]) -> Ulid {
        Ulid::from_bytes(bytes)
    }
}

impl From<Ulid> for [u8; 16] {
    fn from(ulid: Ulid) -> [u8; 16] {
        ulid.to_bytes()
    }
}

/// The same as [`Ulid::parse`].
impl TryFrom<&str> for Ulid {
    type Error = Error;

    fn try_from(text: &str) -> Result<Ulid> {
        Ulid::parse(text)
    }
}

/// The smallest ULID, [`Ulid::MIN`].
impl Default for Ulid {
    fn default() -> Ulid {
        Ulid::MIN
    }
}
