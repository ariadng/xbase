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
//! - [`encode`] writes lower case, [`encode_upper`] upper case.
//! - No `0x` prefix, no separators, no white space.
//! - Errors carry a code and, for a bad character, its byte position as
//!   the attribute `position`. They never carry the character or any
//!   other part of the input.
//! - Order of checks when decoding: the length first
//!   (`xbase.hex.odd_length`), then the room in the output buffer
//!   (`xbase.encoding.buffer_too_small`), then the first bad character,
//!   lowest position first (`xbase.hex.invalid_char`).
//! - [`Hex::decode_into`] sets the whole output buffer to zero on any
//!   error, so no half-decoded secret stays in it.
//!   [`Hex::encode_into`] does not touch a buffer that is too short.
//! - Lengths are computed with checked arithmetic
//!   (`xbase.encoding.too_long`), and memory that is refused is an error
//!   (`xbase.alloc.failed`), never a crash. Decoding allocates half the
//!   size of the text, once.
//!
//! # Constant time
//!
//! There is one implementation, and it is the careful one. A character
//! is mapped to its value, and a value to its character, by arithmetic
//! on ranges, with no table indexed by the data and no branch on the
//! data. The decoder does not stop at the first bad character: it folds
//! a "bad" flag over the whole text and looks at it once at the end.
//! Only then, on the failure path, a second plain pass finds the
//! position for the error. The length of the text, and whether it was
//! valid at all, are public and may change the timing.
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

use crate::error::{Error, ErrorKind, Result, codes};
use crate::util::alloc::vec_with_capacity;
use crate::util::alphabet::mask_in_range;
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

/// `0xFF` for `true`, `0x00` for `false`. Used on settings, not on data.
fn mask_of(flag: bool) -> u8 {
    if flag { 0xFF } else { 0x00 }
}

/// The error for a failed length computation.
fn too_long() -> Error {
    Error::new(
        ErrorKind::LimitExceeded,
        codes::ENCODING_TOO_LONG,
        "the encoded length does not fit the address space",
    )
}

/// The error for an output buffer that is too short.
fn buffer_too_small(needed: usize, got: usize) -> Error {
    Error::invalid_argument(
        codes::ENCODING_BUFFER_TOO_SMALL,
        "the output buffer is too short",
    )
    .with_attr("needed", needed)
    .with_attr("got", got)
}

/// The error for hex text with an odd number of characters.
fn odd_length() -> Error {
    Error::invalid_input(
        codes::HEX_ODD_LENGTH,
        "hex text must have an even number of characters",
    )
}

/// The error for a state the encoder cannot reach. The bytes are dropped
/// with the cause, so the error carries no data.
fn not_ascii() -> Error {
    internal("hex: the encoder wrote a byte that is not ASCII")
}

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

    /// Decodes `text`, of even length, into `out`, which must be exactly
    /// half as long. On an error `out` holds partial data: the caller
    /// sets it to zero.
    fn decode_exact(&self, text: &[u8], out: &mut [u8]) -> Result<()> {
        let mut bad = 0u8;
        for (pair, slot) in text.chunks_exact(2).zip(out.iter_mut()) {
            if let [high, low] = pair {
                let (high, bad_high) = self.value_of(*high);
                let (low, bad_low) = self.value_of(*low);
                bad |= bad_high | bad_low;
                *slot = high.wrapping_shl(4) | low;
            }
        }
        if bad != 0 {
            return Err(self.invalid_char(text));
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
        String::from_utf8(buf).map_err(|_| not_ascii())
    }

    /// Encodes into `out` and returns the written part as text.
    ///
    /// Nothing is allocated. A buffer that is too short is an error
    /// (`xbase.encoding.buffer_too_small`, with the attributes `needed`
    /// and `got`) and nothing is written. A longer buffer is fine: only
    /// its first part is written.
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
    /// let mut short = [0u8; 3];
    /// let error = hex::LOWER.encode_into(&[0xbe, 0xef], &mut short).unwrap_err();
    /// assert!(error.has_code("xbase.encoding.buffer_too_small"));
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn encode_into<'a>(&self, data: &[u8], out: &'a mut [u8]) -> Result<&'a str> {
        let len = encoded_len(data.len())?;
        let got = out.len();
        let Some(dst) = out.get_mut(..len) else {
            return Err(buffer_too_small(len, got));
        };
        self.encode_exact(data, dst);
        std::str::from_utf8(dst).map_err(|_| not_ascii())
    }

    /// Decodes hex text into bytes.
    ///
    /// The text is any bytes: a `&str`, a `String`, a `&[u8]`. Text that
    /// is not valid UTF-8 is a plain `xbase.hex.invalid_char`.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::hex;
    ///
    /// assert_eq!(hex::UPPER.decode("666F6F")?, b"foo");
    ///
    /// let error = hex::UPPER.decode("abc").unwrap_err();
    /// assert!(error.has_code("xbase.hex.odd_length"));
    ///
    /// let error = hex::UPPER.decode("666f").unwrap_err();
    /// assert!(error.has_code("xbase.hex.invalid_char"));
    /// assert_eq!(error.position(), Some(3));
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn decode(&self, text: impl AsRef<[u8]>) -> Result<Vec<u8>> {
        let text = text.as_ref();
        let len = decoded_len(text.len())?;
        let mut buf = vec_with_capacity(len)?;
        buf.resize(len, 0);
        if let Err(error) = self.decode_exact(text, &mut buf) {
            buf.fill(0);
            return Err(error);
        }
        Ok(buf)
    }

    /// Decodes into `out` and returns the written part.
    ///
    /// Nothing is allocated. On any error, a buffer that is too short
    /// too, the whole of `out` is set to zero.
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
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn decode_into<'a>(&self, text: &[u8], out: &'a mut [u8]) -> Result<&'a [u8]> {
        let got = out.len();
        let result = decoded_len(text.len()).and_then(|len| match out.get_mut(..len) {
            Some(dst) => self.decode_exact(text, dst).map(|()| len),
            None => Err(buffer_too_small(len, got)),
        });
        match result {
            Ok(len) => out
                .get(..len)
                .ok_or_else(|| internal("hex: the output buffer changed its length")),
            Err(error) => {
                out.fill(0);
                Err(error)
            }
        }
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
/// # Examples
///
/// ```
/// use xbase::hex;
///
/// let shown: hex::Display<'_> = hex::display(&[0xca, 0xfe]);
/// assert_eq!(format!("{shown}"), "cafe");
/// ```
#[derive(Debug, Clone, Copy)]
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
