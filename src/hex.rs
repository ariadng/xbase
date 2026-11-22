// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Hex (base16) text, as in RFC 4648.
//!
//! **[`decode`] and [`ANY_CASE`] read more than one spelling.** They
//! take `a` to `f` and `A` to `F`, mixed too, so `"ff"`, `"FF"` and
//! `"fF"` all give the same byte. Compare decoded bytes, never text, or
//! use [`LOWER`] or [`UPPER`], which read one case only and so accept
//! exactly one text for each byte string.
//!
//! # Rules
//!
//! - Decoding is canonical with [`LOWER`] and [`UPPER`]: a preset
//!   accepts exactly the text its encoder writes. [`encode`] writes
//!   lower case, [`encode_upper`] upper case.
//! - No `0x` prefix, no separators, no white space, no padding.
//! - Errors carry a code and, for a bad character, its byte position in
//!   the text as given as the attribute `position`. They never carry
//!   the character or any other part of the input.
//! - [`Hex::decode_into`] sets the whole output buffer to zero on every
//!   error, a buffer that is too small included, so no half-decoded
//!   secret stays in it. [`Hex::encode_into`] writes nothing into a
//!   buffer that is too small.
//! - Lengths are computed with checked arithmetic
//!   (`xbase.encoding.too_long`). A buffer whose size comes from the
//!   input is asked for in a way that can fail, and a refusal is the
//!   error `xbase.alloc.failed`. The error value itself and a few other
//!   small pieces of fixed size are allocated in the normal way; a
//!   program that cannot get even those is ended by the allocator, as
//!   any Rust program is. And where the system hands out more memory
//!   than it has, a request can be granted and the program be killed
//!   later. Decoding allocates once, and
//!   never more than half the size of the text.
//!
//! # Order of checks when decoding
//!
//! The first rule that the text breaks gives the error.
//!
//! 1. The characters. The first character that is not a hex digit of
//!    the codec, lowest position first, is `xbase.hex.invalid_char`.
//!    White space is such a character. So `"abc\n"` is an
//!    `invalid_char` at position 3, and `"00 00"`, five characters, is
//!    an `invalid_char` at position 2, not an `odd_length`.
//! 2. The length. An odd number of characters is
//!    `xbase.hex.odd_length`.
//! 3. The padding: hex has none.
//! 4. The unused bits of the last character: hex has none.
//! 5. For [`Hex::decode_into`] only, and only for text that passed
//!    every rule above: the room in the output buffer,
//!    `xbase.encoding.buffer_too_small`. Bad text is always reported as
//!    bad text, whatever the size of the buffer is.
//!
//! # Errors
//!
//! | Code | When |
//! |---|---|
//! | `xbase.hex.invalid_char` | A character that is not a hex digit of the codec. Attribute `position`: the byte position in the text as given. |
//! | `xbase.hex.odd_length` | The text has an odd number of characters. |
//! | `xbase.encoding.buffer_too_small` | An output buffer is too small. Attributes `needed` and `got`. |
//! | `xbase.encoding.too_long` | The length of the text does not fit in `usize`. |
//! | `xbase.alloc.failed` | Memory was refused. |
//!
//! # Constant time
//!
//! There is one implementation, and it is the careful one. A character
//! is mapped to its value, and a value to its character, by arithmetic
//! on ranges, with no table indexed by the data and no branch on the
//! data. The decoder does not stop at the first bad character: it folds
//! a "bad" flag over the whole text and looks at it once at the end.
//! Only then, on the failure path, a second plain pass finds the
//! position for the error. What is public and may change the timing:
//! lengths, and whether the input was valid at all.
//!
//! Written so that, for input of a given length, the same instructions
//! run whatever the bytes are. Checked for correctness against a plain
//! table for all 256 byte values. **Not** checked on the machine code:
//! Rust has no stable, safe way to stop the compiler from turning this
//! code into branches or tables, and `black_box` is, by its own
//! documentation, only a hint. Treat it as careful best effort, not as a
//! proof.
//!
//! # Examples
//!
//! ```
//! use xbase::hex;
//!
//! assert_eq!(hex::encode([0xde, 0xad, 0xbe, 0xef])?, "deadbeef");
//! assert_eq!(hex::decode("DEADbeef")?, [0xde, 0xad, 0xbe, 0xef]);
//!
//! // One spelling only:
//! assert!(hex::LOWER.decode("DEADbeef").is_err());
//!
//! // A bad character gives its position, never the character.
//! let error = hex::decode("0g").unwrap_err();
//! assert!(error.has_code("xbase.hex.invalid_char"));
//! assert_eq!(error.position(), Some(1));
//! # Ok::<(), xbase::Error>(())
//! ```

