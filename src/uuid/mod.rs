// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! UUIDs as in RFC 9562.
//!
//! Not implemented yet: most functions below are stubs with their final
//! signatures (package U1). The constants and the conversions to and
//! from bytes and `u128` are final.
//!
//! Rules that will hold:
//!
//! - Versions 4 and 7 are generated. Version 8 is built from bytes the
//!   caller gives. Every UUID can be parsed and inspected.
//! - [`Uuid::v7`] is strictly increasing inside one program, across all
//!   threads.
//! - A UUID is not a secret. For secrets use `random::token`.
#![allow(dead_code, unused_variables)] // SKELETON: remove when the module is written

use core::str::FromStr;

use crate::error::{Error, Result};
use crate::util::stub;

mod fmt;
mod inspect;
mod parse;
mod v7;

pub use inspect::{Variant, Version};
pub use v7::UuidV7Generator;

/// A UUID: 16 bytes in the order of RFC 9562.
///
/// The order of two UUIDs is the order of their bytes, which is also the
/// order of their lower-case text.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Uuid([u8; 16]);

impl Uuid {
    /// The nil UUID: all bits zero.
    pub const NIL: Uuid = Uuid([0x00; 16]);

    /// The max UUID: all bits one.
    pub const MAX: Uuid = Uuid([0xFF; 16]);

    /// A new version 4 UUID: 122 random bits from the operating system.
    pub fn v4() -> Result<Uuid> {
        stub()
    }

    /// A version 4 UUID from 16 bytes the caller gives. The version and
    /// variant bits are set; the other 122 bits are kept.
    pub const fn v4_from_bytes(random: [u8; 16]) -> Uuid {
        // STUB
        Uuid(random)
    }

    /// A version 7 UUID from a time in milliseconds since 1970 and ten
    /// bytes the caller gives. It keeps no state. An error when the time
    /// is above 2^48 - 1.
    pub fn v7_from_parts(unix_millis: u64, random: [u8; 10]) -> Result<Uuid> {
        stub()
    }

    /// A version 8 UUID from 16 bytes the caller gives. The version and
    /// variant bits are set; the other 122 bits are kept.
    pub const fn v8_from_bytes(custom: [u8; 16]) -> Uuid {
        // STUB
        Uuid(custom)
    }

    /// A UUID from its 16 bytes, as they are, whatever the version.
    pub const fn from_bytes(bytes: [u8; 16]) -> Uuid {
        Uuid(bytes)
    }

    /// A UUID from a slice, which must be 16 bytes long.
    pub fn from_slice(bytes: &[u8]) -> Result<Uuid> {
        stub()
    }

    /// A UUID from a number, big-endian: the highest bits are the first
    /// byte.
    pub const fn from_u128(value: u128) -> Uuid {
        Uuid(value.to_be_bytes())
    }

    /// The 16 bytes.
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// The 16 bytes, by value.
    pub const fn to_bytes(self) -> [u8; 16] {
        self.0
    }

    /// The UUID as a number, big-endian.
    pub const fn to_u128(self) -> u128 {
        u128::from_be_bytes(self.0)
    }

    /// True for the nil UUID.
    pub fn is_nil(&self) -> bool {
        self.0 == Uuid::NIL.0
    }

    /// True for the max UUID.
    pub fn is_max(&self) -> bool {
        self.0 == Uuid::MAX.0
    }
}

/// The same as [`Uuid::parse`].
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
