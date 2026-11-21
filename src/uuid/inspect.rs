// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Looking inside a UUID: version, variant, time, node.
//!
//! Not implemented yet (package U1).
#![allow(dead_code, unused_variables)] // SKELETON: remove when the file is written

use super::Uuid;

/// The version of a UUID of the RFC variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Version {
    /// Time and node (Gregorian time).
    V1 = 1,
    /// DCE security.
    V2 = 2,
    /// Name-based, MD5.
    V3 = 3,
    /// Random.
    V4 = 4,
    /// Name-based, SHA-1.
    V5 = 5,
    /// Time and node, reordered so that it sorts by time.
    V6 = 6,
    /// Unix time in milliseconds, then random bits.
    V7 = 7,
    /// Custom.
    V8 = 8,
}

/// The variant of a UUID: which layout its bits follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Variant {
    /// Reserved, NCS backward compatibility. The nil UUID is here.
    Ncs,
    /// The layout of RFC 9562 (and RFC 4122 before it).
    Rfc,
    /// Reserved, Microsoft backward compatibility.
    Microsoft,
    /// Reserved for the future. The max UUID is here.
    Future,
}

impl Uuid {
    /// The version, or `None` unless the variant is [`Variant::Rfc`] and
    /// the version number is 1 to 8.
    pub fn version(&self) -> Option<Version> {
        // STUB
        None
    }

    /// The raw version number, 0 to 15, whatever the variant.
    pub const fn version_number(&self) -> u8 {
        // STUB
        0
    }

    /// The variant.
    pub const fn variant(&self) -> Variant {
        // STUB
        Variant::Ncs
    }

    /// The time inside the UUID as milliseconds since 1970: for versions
    /// 7, 1 and 6. For 1 and 6 it is rounded down and can be negative.
    /// `None` for every other version.
    pub fn unix_millis(&self) -> Option<i64> {
        // STUB
        None
    }

    /// For versions 1 and 6: the time in steps of 100 nanoseconds since
    /// 1582-10-15. `None` for every other version.
    pub fn gregorian_ticks(&self) -> Option<u64> {
        // STUB
        None
    }

    /// For versions 1 and 6: the 14-bit clock sequence. `None` for every
    /// other version.
    pub fn clock_sequence(&self) -> Option<u16> {
        // STUB
        None
    }

    /// For versions 1 and 6: the six node bytes. `None` for every other
    /// version.
    pub fn node(&self) -> Option<[u8; 6]> {
        // STUB
        None
    }
}