use std::fmt;
use std::fmt::Write as _;

use crate::error::{Error, Result, codes};
use crate::util::alloc::vec_with_capacity;
use crate::util::alphabet::mask_in_range;
use crate::util::codec::{
    decode_to_vec, encode_room, finish_decode_into, mask_of, too_long, written_text,
};
use crate::util::internal;

/// The settings of a hex codec. Use one of the presets [`LOWER`],
/// [`UPPER`] or [`ANY_CASE`].
///
/// # Examples
///
/// ```
/// use xbase::hex::{self, Hex};
///
/// let codec: Hex = hex::UPPER;
/// assert_eq!(codec.encode([0xab])?, "AB");
/// assert_ne!(hex::UPPER, hex::LOWER);
/// # Ok::<(), xbase::Error>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hex {
    write_upper: bool,
    read_lower: bool,
    read_upper: bool,
}

/// Writes `a` to `f`; reads `a` to `f` only.
///
/// # Examples
///
/// ```
/// use xbase::hex;
///
/// assert_eq!(hex::LOWER.encode([0xc0, 0xde])?, "c0de");
/// assert_eq!(hex::LOWER.decode("c0de")?, [0xc0, 0xde]);
/// assert!(hex::LOWER.decode("C0DE").is_err());
/// # Ok::<(), xbase::Error>(())
/// ```
pub const LOWER: Hex = Hex {
    write_upper: false,
    read_lower: true,
    read_upper: false,
};

/// Writes `A` to `F`; reads `A` to `F` only.
///
/// # Examples
///
/// ```
/// use xbase::hex;
///
/// assert_eq!(hex::UPPER.encode([0xc0, 0xde])?, "C0DE");
/// assert_eq!(hex::UPPER.decode("C0DE")?, [0xc0, 0xde]);
/// assert!(hex::UPPER.decode("c0de").is_err());
/// # Ok::<(), xbase::Error>(())
/// ```
pub const UPPER: Hex = Hex {
    write_upper: true,
    read_lower: false,
    read_upper: true,
};

/// Writes `a` to `f`; reads both cases, mixed too.
///
/// Two texts can give the same bytes with this preset: compare decoded
/// bytes, never text.
///
/// # Examples
///
/// ```
/// use xbase::hex;
///
/// assert_eq!(hex::ANY_CASE.encode([0xc0, 0xde])?, "c0de");
/// assert_eq!(hex::ANY_CASE.decode("C0de")?, [0xc0, 0xde]);
/// assert_eq!(hex::ANY_CASE.decode("c0DE")?, [0xc0, 0xde]);
/// # Ok::<(), xbase::Error>(())
/// ```
pub const ANY_CASE: Hex = Hex {
    write_upper: false,
    read_lower: true,
    read_upper: true,
};

/// What is added to a value of 10 to 15, on top of `b'0'`, to reach the
/// lower-case letter: `b'a' - b'0' - 10`.
const LOWER_LETTER_STEP: u8 = 39;

/// The same for the upper-case letter: `b'A' - b'0' - 10`.
const UPPER_LETTER_STEP: u8 = 7;

/// The hex digit of a value 0 to 15. No branch and no table lookup on
/// the value. `letter_step` is one of the two constants above.
fn digit_of(value: u8, letter_step: u8) -> u8 {
    let is_letter = mask_in_range(value, 10, 15);
    value
        .wrapping_add(b'0')
        .wrapping_add(is_letter & letter_step)
}

/// The two hex digits of a byte.
fn digits_of(byte: u8, letter_step: u8) -> (u8, u8) {
    (
        digit_of(byte.wrapping_shr(4), letter_step),
        digit_of(byte & 0x0F, letter_step),
    )
}

/// The error for hex text with an odd number of characters.
fn odd_length() -> Error {
    Error::invalid_input(
        codes::HEX_ODD_LENGTH,
        "hex text must have an even number of characters",
    )
}

