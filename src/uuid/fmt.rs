// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Writing UUID text.

use core::fmt;

use super::Uuid;
use crate::util::alphabet::{HEX_LOWER, HEX_UPPER};

/// The hex digit for the low four bits of `value`.
fn digit(alphabet: &[u8; 16], value: u8) -> u8 {
    // The index is below 16, so `get` always finds a digit.
    alphabet
        .get(usize::from(value & 0x0F))
        .copied()
        .unwrap_or(b'0')
}

/// The 32 hex digits of a UUID, first to last.
fn digits<'a>(bytes: &'a [u8; 16], alphabet: &'a [u8; 16]) -> impl Iterator<Item = u8> + 'a {
    bytes
        .iter()
        .flat_map(move |&byte| [digit(alphabet, byte.wrapping_shr(4)), digit(alphabet, byte)])
}

/// The 36 bytes of the `8-4-4-4-12` form.
fn hyphenated(bytes: &[u8; 16], alphabet: &[u8; 16]) -> [u8; 36] {
    let mut out = [b'-'; 36];
    let places = out
        .iter_mut()
        .enumerate()
        .filter(|(index, _)| !matches!(index, 8 | 13 | 18 | 23))
        .map(|(_, place)| place);
    for (place, digit) in places.zip(digits(bytes, alphabet)) {
        *place = digit;
    }
    out
}

impl Uuid {
    /// 32 lower-case hex digits, no hyphens.
    /// [`parse_lenient`](Uuid::parse_lenient) reads it back.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// let id = Uuid::parse("919108F7-52D1-4320-9BAC-F847DB4148A8")?;
    /// assert_eq!(id.to_simple(), "919108f752d143209bacf847db4148a8");
    /// assert_eq!(Uuid::parse_lenient(&id.to_simple())?, id);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn to_simple(&self) -> String {
        digits(&self.0, HEX_LOWER).map(char::from).collect()
    }

    /// The URN form: `urn:uuid:` and then the `8-4-4-4-12` text in lower
    /// case. [`parse_lenient`](Uuid::parse_lenient) reads it back.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// let id = Uuid::from_u128(0x919108f7_52d1_4320_9bac_f847db4148a8);
    /// assert_eq!(id.to_urn(), "urn:uuid:919108f7-52d1-4320-9bac-f847db4148a8");
    /// assert_eq!(Uuid::parse_lenient(&id.to_urn())?, id);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn to_urn(&self) -> String {
        let mut text = String::with_capacity(45);
        text.push_str("urn:uuid:");
        text.extend(
            hyphenated(&self.0, HEX_LOWER)
                .iter()
                .map(|&b| char::from(b)),
        );
        text
    }

    /// The `8-4-4-4-12` form in upper case. [`parse`](Uuid::parse) reads
    /// it back.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// let id = Uuid::from_u128(0x919108f7_52d1_4320_9bac_f847db4148a8);
    /// assert_eq!(id.to_upper(), "919108F7-52D1-4320-9BAC-F847DB4148A8");
    /// assert_eq!(Uuid::parse(&id.to_upper())?, id);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn to_upper(&self) -> String {
        hyphenated(&self.0, HEX_UPPER)
            .iter()
            .map(|&b| char::from(b))
            .collect()
    }

    /// Writes the `8-4-4-4-12` form in lower case into `out` and returns
    /// it as text: the same text as `Display`. Nothing is allocated.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// let mut buffer = [0u8; 36];
    /// let text = Uuid::MAX.encode_into(&mut buffer);
    /// assert_eq!(text, "ffffffff-ffff-ffff-ffff-ffffffffffff");
    /// ```
    pub fn encode_into<'a>(&self, out: &'a mut [u8; 36]) -> &'a str {
        *out = hyphenated(&self.0, HEX_LOWER);
        // The buffer holds hex digits and hyphens only, so it is always
        // valid text; the empty text is never returned.
        core::str::from_utf8(out).unwrap_or_default()
    }
}

/// The `8-4-4-4-12` form in lower case, as RFC 9562 writes it.
///
/// Width, fill and alignment are honoured, as for a `str`. So is a
/// precision, which cuts the text short as it does for a `str`. The `#`
/// flag changes nothing.
///
/// ```
/// use xbase::Uuid;
///
/// let id = Uuid::from_u128(0x017f22e2_79b0_7cc3_98c4_dc0c0c07398f);
/// assert_eq!(id.to_string(), "017f22e2-79b0-7cc3-98c4-dc0c0c07398f");
/// assert_eq!(format!("{id:>38}"), "  017f22e2-79b0-7cc3-98c4-dc0c0c07398f");
/// assert_eq!(format!("{id:*<38}"), "017f22e2-79b0-7cc3-98c4-dc0c0c07398f**");
/// assert_eq!(format!("{id:.8}"), "017f22e2");
/// ```
impl fmt::Display for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut buffer = [0u8; 36];
        f.pad(self.encode_into(&mut buffer))
    }
}

/// `Uuid(` then the lower-case `8-4-4-4-12` text then `)`, on one line.
/// Width, fill, precision and the `#` flag change nothing.
///
/// ```
/// use xbase::Uuid;
///
/// assert_eq!(format!("{:?}", Uuid::NIL), "Uuid(00000000-0000-0000-0000-000000000000)");
/// assert_eq!(format!("{:#?}", Uuid::NIL), "Uuid(00000000-0000-0000-0000-000000000000)");
/// ```
impl fmt::Debug for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut buffer = [0u8; 36];
        f.write_str("Uuid(")?;
        f.write_str(self.encode_into(&mut buffer))?;
        f.write_str(")")
    }
}
