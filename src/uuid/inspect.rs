// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Looking inside a UUID: version, variant, time, node.
//!
//! Field layouts (RFC 9562 section 5), bytes counted from 0:
//!
//! - Every version: the version number is the high half of byte 6; the
//!   variant is in the top bits of byte 8.
//! - Version 1: `time_low` in bytes 0 to 3, `time_mid` in 4 and 5, the
//!   top 12 bits of the time in the low 12 bits of bytes 6 and 7.
//! - Version 6: the same 60 bits in reading order: the top 32 in bytes 0
//!   to 3, the next 16 in 4 and 5, the last 12 in the low 12 bits of
//!   bytes 6 and 7.
//! - Versions 1 and 6: the clock sequence is the low 14 bits of bytes 8
//!   and 9; the node is bytes 10 to 15.
//! - Version 7: the Unix time in milliseconds is bytes 0 to 5.

use super::Uuid;

/// The version of a UUID of the RFC variant.
///
/// # Examples
///
/// ```
/// use xbase::Uuid;
/// use xbase::uuid::Version;
///
/// let id = Uuid::parse("2ed6657d-e927-568b-95e1-2665a8aea6a2")?;
/// assert_eq!(id.version(), Some(Version::V5));
/// assert_eq!(Version::V5 as u8, 5);
/// # Ok::<(), xbase::Error>(())
/// ```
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

/// The variant of a UUID: which layout its bits follow. It is read from
/// the top bits of byte 8.
///
/// # Examples
///
/// ```
/// use xbase::Uuid;
/// use xbase::uuid::Variant;
///
/// assert_eq!(Uuid::NIL.variant(), Variant::Ncs);
/// assert_eq!(Uuid::v4_from_bytes([0; 16]).variant(), Variant::Rfc);
/// assert_eq!(Uuid::MAX.variant(), Variant::Future);
/// ```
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

/// 1970-01-01 in steps of 100 nanoseconds since 1582-10-15.
const GREGORIAN_TICKS_AT_UNIX_EPOCH: i64 = 0x01B2_1DD2_1381_4000;

/// Steps of 100 nanoseconds in one millisecond.
const TICKS_PER_MILLI: i64 = 10_000;