/// The message of the error for a state the encoder cannot reach.
const NOT_ASCII: &str = "hex: the encoder wrote a byte that is not ASCII";

impl Hex {
    /// The step for the letters this codec writes.
    fn letter_step(&self) -> u8 {
        if self.write_upper {
            UPPER_LETTER_STEP
        } else {
            LOWER_LETTER_STEP
        }
    }

    /// The value (0 to 15) of a character, and `0xFF` when the character
    /// is not a digit this codec reads (the value is then 0). No branch
    /// and no table lookup on the character.
    fn value_of(&self, c: u8) -> (u8, u8) {
        let digit = mask_in_range(c, b'0', b'9');
        let lower = mask_in_range(c, b'a', b'f') & mask_of(self.read_lower);
        let upper = mask_in_range(c, b'A', b'F') & mask_of(self.read_upper);
        let value = (digit & c.wrapping_sub(b'0'))
            | (lower & c.wrapping_sub(b'a').wrapping_add(10))
            | (upper & c.wrapping_sub(b'A').wrapping_add(10));
        (value, !(digit | lower | upper))
    }

    /// The plain form of the same rule, for the failure path only.
    fn reads(&self, c: u8) -> bool {
        match c {
            b'0'..=b'9' => true,
            b'a'..=b'f' => self.read_lower,
            b'A'..=b'F' => self.read_upper,
            _ => false,
        }
    }

    /// The error for the first character this codec does not read.
    fn invalid_char(&self, text: &[u8]) -> Error {
        match text.iter().position(|&c| !self.reads(c)) {
            Some(position) => Error::invalid_input(
                codes::HEX_INVALID_CHAR,
                "a character that is not a hex digit of this codec",
            )
            .with_attr("position", position),
            None => internal("hex: the two passes of the decoder disagree"),
        }
    }

    /// Writes the digits of `data` to `out`, which must be exactly twice
    /// as long.
    fn encode_exact(&self, data: &[u8], out: &mut [u8]) {
        let step = self.letter_step();
        for (byte, pair) in data.iter().zip(out.chunks_exact_mut(2)) {
            if let [high, low] = pair {
                (*high, *low) = digits_of(*byte, step);
            }
        }
    }

    /// Reads every character of `text`, of any length, and writes the
    /// bytes of its pairs into `out` for as long as `out` has room. No
    /// early exit, and no branch on a character. Gives `0x00` when every
    /// character is a digit of this codec.
    fn decode_pass(&self, text: &[u8], out: &mut [u8]) -> u8 {
        let mut bad = 0u8;
        let written = out.len().min(text.len() / 2);
        for (pair, slot) in text.chunks_exact(2).zip(out.iter_mut()) {
            if let [high, low] = pair {
                let (high, bad_high) = self.value_of(*high);
                let (low, bad_low) = self.value_of(*low);
                bad |= bad_high | bad_low;
                *slot = high.wrapping_shl(4) | low;
            }
        }
        // What the loop above did not reach: the pairs that have no room
        // in `out`, and the last character of text of odd length. These
        // are only looked at.
        let rest = text.get(written.saturating_mul(2)..).unwrap_or(&[]);
        for &c in rest {
            bad |= self.value_of(c).1;
        }
        bad
    }

    /// The rules for text, in their order: characters, then the length.
    /// `out` gets the bytes for as long as it has room; a buffer that is
    /// too small is the business of the caller, after this. On an error
    /// `out` holds partial data: the caller sets it to zero.
    fn decode_text(&self, text: &[u8], out: &mut [u8]) -> Result<()> {
        if self.decode_pass(text, out) != 0 {
            return Err(self.invalid_char(text));
        }
        if text.len() % 2 != 0 {
            return Err(odd_length());
        }
        Ok(())
    }

    /// Encodes bytes as hex text.
    ///
    /// Fails only when the length overflows (`xbase.encoding.too_long`)
    /// or memory is refused (`xbase.alloc.failed`).
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::hex;
    ///
    /// assert_eq!(hex::LOWER.encode("foo")?, "666f6f");
    /// assert_eq!(hex::UPPER.encode([0x0f, 0xa0])?, "0FA0");
    /// assert_eq!(hex::LOWER.encode(b"")?, "");
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn encode(&self, data: impl AsRef<[u8]>) -> Result<String> {
        let data = data.as_ref();
        let len = encoded_len(data.len())?;
        let mut buf = vec_with_capacity(len)?;
        buf.resize(len, 0);
        self.encode_exact(data, &mut buf);
        String::from_utf8(buf).map_err(|_| internal(NOT_ASCII))
    }

