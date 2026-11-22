// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The 26-character text of a ULID.
//!
//! This is not the byte-stream base32 codec: a ULID is one 128-bit
//! number written in 26 digits of base 32, so the two spare bits are in
//! front. The code here is plain, with branches on the data: a ULID is
//! not a secret.

use core::fmt;

use super::Ulid;
use crate::error::{Error, Result, codes};
use crate::util::alphabet::{CROCKFORD, crockford_value};

/// The number of characters in the text of a ULID.
const TEXT_LEN: usize = 26;

impl Ulid {
    /// Reads the text of a ULID: 26 characters in either case.
    ///
    /// `I`, `L`, `O` and `U`, hyphens, spaces and every other byte are
    /// errors, and so is a first character above `7`.
    ///
    /// # Errors
    ///
    /// Checked in this order:
    ///
    /// 1. `xbase.ulid.invalid_length` when the text is not 26 bytes long
    ///    (attribute `length`).
    /// 2. `xbase.ulid.invalid_char` for the first byte that is not a
    ///    symbol of the alphabet (attribute `position`, from 0).
    /// 3. `xbase.ulid.overflow` when the first character is above `7`.
    ///
    /// No error holds a byte of the text.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Ulid;
    ///
    /// let id = Ulid::parse("01ARZ3NDEKTSV4RRFFQ69G5FAV")?;
    /// assert_eq!(Ulid::parse("01arz3ndektsv4rrffq69g5fav")?, id);
    ///
    /// let error = Ulid::parse("01ARZ3NDEKTSV4RRFFQ69G5FAL").unwrap_err();
    /// assert_eq!(error.code(), "xbase.ulid.invalid_char");
    /// assert_eq!(error.position(), Some(25));
    ///
    /// let error = Ulid::parse("80000000000000000000000000").unwrap_err();
    /// assert_eq!(error.code(), "xbase.ulid.overflow");
    ///
    /// let error = Ulid::parse("01ARZ3NDEK").unwrap_err();
    /// assert_eq!(error.code(), "xbase.ulid.invalid_length");
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn parse(text: &str) -> Result<Ulid> {
        decode(text.as_bytes(), false)
    }

    /// As [`parse`](Ulid::parse), with Crockford's rule for text typed by
    /// hand: `I`, `i`, `L`, `l` read as 1, and `O`, `o` as 0. `U` stays
    /// an error.
    ///
    /// With this rule one ULID has many spellings. Use it for text a
    /// person typed; compare and store the parsed value, never the text.
    ///
    /// # Errors
    ///
    /// As [`parse`](Ulid::parse).
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Ulid;
    ///
    /// let typed = Ulid::parse_lenient("OlARZ3NDEKTSV4RRFFQ69G5FAV")?;
    /// assert_eq!(typed.to_string(), "01ARZ3NDEKTSV4RRFFQ69G5FAV");
    /// assert!(Ulid::parse("OlARZ3NDEKTSV4RRFFQ69G5FAV").is_err());
    /// assert!(Ulid::parse_lenient("U1ARZ3NDEKTSV4RRFFQ69G5FAV").is_err());
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn parse_lenient(text: &str) -> Result<Ulid> {
        decode(text.as_bytes(), true)
    }

    /// As [`parse`](Ulid::parse), for text that is not known to be UTF-8.
    ///
    /// # Errors
    ///
    /// As [`parse`](Ulid::parse). A byte that is not ASCII is
    /// `xbase.ulid.invalid_char`.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Ulid;
    ///
    /// let id = Ulid::parse_bytes(b"01ARZ3NDEKTSV4RRFFQ69G5FAV")?;
    /// assert_eq!(id.unix_millis(), 1_469_922_850_259);
    ///
    /// let error = Ulid::parse_bytes(b"01ARZ3NDEKTSV4RRFFQ69G5F\xFF\xFE").unwrap_err();
    /// assert_eq!(error.code(), "xbase.ulid.invalid_char");
    /// assert_eq!(error.position(), Some(24));
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn parse_bytes(text: &[u8]) -> Result<Ulid> {
        decode(text, false)
    }

