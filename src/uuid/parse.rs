// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Reading UUID text.
//!
//! All three parsers work on bytes, so a character of more than one byte
//! can never be cut in two. No white space is skipped and nothing is
//! trimmed. An error says where and what, never which bytes were given.

use super::Uuid;
use crate::error::{Error, Result, codes};
use crate::util::alphabet::hex_value;

/// The length of the `8-4-4-4-12` form.
const HYPHENATED_LEN: usize = 36;
/// The length of the form without hyphens.
const SIMPLE_LEN: usize = 32;
/// The length of the URN form.
const URN_LEN: usize = 45;
/// The prefix of the URN form. It is read in any letter case.
const URN_PREFIX: &[u8; 9] = b"urn:uuid:";

impl Uuid {
    /// Reads the `8-4-4-4-12` form only, in either letter case. No white
    /// space, no prefix, no braces.
    ///
    /// # Errors
    ///
    /// The checks run in this order, and the first that fails decides:
    ///
    /// 1. The text must be exactly 36 bytes long:
    ///    `xbase.uuid.invalid_length`, with the length of the text in
    ///    bytes as the attribute `length`.
    /// 2. Bytes 8, 13, 18 and 23 must be `-`, and no other byte may be:
    ///    `xbase.uuid.invalid_format`.
    /// 3. Every other byte must be a hex digit. The first that is not
    ///    gives `xbase.uuid.invalid_char`, with its byte offset as the
    ///    attribute `position`.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// let id = Uuid::parse("017F22E2-79B0-7CC3-98C4-DC0C0C07398F")?;
    /// assert_eq!(id.to_string(), "017f22e2-79b0-7cc3-98c4-dc0c0c07398f");
    ///
    /// let error = Uuid::parse("017f22e2-79b0-7cc3-98c4-dc0c0c07398g").unwrap_err();
    /// assert_eq!(error.code(), "xbase.uuid.invalid_char");
    /// assert_eq!(error.position(), Some(35));
    ///
    /// // The other forms are read by `parse_lenient` only.
    /// assert!(Uuid::parse("017f22e279b07cc398c4dc0c0c07398f").is_err());
    /// assert!(Uuid::parse(" 017f22e2-79b0-7cc3-98c4-dc0c0c07398f").is_err());
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn parse(text: &str) -> Result<Uuid> {
        hyphenated(text.as_bytes(), 0, text.len())
    }

    /// As [`parse`](Uuid::parse), and also three more forms. Which form
    /// a text is read as:
    ///
    /// 1. **Braces.** A text whose first byte is `{` or whose last byte
    ///    is `}` must have both. Between them stands the `8-4-4-4-12`
    ///    form and nothing else: no URN, no form without hyphens, no
    ///    second pair of braces.
    /// 2. **URN.** A text of 45 bytes must begin with `urn:uuid:`, in any
    ///    letter case, followed by the `8-4-4-4-12` form.
    /// 3. **Hyphenated.** A text of 36 bytes is read as by `parse`.
    /// 4. **Simple.** A text of 32 bytes must be 32 hex digits.
    ///
    /// Everything else is refused. As in `parse`, hex digits are read in
    /// either case, and no white space is skipped anywhere.
    ///
    /// # Errors
    ///
    /// - `xbase.uuid.invalid_format`: one brace without the other; 45
    ///   bytes that do not begin with `urn:uuid:`; a hyphen missing or
    ///   misplaced; a hyphen in the simple form.
    /// - `xbase.uuid.invalid_length`: the text, or the part between the
    ///   braces, has a length that none of the forms has. That is also
    ///   the answer for `{urn:uuid:...}`, for braces around 32 digits and
    ///   for `urn:uuid:` before 32 digits. The attribute `length` is the
    ///   length in bytes of the whole text, with the braces counted.
    /// - `xbase.uuid.invalid_char`: a byte that is not a hex digit. The
    ///   attribute `position` is its byte offset in the whole text, with
    ///   the brace or prefix counted.
    ///
    /// Braces are checked first, then the length, then the prefix, then
    /// hyphens, then digits.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// let id = Uuid::parse("919108f7-52d1-4320-9bac-f847db4148a8")?;
    /// for text in [
    ///     "919108f7-52d1-4320-9bac-f847db4148a8",
    ///     "919108f752d143209bacf847db4148a8",
    ///     "urn:uuid:919108f7-52d1-4320-9bac-f847db4148a8",
    ///     "URN:UUID:919108F7-52D1-4320-9BAC-F847DB4148A8",
    ///     "{919108f7-52d1-4320-9bac-f847db4148a8}",
    /// ] {
    ///     assert_eq!(Uuid::parse_lenient(text)?, id);
    /// }
    ///
    /// for text in [
    ///     "{919108f7-52d1-4320-9bac-f847db4148a8",
    ///     "{urn:uuid:919108f7-52d1-4320-9bac-f847db4148a8}",
    ///     "urn:uuid:919108f752d143209bacf847db4148a8",
    ///     "919108f7-52d143209bacf847db4148a8",
    ///     "919108f752d143209bacf847db4148a8\n",
    /// ] {
    ///     assert!(Uuid::parse_lenient(text).is_err());
    /// }
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn parse_lenient(text: &str) -> Result<Uuid> {
        let text = text.as_bytes();
        let opens = text.first() == Some(&b'{');
        let closes = text.last() == Some(&b'}');
        if opens || closes {
            return match text {
                [b'{', inside @ .., b'}'] => hyphenated(inside, 1, text.len()),
                _ => Err(format_error("one brace has no partner")),
            };
        }
        match text.len() {
            HYPHENATED_LEN => hyphenated(text, 0, text.len()),
            SIMPLE_LEN => simple(text),
            URN_LEN => match text.split_first_chunk::<9>() {
                Some((prefix, rest)) if prefix.eq_ignore_ascii_case(URN_PREFIX) => {
                    hyphenated(rest, URN_PREFIX.len(), text.len())
                }
                _ => Err(format_error("the text does not begin with urn:uuid:")),
            },
            _ => Err(length_error(text.len())),
        }
    }