    /// Encodes into `out` and returns the written part as text.
    ///
    /// Nothing is allocated. A buffer that is too small is an error
    /// (`xbase.encoding.buffer_too_small`, with the attributes `needed`
    /// and `got`) and nothing is written: the buffer stays as it was. A
    /// larger buffer is fine: only its first part is written.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::hex;
    ///
    /// let mut buf = [0u8; 8];
    /// let text = hex::LOWER.encode_into(&[0xbe, 0xef], &mut buf)?;
    /// assert_eq!(text, "beef");
    ///
    /// let mut small = [0x2Eu8; 3];
    /// let error = hex::LOWER.encode_into(&[0xbe, 0xef], &mut small).unwrap_err();
    /// assert!(error.has_code("xbase.encoding.buffer_too_small"));
    /// assert_eq!(small, [0x2E; 3]);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn encode_into<'a>(&self, data: &[u8], out: &'a mut [u8]) -> Result<&'a str> {
        let room = encode_room(out, encoded_len(data.len())?)?;
        self.encode_exact(data, room);
        written_text(room, NOT_ASCII)
    }

    /// Decodes hex text into bytes.
    ///
    /// The text is any bytes: a `&str`, a `String`, a `&[u8]`. Text that
    /// is not valid UTF-8 is a plain `xbase.hex.invalid_char`. The order
    /// of the checks is in the [module
    /// documentation](self#order-of-checks-when-decoding): a bad
    /// character is reported before an odd length.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::hex;
    ///
    /// assert_eq!(hex::UPPER.decode("666F6F")?, b"foo");
    ///
    /// let error = hex::UPPER.decode("ABC").unwrap_err();
    /// assert!(error.has_code("xbase.hex.odd_length"));
    ///
    /// let error = hex::UPPER.decode("666f").unwrap_err();
    /// assert!(error.has_code("xbase.hex.invalid_char"));
    /// assert_eq!(error.position(), Some(3));
    ///
    /// // A bad character comes before the length rule.
    /// let error = hex::UPPER.decode("ABC\n").unwrap_err();
    /// assert!(error.has_code("xbase.hex.invalid_char"));
    /// assert_eq!(error.position(), Some(3));
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn decode(&self, text: impl AsRef<[u8]>) -> Result<Vec<u8>> {
        let text = text.as_ref();
        // Text of odd length is refused whatever its characters are, so
        // no memory is asked for it. It is still read, for the first
        // rule of the order.
        let size = if text.len() % 2 == 0 {
            text.len() / 2
        } else {
            0
        };
        decode_to_vec(size, |buf| self.decode_text(text, buf))
    }

    /// Decodes into `out` and returns the written part.
    ///
    /// Nothing is allocated. A larger buffer is fine: only its first
    /// part is written. **On every error the whole of `out` is set to
    /// zero**, also when the error is a buffer that is too small
    /// (`xbase.encoding.buffer_too_small`, with the attributes `needed`
    /// and `got`). That error is given only for valid text; bad text is
    /// reported as bad text, whatever the size of the buffer is.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::hex;
    ///
    /// let mut buf = [0xAAu8; 4];
    /// assert_eq!(hex::ANY_CASE.decode_into(b"BEef", &mut buf)?, [0xbe, 0xef]);
    ///
    /// let mut buf = [0xAAu8; 4];
    /// assert!(hex::ANY_CASE.decode_into(b"beefxx", &mut buf).is_err());
    /// assert_eq!(buf, [0, 0, 0, 0]);
    ///
    /// let mut small = [0xAAu8; 1];
    /// let error = hex::ANY_CASE.decode_into(b"beef", &mut small).unwrap_err();
    /// assert!(error.has_code("xbase.encoding.buffer_too_small"));
    /// assert_eq!(small, [0]);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn decode_into<'a>(&self, text: &[u8], out: &'a mut [u8]) -> Result<&'a [u8]> {
        let result = self.decode_text(text, out).map(|()| text.len() / 2);
        finish_decode_into(out, result)
    }
}