impl Uuid {
    /// The version, or `None` unless the variant is [`Variant::Rfc`] and
    /// the version number is 1 to 8. So the nil and the max UUID have no
    /// version.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    /// use xbase::uuid::Version;
    ///
    /// let id = Uuid::parse("017f22e2-79b0-7cc3-98c4-dc0c0c07398f")?;
    /// assert_eq!(id.version(), Some(Version::V7));
    /// assert_eq!(Uuid::NIL.version(), None);
    /// assert_eq!(Uuid::MAX.version(), None);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn version(&self) -> Option<Version> {
        if self.variant() != Variant::Rfc {
            return None;
        }
        match self.version_number() {
            1 => Some(Version::V1),
            2 => Some(Version::V2),
            3 => Some(Version::V3),
            4 => Some(Version::V4),
            5 => Some(Version::V5),
            6 => Some(Version::V6),
            7 => Some(Version::V7),
            8 => Some(Version::V8),
            _ => None,
        }
    }

    /// The raw version number, 0 to 15: the high half of byte 6, whatever
    /// the variant.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// assert_eq!(Uuid::v4_from_bytes([0; 16]).version_number(), 4);
    /// assert_eq!(Uuid::NIL.version_number(), 0);
    /// assert_eq!(Uuid::MAX.version_number(), 15);
    /// ```
    pub const fn version_number(&self) -> u8 {
        let [_, _, _, _, _, _, byte, ..] = self.0;
        byte >> 4
    }

    /// The variant, from the top bits of byte 8: `0xxx` is
    /// [`Ncs`](Variant::Ncs), `10xx` is [`Rfc`](Variant::Rfc), `110x` is
    /// [`Microsoft`](Variant::Microsoft), `111x` is
    /// [`Future`](Variant::Future).
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    /// use xbase::uuid::Variant;
    ///
    /// let id = Uuid::parse("919108f7-52d1-4320-9bac-f847db4148a8")?;
    /// assert_eq!(id.variant(), Variant::Rfc);
    /// let other = Uuid::parse("919108f7-52d1-4320-dbac-f847db4148a8")?;
    /// assert_eq!(other.variant(), Variant::Microsoft);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub const fn variant(&self) -> Variant {
        let [_, _, _, _, _, _, _, _, byte, ..] = self.0;
        match byte {
            0x00..=0x7F => Variant::Ncs,
            0x80..=0xBF => Variant::Rfc,
            0xC0..=0xDF => Variant::Microsoft,
            0xE0..=0xFF => Variant::Future,
        }
    }

    /// The time inside the UUID as milliseconds since 1970: for versions
    /// 7, 1 and 6. `None` for every other version, and for the nil and
    /// the max UUID.
    ///
    /// For versions 1 and 6 the time is kept in steps of 100 nanoseconds
    /// since 1582. It is rounded down to the millisecond (toward the
    /// past, also before 1970), and it is negative for times before
    /// 1970: from -12 219 292 800 000 up to 103 072 857 660 684.
    ///
    /// The time is what the maker of the UUID wrote. It is not checked
    /// against anything.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// // 2022-02-22T19:22:22Z, as version 7, 1 and 6.
    /// for text in [
    ///     "017f22e2-79b0-7cc3-98c4-dc0c0c07398f",
    ///     "c232ab00-9414-11ec-b3c8-9f6bdeced846",
    ///     "1ec9414c-232a-6b00-b3c8-9f6bdeced846",
    /// ] {
    ///     assert_eq!(Uuid::parse(text)?.unix_millis(), Some(1_645_557_742_000));
    /// }
    ///
    /// // Version 1 with the time zero: 1582-10-15.
    /// let first = Uuid::parse("00000000-0000-1000-8000-000000000000")?;
    /// assert_eq!(first.unix_millis(), Some(-12_219_292_800_000));
    ///
    /// assert_eq!(Uuid::v4_from_bytes([0; 16]).unix_millis(), None);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn unix_millis(&self) -> Option<i64> {
        match self.version()? {
            Version::V7 => {
                let [t0, t1, t2, t3, t4, t5, ..] = self.0;
                Some(i64::from_be_bytes([0, 0, t0, t1, t2, t3, t4, t5]))
            }
            Version::V1 | Version::V6 => {
                // At most 60 bits, so the conversion and the subtraction
                // always succeed.
                let ticks = i64::try_from(self.gregorian_ticks()?).ok()?;
                ticks
                    .checked_sub(GREGORIAN_TICKS_AT_UNIX_EPOCH)?
                    .checked_div_euclid(TICKS_PER_MILLI)
            }
            _ => None,
        }
    }

    /// For versions 1 and 6: the time in steps of 100 nanoseconds since
    /// 1582-10-15T00:00:00Z, 60 bits. `None` for every other version.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// let v1 = Uuid::parse("c232ab00-9414-11ec-b3c8-9f6bdeced846")?;
    /// let v6 = Uuid::parse("1ec9414c-232a-6b00-b3c8-9f6bdeced846")?;
    /// assert_eq!(v1.gregorian_ticks(), Some(0x1EC_9414_C232_AB00));
    /// assert_eq!(v6.gregorian_ticks(), Some(0x1EC_9414_C232_AB00));
    /// assert_eq!(Uuid::NIL.gregorian_ticks(), None);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn gregorian_ticks(&self) -> Option<u64> {
        let [b0, b1, b2, b3, b4, b5, b6, b7, ..] = self.0;
        match self.version()? {
            // time_low, time_mid, version and time_high.
            Version::V1 => Some(u64::from_be_bytes([b6 & 0x0F, b7, b4, b5, b0, b1, b2, b3])),
            // The same 60 bits in reading order, with the version
            // between the top 48 and the low 12.
            Version::V6 => {
                let top = u64::from_be_bytes([0, 0, b0, b1, b2, b3, b4, b5]);
                let low = u64::from(u16::from_be_bytes([b6 & 0x0F, b7]));
                Some(top.wrapping_shl(12) | low)
            }
            _ => None,
        }
    }

    /// For versions 1 and 6: the 14-bit clock sequence. `None` for every
    /// other version.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// let v1 = Uuid::parse("c232ab00-9414-11ec-b3c8-9f6bdeced846")?;
    /// assert_eq!(v1.clock_sequence(), Some(0x33C8));
    /// assert_eq!(Uuid::MAX.clock_sequence(), None);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn clock_sequence(&self) -> Option<u16> {
        let [_, _, _, _, _, _, _, _, high, low, ..] = self.0;
        match self.version()? {
            Version::V1 | Version::V6 => Some(u16::from_be_bytes([high & 0x3F, low])),
            _ => None,
        }
    }

    /// For versions 1 and 6: the six node bytes. `None` for every other
    /// version.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// let v6 = Uuid::parse("1ec9414c-232a-6b00-b3c8-9f6bdeced846")?;
    /// assert_eq!(v6.node(), Some([0x9F, 0x6B, 0xDE, 0xCE, 0xD8, 0x46]));
    /// assert_eq!(Uuid::v4_from_bytes([0; 16]).node(), None);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn node(&self) -> Option<[u8; 6]> {
        let [.., n0, n1, n2, n3, n4, n5] = self.0;
        match self.version()? {
            Version::V1 | Version::V6 => Some([n0, n1, n2, n3, n4, n5]),
            _ => None,
        }
    }
}