    /// Writes the 26 upper-case characters into `out` and returns them
    /// as text. Nothing is allocated.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Ulid;
    ///
    /// let id = Ulid::from_u128(0x01563E3AB5D3D6764C61EFB99302BD5B);
    /// let mut buf = [0u8; 26];
    /// assert_eq!(id.encode_into(&mut buf), "01ARZ3NDEKTSV4RRFFQ69G5FAV");
    /// assert_eq!(&buf, b"01ARZ3NDEKTSV4RRFFQ69G5FAV");
    /// ```
    pub fn encode_into<'a>(&self, out: &'a mut [u8; 26]) -> &'a str {
        // From the last character to the first, five bits each. After 25
        // steps three bits are left, so the first character is 0 to 7.
        let mut rest = self.0;
        for slot in out.iter_mut().rev() {
            let [.., low] = rest.to_be_bytes();
            *slot = CROCKFORD
                .get(usize::from(low & 0x1F))
                .copied()
                .unwrap_or(b'0');
            rest >>= 5;
        }
        // Every byte is a symbol of the alphabet, so this is ASCII and
        // the conversion cannot fail.
        core::str::from_utf8(out).unwrap_or_default()
    }
}

/// Reads 26 symbols. The checks are in the documented order: length,
/// first bad character, overflow.
fn decode(text: &[u8], lenient: bool) -> Result<Ulid> {
    let Ok(symbols) = <&[u8; TEXT_LEN]>::try_from(text) else {
        return Err(Error::invalid_input(
            codes::ULID_INVALID_LENGTH,
            "the text does not have the length of a ULID",
        )
        .with_attr("length", text.len()));
    };
    let mut value: u128 = 0;
    let mut first: u8 = 0;
    for (position, &symbol) in symbols.iter().enumerate() {
        let Some(digit) = crockford_value(symbol, lenient) else {
            return Err(Error::invalid_input(
                codes::ULID_INVALID_CHAR,
                "the text has a byte that is not in the ULID alphabet",
            )
            .with_attr("position", position));
        };
        if position == 0 {
            first = digit;
        }
        // The two top bits of the first digit fall off here; they are
        // checked below, after every character was looked at.
        value = (value << 5) | u128::from(digit);
    }
    if first > 7 {
        return Err(Error::invalid_input(
            codes::ULID_OVERFLOW,
            "the first character is above 7: the value does not fit 128 bits",
        ));
    }
    Ok(Ulid(value))
}

/// 26 upper-case characters. Width, fill and alignment are honoured;
/// a precision cuts the text, as it does for `str`.
///
/// # Examples
///
/// ```
/// use xbase::Ulid;
///
/// assert_eq!(Ulid::MAX.to_string(), "7ZZZZZZZZZZZZZZZZZZZZZZZZZ");
/// assert_eq!(format!("{:>28}", Ulid::MIN), "  00000000000000000000000000");
/// ```
impl fmt::Display for Ulid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut buf = [0u8; TEXT_LEN];
        f.pad(self.encode_into(&mut buf))
    }
}

/// `Ulid(` then the 26 characters then `)`.
///
/// # Examples
///
/// ```
/// use xbase::Ulid;
///
/// assert_eq!(format!("{:?}", Ulid::MIN), "Ulid(00000000000000000000000000)");
/// ```
impl fmt::Debug for Ulid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut buf = [0u8; TEXT_LEN];
        f.write_str("Ulid(")?;
        f.write_str(self.encode_into(&mut buf))?;
        f.write_str(")")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_digit_at_every_place_reads_and_writes() {
        for place in 0..TEXT_LEN {
            let digits = if place == 0 { 8 } else { 32 };
            for (digit, &symbol) in CROCKFORD.iter().enumerate().take(digits) {
                let mut text = [b'0'; TEXT_LEN];
                text[place] = symbol;
                let expected = (digit as u128) << (5 * (TEXT_LEN - 1 - place));
                let id = decode(&text, false).unwrap();
                assert_eq!(id.to_u128(), expected);
                let mut buf = [0u8; TEXT_LEN];
                assert_eq!(id.encode_into(&mut buf).as_bytes(), &text);
            }
        }
    }
}