/// Encodes bytes as lower-case hex text ([`LOWER`]).
///
/// # Examples
///
/// ```
/// assert_eq!(xbase::hex::encode("foobar")?, "666f6f626172");
/// assert_eq!(xbase::hex::encode([0u8, 255])?, "00ff");
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn encode(data: impl AsRef<[u8]>) -> Result<String> {
    LOWER.encode(data)
}

/// Encodes bytes as upper-case hex text ([`UPPER`]).
///
/// # Examples
///
/// ```
/// assert_eq!(xbase::hex::encode_upper("foobar")?, "666F6F626172");
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn encode_upper(data: impl AsRef<[u8]>) -> Result<String> {
    UPPER.encode(data)
}

/// Decodes hex text in either case ([`ANY_CASE`]).
///
/// Two texts can give the same bytes: `"ff"` and `"FF"` both decode.
/// Compare decoded bytes, never text, or use [`LOWER`] or [`UPPER`].
///
/// # Examples
///
/// ```
/// use xbase::hex;
///
/// assert_eq!(hex::decode("DEADbeef")?, [0xde, 0xad, 0xbe, 0xef]);
/// assert_eq!(hex::decode("")?, []);
/// assert!(hex::decode("0x00").is_err());
/// assert!(hex::decode("00 00").is_err());
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn decode(text: impl AsRef<[u8]>) -> Result<Vec<u8>> {
    ANY_CASE.decode(text)
}

/// The length of the hex text for `data_len` bytes. An error
/// (`xbase.encoding.too_long`) on overflow.
///
/// # Examples
///
/// ```
/// use xbase::hex;
///
/// assert_eq!(hex::encoded_len(0)?, 0);
/// assert_eq!(hex::encoded_len(16)?, 32);
/// assert!(hex::encoded_len(usize::MAX).is_err());
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn encoded_len(data_len: usize) -> Result<usize> {
    data_len.checked_mul(2).ok_or_else(too_long)
}

/// The number of bytes that hex text of `text_len` characters holds. An
/// error (`xbase.hex.odd_length`) when the length is odd.
///
/// # Examples
///
/// ```
/// use xbase::hex;
///
/// assert_eq!(hex::decoded_len(0)?, 0);
/// assert_eq!(hex::decoded_len(32)?, 16);
/// assert!(hex::decoded_len(31).is_err());
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn decoded_len(text_len: usize) -> Result<usize> {
    if text_len % 2 != 0 {
        return Err(odd_length());
    }
    Ok(text_len / 2)
}

/// A value that prints bytes as lower-case hex, with no allocation and
/// no `Result`. Width and fill in the format string are ignored.
///
/// Its `Debug` form (`{:?}`) does not print the bytes in any form, only
/// how many there are: see [`Display`].
///
/// # Examples
///
/// ```
/// use xbase::hex;
///
/// assert_eq!(hex::display(&[0x0f, 0xa0]).to_string(), "0fa0");
/// assert_eq!(format!("id={}", hex::display(b"\x01\x02")), "id=0102");
/// assert_eq!(format!("{:>10}", hex::display(&[0xff])), "ff");
/// ```
pub fn display(data: &[u8]) -> Display<'_> {
    Display { data }
}

/// Prints bytes as lower-case hex. Made by [`display`].
///
/// Only `{}` prints the bytes. `Debug` (`{:?}` and `{:#?}`) prints the
/// number of bytes and nothing of the data, so that a struct
/// that holds one of these and derives `Debug`, or a `{:?}` typed by
/// mistake, does not print the bytes in a second form.
///
/// # Examples
///
/// ```
/// use xbase::hex;
///
/// let shown: hex::Display<'_> = hex::display(&[0xca, 0xfe]);
/// assert_eq!(format!("{shown}"), "cafe");
/// assert_eq!(format!("{shown:?}"), "Display { len: 2 }");
/// ```
#[derive(Clone, Copy)]
pub struct Display<'a> {
    data: &'a [u8],
}

impl fmt::Display for Display<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for &byte in self.data {
            let (high, low) = digits_of(byte, LOWER_LETTER_STEP);
            f.write_char(char::from(high))?;
            f.write_char(char::from(low))?;
        }
        Ok(())
    }
}

impl fmt::Debug for Display<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Display")
            .field("len", &self.data.len())
            .finish()
    }
}