    /// As [`parse`](Uuid::parse), for text that is not known to be UTF-8.
    /// The rules and the errors are the same; bytes that are not ASCII
    /// are simply not hex digits.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Uuid;
    ///
    /// let id = Uuid::parse_bytes(b"2ed6657d-e927-568b-95e1-2665a8aea6a2")?;
    /// assert_eq!(id.to_u128(), 0x2ed6657d_e927_568b_95e1_2665a8aea6a2);
    ///
    /// let error = Uuid::parse_bytes(b"\xFF\xFE\xFD6657d-e927-568b-95e1-2665a8aea6a2").unwrap_err();
    /// assert_eq!(error.code(), "xbase.uuid.invalid_char");
    /// assert_eq!(error.position(), Some(0));
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn parse_bytes(text: &[u8]) -> Result<Uuid> {
        hyphenated(text, 0, text.len())
    }
}

/// True for the four places of the hyphens in the `8-4-4-4-12` form.
const fn is_hyphen_place(index: usize) -> bool {
    matches!(index, 8 | 13 | 18 | 23)
}

/// Reads the `8-4-4-4-12` form. `offset` is where `text` begins in what
/// the caller was given; it is added to the position in an error.
/// `given` is the length of what the caller was given; it is the
/// attribute `length` of a length error.
fn hyphenated(text: &[u8], offset: usize, given: usize) -> Result<Uuid> {
    if text.len() != HYPHENATED_LEN {
        return Err(length_error(given));
    }
    // Hyphens first: all four in place, and none anywhere else.
    for (index, &byte) in text.iter().enumerate() {
        if (byte == b'-') != is_hyphen_place(index) {
            return Err(format_error("a hyphen is missing or in a wrong place"));
        }
    }
    let mut value: u128 = 0;
    for (index, &byte) in text.iter().enumerate() {
        if is_hyphen_place(index) {
            continue;
        }
        value = push_digit(value, byte, offset.saturating_add(index))?;
    }
    Ok(Uuid::from_u128(value))
}

/// Reads 32 hex digits.
fn simple(text: &[u8]) -> Result<Uuid> {
    if text.len() != SIMPLE_LEN {
        return Err(length_error(text.len()));
    }
    if text.contains(&b'-') {
        return Err(format_error("a hyphen in the form without hyphens"));
    }
    let mut value: u128 = 0;
    for (index, &byte) in text.iter().enumerate() {
        value = push_digit(value, byte, index)?;
    }
    Ok(Uuid::from_u128(value))
}

/// Adds one hex digit at the low end of `value`.
fn push_digit(value: u128, byte: u8, position: usize) -> Result<u128> {
    match hex_value(byte) {
        Some(digit) => Ok(value.wrapping_shl(4) | u128::from(digit)),
        None => Err(Error::invalid_input(
            codes::UUID_INVALID_CHAR,
            "the text has a byte that is not a hex digit",
        )
        .with_attr("position", position)),
    }
}

/// `given` is the length in bytes of the whole text the caller gave,
/// braces and all. A length is not content, so it may be shown.
fn length_error(given: usize) -> Error {
    Error::invalid_input(
        codes::UUID_INVALID_LENGTH,
        "the text does not have the length of a UUID",
    )
    .with_attr("length", given)
}

fn format_error(message: &'static str) -> Error {
    Error::invalid_input(codes::UUID_INVALID_FORMAT, message)
}
