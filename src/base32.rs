// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Base32 text: RFC 4648 base32 and base32hex, and Crockford's alphabet.
//!
//! **[`CROCKFORD`] reads more than one spelling.** It reads as
//! Crockford's text says, because that alphabet was made for people:
//! both cases, `I` and `L` as 1, and `O` as 0. Two different texts can
//! give the same bytes there. Compare decoded bytes, never text, or use
//! [`CROCKFORD_STRICT`], which reads the 32 upper-case symbols only. The
//! named options [`Base32::decode_padding`], [`Base32::ignore_case`] and
//! [`Base32::ignore_whitespace`] do the same to any preset.
//!
//! # Rules
//!
//! - Decoding is canonical: a preset accepts exactly the text its
//!   encoder writes. Only the characters of its own alphabet, in upper
//!   case, padding exactly as the preset says, zero in the unused bits
//!   of the last character (`"MZ======"` is an error, `"MY======"` is
//!   `f`), a length that an encoder can produce, and no white space. So
//!   no two texts decode to the same bytes, and text can be compared or
//!   signed as it is. The one exception is [`CROCKFORD`], as said above.
//! - Lenient reading is by name only, with the three options above.
//!   There is no option to accept non-zero trailing bits or a mixed
//!   alphabet. Hyphens and check symbols of Crockford's text are not
//!   supported, and `U` is always an error.
//! - Errors carry a code and, for a bad character, its byte position in
//!   the text as given (white space counted) as the attribute
//!   `position`. They never carry the character or any other part of the
//!   input.
//! - [`Base32::decode_into`] sets the whole output buffer to zero on
//!   every error, a buffer that is too small included, so no
//!   half-decoded secret stays in it. [`Base32::encode_into`] writes
//!   nothing into a buffer that is too small.
//! - Lengths are computed with checked arithmetic
//!   (`xbase.encoding.too_long`). A buffer whose size comes from the
//!   input is asked for in a way that can fail, and a refusal is the
//!   error `xbase.alloc.failed`. The error value itself and a few other
//!   small pieces of fixed size are allocated in the normal way; a
//!   program that cannot get even those is ended by the allocator, as
//!   any Rust program is. And where the system hands out more memory
//!   than it has, a request can be granted and the program be killed
//!   later. Decoding allocates once, and
//!   never more than five eighths of the size of the text.
//!
//! # Order of checks when decoding
//!
//! The first rule that the text breaks gives the error. "Characters"
//! below means the text without the white space that
//! [`Base32::ignore_whitespace`] skips. The `=` characters at the very
//! end of the text are the padding; everything before them is data.
//! With the Crockford alphabet and padding forbidden, as in both
//! Crockford presets, `=` is not padding at all: it is data, and so a
//! bad character like any other.
//!
//! 1. The characters. The first data character outside the alphabet,
//!    lowest position first, is `xbase.base32.invalid_char`. White space
//!    that is not skipped is such a character, and so is an `=` that has
//!    anything but `=` after it. So `"MZXW6YQ=\n"` is an `invalid_char`
//!    at position 8 with a strict preset, not an `invalid_length`.
//! 2. The length. A number of characters, padding counted, that is 1, 3
//!    or 6 more than a multiple of eight is
//!    `xbase.base32.invalid_length`.
//! 3. The padding: `xbase.base32.invalid_padding` when it is missing,
//!    too short, too long, or there at all with [`Padding::Forbidden`].
//! 4. The unused bits of the last data character:
//!    `xbase.base32.trailing_bits` when they are not zero.
//! 5. For [`Base32::decode_into`] only, and only for text that passed
//!    every rule above: the room in the output buffer,
//!    `xbase.encoding.buffer_too_small`. Bad text is always reported as
//!    bad text, whatever the size of the buffer is.
//!
//! # Errors
//!
//! | Code | When |
//! |---|---|
//! | `xbase.base32.invalid_char` | A character outside the alphabet, white space that is not skipped, or `=` before the end of the text. Attribute `position`: the byte position in the text as given. |
//! | `xbase.base32.invalid_length` | The text, counted with its `=` and without skipped white space, has a length modulo 8 of 1, 3 or 6. No base32 text has such a length. |
//! | `xbase.base32.invalid_padding` | Missing, incomplete, extra or forbidden `=` at the end. |
//! | `xbase.base32.trailing_bits` | The unused bits of the last character are not zero. |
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
//! lengths, the padding count, where white space sits when
//! [`Base32::ignore_whitespace`] is on, and whether the input was valid
//! at all.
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
//! use xbase::base32;
//!
//! assert_eq!(base32::encode("foobar")?, "MZXW6YTBOI======");
//! assert_eq!(base32::decode("MZXW6YTBOI======")?, b"foobar");
//! assert_eq!(base32::CROCKFORD.encode("foobar")?, "CSQPYRK1E8");
//!
//! // Strict by default:
//! assert!(base32::decode("MZ======").is_err()); // non-zero trailing bits
//! assert!(base32::decode("MY").is_err()); // missing padding
//! assert!(base32::decode("my======").is_err()); // lower case
//!
//! // Lenient by name:
//! let typed = base32::STANDARD.ignore_case(true).ignore_whitespace(true);
//! assert_eq!(typed.decode("mzxw 6ytb oi== ====")?, b"foobar");
//! # Ok::<(), xbase::Error>(())
//! ```

use crate::error::{Error, Result, codes};
use crate::util::alloc::string_with_capacity;
use crate::util::alphabet::mask_in_range;
use crate::util::codec::{
    decode_to_vec, encode_room, finish_decode_into, is_whitespace, too_long, written_text,
};
use crate::util::internal;

pub use crate::padding::Padding;

/// A run of symbols that follow each other both as characters and as
/// values: the characters `low..=high` stand for `base`, `base + 1`, ...
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Span {
    low: u8,
    high: u8,
    base: u8,
}

/// Shorthand for the tables below.
const fn span(low: u8, high: u8, base: u8) -> Span {
    Span { low, high, base }
}

/// `A-Z 2-7`.
const RFC4648_SPANS: &[Span] = &[span(b'A', b'Z', 0), span(b'2', b'7', 26)];

/// `0-9 A-V`.
const HEX_SPANS: &[Span] = &[span(b'0', b'9', 0), span(b'A', b'V', 10)];

/// `0-9 A-Z` without `I L O U`.
const CROCKFORD_SPANS: &[Span] = &[
    span(b'0', b'9', 0),
    span(b'A', b'H', 10),
    span(b'J', b'K', 18),
    span(b'M', b'N', 20),
    span(b'P', b'T', 22),
    span(b'V', b'Z', 27),
];

/// Crockford's reading of look-alikes: `I` and `L` as 1, `O` as 0. Only
/// the decoder uses these, and only when the codec says so.
const CROCKFORD_LOOK_ALIKES: &[Span] = &[
    span(b'I', b'I', 1),
    span(b'L', b'L', 1),
    span(b'O', b'O', 0),
];

/// Which 32 symbols a codec uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Alphabet {
    /// `A-Z 2-7`.
    Rfc4648,
    /// `0-9 A-V`.
    Hex,
    /// `0-9 A-Z` without `I L O U`.
    Crockford,
}

impl Alphabet {
    /// The 32 symbols as runs, in the order of their values.
    const fn spans(self) -> &'static [Span] {
        match self {
            Alphabet::Rfc4648 => RFC4648_SPANS,
            Alphabet::Hex => HEX_SPANS,
            Alphabet::Crockford => CROCKFORD_SPANS,
        }
    }
}

/// The settings of a base32 codec. Start from one of the presets
/// [`STANDARD`], [`STANDARD_NO_PAD`], [`HEX`], [`HEX_NO_PAD`],
/// [`CROCKFORD`] or [`CROCKFORD_STRICT`].
///
/// # Examples
///
/// ```
/// use xbase::base32::{self, Base32, Padding};
///
/// // A preset is a plain value: copy it, compare it, keep it in a const.
/// const TYPED_BY_HAND: Base32 = base32::STANDARD
///     .ignore_case(true)
///     .ignore_whitespace(true)
///     .decode_padding(Padding::Optional);
///
/// assert_eq!(TYPED_BY_HAND.decode("mzxw 6ytb oi")?, b"foobar");
/// assert_ne!(TYPED_BY_HAND, base32::STANDARD);
/// # Ok::<(), xbase::Error>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Base32 {
    alphabet: Alphabet,
    write_padding: bool,
    decode_padding: Padding,
    ignore_case: bool,
    ignore_whitespace: bool,
    /// Crockford only: read `I`, `L` as 1 and `O` as 0.
    read_look_alikes: bool,
}

/// `A-Z 2-7`, padded, upper case only. The base32 of RFC 4648.
///
/// The padding rule of the decoder can be changed with
/// [`Base32::decode_padding`]. With [`Padding::Forbidden`] this codec
/// then refuses the padded text it writes itself; with
/// [`Padding::Optional`] it reads both forms.
///
/// # Examples
///
/// ```
/// use xbase::base32::STANDARD;
///
/// assert_eq!(STANDARD.encode("fo")?, "MZXQ====");
/// assert_eq!(STANDARD.decode("MZXQ====")?, b"fo");
/// assert!(STANDARD.decode("MZXQ").is_err()); // padding is required
/// assert!(STANDARD.decode("mzxq====").is_err()); // upper case only
/// # Ok::<(), xbase::Error>(())
/// ```
pub const STANDARD: Base32 = Base32 {
    alphabet: Alphabet::Rfc4648,
    write_padding: true,
    decode_padding: Padding::Required,
    ignore_case: false,
    ignore_whitespace: false,
    read_look_alikes: false,
};

/// `A-Z 2-7`, no padding, upper case only.
///
/// The padding rule of the decoder can be changed with
/// [`Base32::decode_padding`]. With [`Padding::Required`] this codec
/// then refuses the unpadded text it writes itself; with
/// [`Padding::Optional`] it reads both forms.
///
/// # Examples
///
/// ```
/// use xbase::base32::STANDARD_NO_PAD;
///
/// assert_eq!(STANDARD_NO_PAD.encode("fo")?, "MZXQ");
/// assert_eq!(STANDARD_NO_PAD.decode("MZXQ")?, b"fo");
/// assert!(STANDARD_NO_PAD.decode("MZXQ====").is_err()); // padding is forbidden
/// # Ok::<(), xbase::Error>(())
/// ```
pub const STANDARD_NO_PAD: Base32 = Base32 {
    alphabet: Alphabet::Rfc4648,
    write_padding: false,
    decode_padding: Padding::Forbidden,
    ignore_case: false,
    ignore_whitespace: false,
    read_look_alikes: false,
};

/// `0-9 A-V` ("base32hex"), padded, upper case only. Text in this
/// alphabet sorts in the same order as the bytes.
///
/// The padding rule of the decoder can be changed with
/// [`Base32::decode_padding`]. With [`Padding::Forbidden`] this codec
/// then refuses the padded text it writes itself; with
/// [`Padding::Optional`] it reads both forms.
///
/// # Examples
///
/// ```
/// use xbase::base32::HEX;
///
/// assert_eq!(HEX.encode("fo")?, "CPNG====");
/// assert_eq!(HEX.decode("CPNG====")?, b"fo");
/// assert!(HEX.decode("MZXQ====").is_err()); // `Z` and `X` are not in this alphabet
/// # Ok::<(), xbase::Error>(())
/// ```
pub const HEX: Base32 = Base32 {
    alphabet: Alphabet::Hex,
    write_padding: true,
    decode_padding: Padding::Required,
    ignore_case: false,
    ignore_whitespace: false,
    read_look_alikes: false,
};

/// `0-9 A-V` ("base32hex"), no padding, upper case only.
///
/// The padding rule of the decoder can be changed with
/// [`Base32::decode_padding`]. With [`Padding::Required`] this codec
/// then refuses the unpadded text it writes itself; with
/// [`Padding::Optional`] it reads both forms.
///
/// # Examples
///
/// ```
/// use xbase::base32::HEX_NO_PAD;
///
/// assert_eq!(HEX_NO_PAD.encode("fo")?, "CPNG");
/// assert_eq!(HEX_NO_PAD.decode("CPNG")?, b"fo");
/// assert!(HEX_NO_PAD.decode("CPNG====").is_err()); // padding is forbidden
/// # Ok::<(), xbase::Error>(())
/// ```
pub const HEX_NO_PAD: Base32 = Base32 {
    alphabet: Alphabet::Hex,
    write_padding: false,
    decode_padding: Padding::Forbidden,
    ignore_case: false,
    ignore_whitespace: false,
    read_look_alikes: false,
};

/// Crockford's alphabet, `0-9 A-Z` without `I L O U`; no padding. Reads
/// both cases, `I` and `L` as 1, and `O` as 0.
///
/// Two different texts can give the same bytes with this preset. Compare
/// decoded bytes, never text, or use [`CROCKFORD_STRICT`]. Hyphens and
/// check symbols are not read, and `U` is always an error.
///
/// Crockford's base32 has no padding, and this preset never reads any:
/// `=` is a bad character wherever it stands, and
/// [`Base32::decode_padding`] has no effect on this preset.
///
/// # Examples
///
/// ```
/// use xbase::base32::CROCKFORD;
///
/// assert_eq!(CROCKFORD.encode("foobar")?, "CSQPYRK1E8");
/// assert_eq!(CROCKFORD.decode("CSQPYRK1E8")?, b"foobar");
/// // Typed by hand: lower case, and `l` where the text has `1`.
/// assert_eq!(CROCKFORD.decode("csqpyrkle8")?, b"foobar");
/// assert!(CROCKFORD.decode("CU").is_err()); // `U` is never a symbol
/// # Ok::<(), xbase::Error>(())
/// ```
pub const CROCKFORD: Base32 = Base32 {
    alphabet: Alphabet::Crockford,
    write_padding: false,
    decode_padding: Padding::Forbidden,
    ignore_case: true,
    ignore_whitespace: false,
    read_look_alikes: true,
};

/// Crockford's alphabet; no padding. Reads the 32 upper-case symbols
/// only, so each byte string has exactly one text.
///
/// Crockford's base32 has no padding, and this preset never reads any:
/// `=` is a bad character wherever it stands, and
/// [`Base32::decode_padding`] has no effect on this preset.
///
/// # Examples
///
/// ```
/// use xbase::base32::CROCKFORD_STRICT;
///
/// assert_eq!(CROCKFORD_STRICT.encode("foobar")?, "CSQPYRK1E8");
/// assert_eq!(CROCKFORD_STRICT.decode("CSQPYRK1E8")?, b"foobar");
/// assert!(CROCKFORD_STRICT.decode("csqpyrk1e8").is_err()); // lower case
/// assert!(CROCKFORD_STRICT.decode("CSQPYRKLE8").is_err()); // `L` for `1`
/// # Ok::<(), xbase::Error>(())
/// ```
pub const CROCKFORD_STRICT: Base32 = Base32 {
    alphabet: Alphabet::Crockford,
    write_padding: false,
    decode_padding: Padding::Forbidden,
    ignore_case: false,
    ignore_whitespace: false,
    read_look_alikes: false,
};

/// The public facts about a text, found before any other character is
/// looked at: lengths and the padding count.
#[derive(Debug, Clone, Copy)]
struct Layout {
    /// All characters: the text without skipped white space.
    length: usize,
    /// The `=` characters at the end, where they are read as padding.
    padding: usize,
    /// Characters that must be symbols: everything but skipped white
    /// space and the padding.
    symbols: usize,
    /// The bytes the symbols hold.
    needed: usize,
}

/// How many symbols hold a last group of 1 to 4 bytes; 8 for a full
/// group of 5.
const fn symbols_for(bytes: usize) -> usize {
    match bytes {
        1 => 2,
        2 => 4,
        3 => 5,
        4 => 7,
        _ => 8,
    }
}

/// How many bytes `symbols` symbols hold: 5 bits each, whole bytes only.
/// Cannot overflow: the result is never larger than `symbols`.
const fn bytes_for(symbols: usize) -> usize {
    let groups = symbols / 8;
    let rest = symbols % 8;
    groups
        .saturating_mul(5)
        .saturating_add(rest.saturating_mul(5) / 8)
}

/// The value of a symbol and a mask that says whether it is one: `0xFF`
/// for a symbol, `0x00` (and the value 0) for any other byte.
///
/// `fold` is `0x20` to read lower-case letters as upper case, else 0.
/// No branch and no table lookup depends on `byte`.
fn symbol_value(spans: &[Span], extra: &[Span], fold: u8, byte: u8) -> (u8, u8) {
    let lower = mask_in_range(byte, b'a', b'z');
    let character = byte ^ (lower & fold);
    let mut value = 0u8;
    let mut known = 0u8;
    for span in spans.iter().chain(extra) {
        let inside = mask_in_range(character, span.low, span.high);
        let offset = character.wrapping_sub(span.low);
        value |= inside & span.base.wrapping_add(offset);
        known |= inside;
    }
    (value, known)
}

/// The character for a value from 0 to 31. No branch and no table lookup
/// depends on `value`.
fn symbol_char(spans: &[Span], value: u8) -> u8 {
    let mut character = 0u8;
    for span in spans {
        let last = span.base.wrapping_add(span.high.wrapping_sub(span.low));
        let inside = mask_in_range(value, span.base, last);
        let offset = value.wrapping_sub(span.base);
        character |= inside & span.low.wrapping_add(offset);
    }
    character
}

/// The message of the error for a state the encoder cannot reach.
const NOT_ASCII: &str = "base32: the encoder wrote a byte that is not ASCII";

/// `xbase.base32.invalid_length`.
fn invalid_length() -> Error {
    Error::invalid_input(
        codes::BASE32_INVALID_LENGTH,
        "no base32 text has this length",
    )
}

/// `xbase.base32.invalid_char`, with the position and nothing else.
fn invalid_char(position: usize) -> Error {
    Error::invalid_input(
        codes::BASE32_INVALID_CHAR,
        "a character is not part of the base32 alphabet",
    )
    .with_attr("position", position)
}

/// `xbase.base32.invalid_padding`.
fn invalid_padding() -> Error {
    Error::invalid_input(
        codes::BASE32_INVALID_PADDING,
        "the base32 padding is missing, incomplete or not allowed",
    )
}

/// `xbase.base32.trailing_bits`.
fn trailing_bits() -> Error {
    Error::invalid_input(
        codes::BASE32_TRAILING_BITS,
        "the unused bits of the last base32 character are not zero",
    )
}

impl Base32 {
    /// Sets what the decoder does about `=` padding. Encoding does not
    /// change.
    ///
    /// With [`Padding::Optional`] a text may come with no padding or
    /// with all of it, never with a part. Two texts then give the same
    /// bytes, so compare decoded bytes, never text.
    ///
    /// **On the two Crockford presets this method changes nothing.**
    /// Crockford's base32 has no padding at all. With that alphabet the
    /// rule stays [`Padding::Forbidden`] whatever is asked for, and `=`
    /// stays a bad character (`xbase.base32.invalid_char`). (Until the
    /// edge-case audit, defect D7, a Crockford codec could be made to
    /// read `=` padding, and with `Required` it refused its own
    /// output.)
    ///
    /// **This can make a codec that refuses its own output.** Only the
    /// decoder changes, so the rule and the encoder can disagree:
    ///
    /// | Preset | `Required` | `Forbidden` | `Optional` |
    /// |---|---|---|---|
    /// | [`STANDARD`], [`HEX`] (write padding) | the preset itself | **refuses its own output** when the text has padding | reads its own output, and text without padding |
    /// | [`STANDARD_NO_PAD`], [`HEX_NO_PAD`] (write none) | **refuses its own output** when the text would need padding | the preset itself | reads its own output, and text with padding |
    /// | [`CROCKFORD`], [`CROCKFORD_STRICT`] (no padding exists) | the preset itself | the preset itself | the preset itself |
    ///
    /// "When the text has padding" is every length of data that is not a
    /// multiple of five. The two combinations in bold are of no use for
    /// a round trip: such a codec fails with
    /// `xbase.base32.invalid_padding` on text it wrote itself. They are
    /// allowed because they have one honest use, a decoder for text from
    /// elsewhere that is stricter than the encoder beside it. They are
    /// not a danger to data: the decoder refuses, it never reads
    /// wrongly. Use [`Padding::Optional`] when both forms must be read.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::base32::{STANDARD, Padding};
    ///
    /// let lenient = STANDARD.decode_padding(Padding::Optional);
    /// assert_eq!(lenient.decode("MY")?, b"f");
    /// assert_eq!(lenient.decode("MY======")?, b"f");
    /// assert!(lenient.decode("MY===").is_err()); // never a part of it
    /// assert_eq!(lenient.encode("f")?, "MY======"); // encoding is the same
    ///
    /// // A codec that refuses what it writes:
    /// let odd = STANDARD.decode_padding(Padding::Forbidden);
    /// let text = odd.encode("f")?;
    /// assert!(odd.decode(&text).unwrap_err().has_code("xbase.base32.invalid_padding"));
    ///
    /// // Crockford has no padding; the option does nothing there.
    /// use xbase::base32::CROCKFORD;
    /// assert_eq!(CROCKFORD.decode_padding(Padding::Optional), CROCKFORD);
    /// assert!(CROCKFORD.decode_padding(Padding::Optional).decode("M0======").is_err());
    /// # Ok::<(), xbase::Error>(())
    /// ```
    #[must_use]
    pub const fn decode_padding(self, padding: Padding) -> Base32 {
        let decode_padding = match self.alphabet {
            Alphabet::Crockford => Padding::Forbidden,
            _ => padding,
        };
        Base32 {
            alphabet: self.alphabet,
            write_padding: self.write_padding,
            decode_padding,
            ignore_case: self.ignore_case,
            ignore_whitespace: self.ignore_whitespace,
            read_look_alikes: self.read_look_alikes,
        }
    }

    /// With `true`, the decoder reads lower-case letters as their
    /// upper-case forms. Encoding does not change.
    ///
    /// Two texts then give the same bytes, so compare decoded bytes,
    /// never text. [`CROCKFORD`] has this on from the start.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::base32::STANDARD;
    ///
    /// assert!(STANDARD.decode("mzxw6===").is_err());
    /// let any_case = STANDARD.ignore_case(true);
    /// assert_eq!(any_case.decode("mzxw6===")?, b"foo");
    /// assert_eq!(any_case.decode("MzXw6===")?, b"foo");
    /// assert_eq!(any_case.encode("foo")?, "MZXW6==="); // still upper case
    /// # Ok::<(), xbase::Error>(())
    /// ```
    #[must_use]
    pub const fn ignore_case(self, yes: bool) -> Base32 {
        Base32 {
            alphabet: self.alphabet,
            write_padding: self.write_padding,
            decode_padding: self.decode_padding,
            ignore_case: yes,
            ignore_whitespace: self.ignore_whitespace,
            read_look_alikes: self.read_look_alikes,
        }
    }

    /// With `true`, the decoder skips space, tab, CR and LF anywhere in
    /// the text, also inside or before the padding. Encoding does not
    /// change.
    ///
    /// The length and padding rules apply to the text without the white
    /// space. No other character is skipped. Two texts then give the
    /// same bytes, so compare decoded bytes, never text.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::base32::STANDARD;
    ///
    /// assert!(STANDARD.decode("MZXW 6YTB\nOI======\n").is_err());
    /// let spaced = STANDARD.ignore_whitespace(true);
    /// assert_eq!(spaced.decode("MZXW 6YTB\nOI======\n")?, b"foobar");
    /// # Ok::<(), xbase::Error>(())
    /// ```
    #[must_use]
    pub const fn ignore_whitespace(self, yes: bool) -> Base32 {
        Base32 {
            alphabet: self.alphabet,
            write_padding: self.write_padding,
            decode_padding: self.decode_padding,
            ignore_case: self.ignore_case,
            ignore_whitespace: yes,
            read_look_alikes: self.read_look_alikes,
        }
    }

    /// Encodes bytes as base32 text.
    ///
    /// The text is ASCII, and [`Base32::decode`] of it gives the bytes
    /// back. Memory is asked for once, for exactly the text.
    ///
    /// # Errors
    ///
    /// `xbase.encoding.too_long` when the length of the text does not
    /// fit in `usize`, and `xbase.alloc.failed` when memory is refused.
    /// Nothing else.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::base32::{CROCKFORD, HEX, STANDARD, STANDARD_NO_PAD};
    ///
    /// assert_eq!(STANDARD.encode("foob")?, "MZXW6YQ=");
    /// assert_eq!(STANDARD_NO_PAD.encode("foob")?, "MZXW6YQ");
    /// assert_eq!(HEX.encode([0x66, 0x6f, 0x6f, 0x62])?, "CPNMUOG=");
    /// assert_eq!(CROCKFORD.encode(vec![0x66, 0x6f, 0x6f, 0x62])?, "CSQPYRG");
    /// assert_eq!(STANDARD.encode("")?, "");
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn encode(&self, data: impl AsRef<[u8]>) -> Result<String> {
        let data = data.as_ref();
        let len = self.encoded_len(data.len())?;
        let mut text = string_with_capacity(len)?;
        self.encode_with(data, |character| text.push(char::from(character)));
        Ok(text)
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
    /// use xbase::base32::CROCKFORD;
    ///
    /// let mut buf = [0u8; 16];
    /// let text: &str = CROCKFORD.encode_into(b"foobar", &mut buf)?;
    /// assert_eq!(text, "CSQPYRK1E8");
    ///
    /// let mut small = [0x2Eu8; 9];
    /// let error = CROCKFORD.encode_into(b"foobar", &mut small).unwrap_err();
    /// assert!(error.has_code("xbase.encoding.buffer_too_small"));
    /// assert_eq!(small, [0x2E; 9]);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn encode_into<'a>(&self, data: &[u8], out: &'a mut [u8]) -> Result<&'a str> {
        let room = encode_room(out, self.encoded_len(data.len())?)?;
        let mut slots = room.iter_mut();
        self.encode_with(data, |character| {
            if let Some(slot) = slots.next() {
                *slot = character;
            }
        });
        written_text(room, NOT_ASCII)
    }

    /// The length of the text for `data_len` bytes.
    ///
    /// # Errors
    ///
    /// `xbase.encoding.too_long` when the length does not fit in
    /// `usize`.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::base32::{STANDARD, STANDARD_NO_PAD};
    ///
    /// assert_eq!(STANDARD.encoded_len(0)?, 0);
    /// assert_eq!(STANDARD.encoded_len(1)?, 8);
    /// assert_eq!(STANDARD_NO_PAD.encoded_len(1)?, 2);
    /// assert_eq!(STANDARD.encoded_len(6)?, 16);
    /// assert_eq!(STANDARD_NO_PAD.encoded_len(6)?, 10);
    /// assert!(STANDARD.encoded_len(usize::MAX).is_err());
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn encoded_len(&self, data_len: usize) -> Result<usize> {
        let groups = data_len / 5;
        let rest = data_len % 5;
        let tail = if rest == 0 {
            0
        } else if self.write_padding {
            8
        } else {
            symbols_for(rest)
        };
        groups
            .checked_mul(8)
            .and_then(|len| len.checked_add(tail))
            .ok_or_else(too_long)
    }

    /// Decodes base32 text into bytes.
    ///
    /// The text is any bytes: a `&str`, a `String`, a `&[u8]`. Text that
    /// is not valid UTF-8 is a plain `xbase.base32.invalid_char`. The
    /// order of the checks is in the [module
    /// documentation](self#order-of-checks-when-decoding): a bad
    /// character is reported before a bad length.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::base32::{CROCKFORD, STANDARD};
    ///
    /// assert_eq!(STANDARD.decode("MZXW6YTB")?, b"fooba");
    /// assert_eq!(STANDARD.decode(b"MZXW6YTB")?, b"fooba");
    /// assert_eq!(CROCKFORD.decode(String::from("csqpyrk1"))?, b"fooba");
    ///
    /// let error = STANDARD.decode("MZXW6YT!").unwrap_err();
    /// assert!(error.has_code("xbase.base32.invalid_char"));
    /// assert_eq!(error.position(), Some(7));
    ///
    /// let error = STANDARD.decode("MZXW6YTBM").unwrap_err();
    /// assert!(error.has_code("xbase.base32.invalid_length"));
    ///
    /// let error = STANDARD.decode("MY").unwrap_err();
    /// assert!(error.has_code("xbase.base32.invalid_padding"));
    ///
    /// // `MZ` has bits that an encoder never sets: only `MY` gives `f`.
    /// let error = STANDARD.decode("MZ======").unwrap_err();
    /// assert!(error.has_code("xbase.base32.trailing_bits"));
    ///
    /// // A bad character comes before the length rule.
    /// let error = STANDARD.decode("MZXW6YTB\n").unwrap_err();
    /// assert!(error.has_code("xbase.base32.invalid_char"));
    /// assert_eq!(error.position(), Some(8));
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn decode(&self, text: impl AsRef<[u8]>) -> Result<Vec<u8>> {
        let text = text.as_ref();
        let layout = self.layout(text);
        // Text with a bad length or bad padding is refused whatever its
        // characters are, so no memory is asked for it. It is still
        // read, for the first rule of the order.
        let size = match self.layout_error(&layout) {
            None => layout.needed,
            Some(_) => 0,
        };
        decode_to_vec(size, |buf| self.decode_text(text, &layout, buf))
    }

    /// Decodes into `out` and returns the written part.
    ///
    /// Nothing is allocated. The buffer must hold the bytes of this
    /// text; [`Base32::decoded_len_max`] is always enough. A larger
    /// buffer is fine: only its first part is written. **On every error
    /// the whole of `out` is set to zero**, also when the error is a
    /// buffer that is too small (`xbase.encoding.buffer_too_small`, with
    /// the attributes `needed` and `got`). That error is given only for
    /// valid text; bad text is reported as bad text, whatever the size
    /// of the buffer is.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::base32::STANDARD;
    ///
    /// let mut buf = [0xAAu8; 8];
    /// let bytes: &[u8] = STANDARD.decode_into(b"MZXW6===", &mut buf)?;
    /// assert_eq!(bytes, b"foo");
    ///
    /// let mut buf = [0xAAu8; 8];
    /// assert!(STANDARD.decode_into(b"MZXW6==!", &mut buf).is_err());
    /// assert_eq!(buf, [0u8; 8]);
    ///
    /// let mut small = [0xAAu8; 2];
    /// let error = STANDARD.decode_into(b"MZXW6===", &mut small).unwrap_err();
    /// assert!(error.has_code("xbase.encoding.buffer_too_small"));
    /// assert_eq!(small, [0u8; 2]);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn decode_into<'a>(&self, text: &[u8], out: &'a mut [u8]) -> Result<&'a [u8]> {
        let layout = self.layout(text);
        let result = self.decode_text(text, &layout, out).map(|()| layout.needed);
        finish_decode_into(out, result)
    }

    /// Enough room for the bytes of any valid text of `text_len`
    /// characters. Never overflows.
    ///
    /// It is the exact size for text without padding and without white
    /// space, and more than needed otherwise.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::base32::STANDARD;
    ///
    /// assert_eq!(STANDARD.decoded_len_max(0), 0);
    /// assert_eq!(STANDARD.decoded_len_max(8), 5);
    /// assert_eq!(STANDARD.decoded_len_max(16), 10);
    ///
    /// let text = "MZXW6YTBOI======";
    /// let mut buf = vec![0u8; STANDARD.decoded_len_max(text.len())];
    /// assert_eq!(STANDARD.decode_into(text.as_bytes(), &mut buf)?, b"foobar");
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn decoded_len_max(&self, text_len: usize) -> usize {
        bytes_for(text_len)
    }

    /// Whether `=` at the end of a text is looked at as padding. With
    /// the Crockford alphabet and padding forbidden it is not: there `=`
    /// is a bad character like any other.
    fn reads_padding(&self) -> bool {
        !(self.alphabet == Alphabet::Crockford && self.decode_padding == Padding::Forbidden)
    }

    /// The extra symbols the decoder reads next to the alphabet.
    fn extra_spans(&self) -> &'static [Span] {
        if self.read_look_alikes {
            CROCKFORD_LOOK_ALIKES
        } else {
            &[]
        }
    }

    /// The bit that turns a lower-case letter into its upper-case form,
    /// or 0 when the decoder reads one case only.
    fn fold(&self) -> u8 {
        if self.ignore_case { 0x20 } else { 0 }
    }

    /// Whether the decoder skips this byte.
    fn skips(&self, byte: u8) -> bool {
        self.ignore_whitespace && is_whitespace(byte)
    }

    /// Writes the text for `data`, one character per call of `emit`:
    /// exactly `encoded_len(data.len())` calls.
    fn encode_with(&self, data: &[u8], mut emit: impl FnMut(u8)) {
        let spans = self.alphabet.spans();
        for group in data.chunks(5) {
            // The bytes of the group at the top of 64 bits, zeros below.
            let mut bits = 0u64;
            for byte in group.iter().copied().chain(std::iter::repeat(0)).take(8) {
                bits = bits.wrapping_shl(8) | u64::from(byte);
            }
            let symbols = symbols_for(group.len());
            for index in 0..8usize {
                let [top, ..] = bits.to_be_bytes();
                bits = bits.wrapping_shl(5);
                if index < symbols {
                    emit(symbol_char(spans, top.wrapping_shr(3)));
                } else if self.write_padding {
                    emit(b'=');
                }
            }
        }
    }

    /// Finds the public facts about `text`. Only white space and the
    /// `=` characters at the end are looked at, and no rule is applied.
    fn layout(&self, text: &[u8]) -> Layout {
        let length = if self.ignore_whitespace {
            text.iter().filter(|byte| !is_whitespace(**byte)).count()
        } else {
            text.len()
        };
        let mut padding = 0usize;
        if self.reads_padding() {
            padding = text
                .iter()
                .rev()
                .filter(|byte| !self.skips(**byte))
                .take_while(|byte| **byte == b'=')
                .count();
        }
        let symbols = length.saturating_sub(padding);
        Layout {
            length,
            padding,
            symbols,
            needed: bytes_for(symbols),
        }
    }

    /// The two rules that need only the public facts, in their order:
    /// the length, then the padding. `None` when both hold.
    fn layout_error(&self, layout: &Layout) -> Option<Error> {
        if matches!(layout.length % 8, 1 | 3 | 6) {
            return Some(invalid_length());
        }
        let rest = layout.symbols % 8;
        let padding_ok = if layout.padding == 0 {
            // With no `=`, the length rule has already left only the
            // lengths an encoder writes.
            rest == 0 || self.decode_padding != Padding::Required
        } else {
            self.decode_padding != Padding::Forbidden
                && matches!(rest, 2 | 4 | 5 | 7)
                && rest.checked_add(layout.padding) == Some(8)
        };
        if padding_ok {
            None
        } else {
            Some(invalid_padding())
        }
    }

    /// The rules for text, in their order: characters, the length, the
    /// padding, the unused bits. `out` gets the bytes for as long as it
    /// has room; a buffer that is too small is the business of the
    /// caller, after this. On an error `out` holds partial data: the
    /// caller sets it to zero.
    fn decode_text(&self, text: &[u8], layout: &Layout, out: &mut [u8]) -> Result<()> {
        let (unknown, unused) = self.decode_pass(text, layout.symbols, out);
        if unknown != 0 {
            return Err(match self.first_bad_char(text, layout.symbols) {
                Some(position) => invalid_char(position),
                None => internal("base32: the two passes of the decoder disagree"),
            });
        }
        if let Some(error) = self.layout_error(layout) {
            return Err(error);
        }
        if unused != 0 {
            return Err(trailing_bits());
        }
        Ok(())
    }

    /// Reads the first `symbols` symbols of `text`, however many there
    /// are, and writes their bytes into `out` for as long as `out` has
    /// room. No early exit, and no branch on a character. Returns two
    /// flags, each zero when all is well: a character was not a symbol;
    /// the unused bits of the last symbol were not zero. A last group of
    /// 1, 3 or 6 symbols, which no encoder writes, is read like any
    /// other; the length rule or the padding rule refuses such text.
    fn decode_pass(&self, text: &[u8], symbols: usize, out: &mut [u8]) -> (u8, u8) {
        let spans = self.alphabet.spans();
        let extra = self.extra_spans();
        let fold = self.fold();
        let mut slots = out.iter_mut();
        let mut bits = 0u64;
        let mut pending = 0usize;
        let mut unknown = 0u8;
        let characters = text.iter().filter(|byte| !self.skips(**byte)).take(symbols);
        for &byte in characters {
            let (value, known) = symbol_value(spans, extra, fold, byte);
            unknown |= !known;
            bits = bits.wrapping_shl(5) | u64::from(value);
            pending = pending.wrapping_add(1);
            if pending == 8 {
                let [_, _, _, group @ ..] = bits.to_be_bytes();
                // The bytes come first in the zip: it stops when they run
                // out, and takes no slot too many.
                for (byte, slot) in group.into_iter().zip(slots.by_ref()) {
                    *slot = byte;
                }
                bits = 0;
                pending = 0;
            }
        }
        // The last, short group: fill it up with zero symbols, write the
        // whole bytes, and gather the bits that are left over.
        let whole = bytes_for(pending);
        let mut unused = 0u8;
        if pending != 0 {
            while pending < 8 {
                bits = bits.wrapping_shl(5);
                pending = pending.wrapping_add(1);
            }
            let [_, _, _, group @ ..] = bits.to_be_bytes();
            for (index, byte) in group.into_iter().enumerate() {
                if index < whole {
                    if let Some(slot) = slots.next() {
                        *slot = byte;
                    }
                } else {
                    unused |= byte;
                }
            }
        }
        (unknown, unused)
    }

    /// The position in `text` of the first of its first `symbols`
    /// characters that is not a symbol. Plain code: it only runs for
    /// text that is already known to be bad.
    fn first_bad_char(&self, text: &[u8], symbols: usize) -> Option<usize> {
        let spans = self.alphabet.spans();
        let extra = self.extra_spans();
        let fold = self.fold();
        text.iter()
            .enumerate()
            .filter(|(_, byte)| !self.skips(**byte))
            .take(symbols)
            .find(|(_, byte)| symbol_value(spans, extra, fold, **byte).1 == 0)
            .map(|(position, _)| position)
    }
}

/// Encodes bytes with [`STANDARD`]: `A-Z 2-7`, padded.
///
/// # Errors
///
/// As [`Base32::encode`].
///
/// # Examples
///
/// ```
/// use xbase::base32;
///
/// assert_eq!(base32::encode("foobar")?, "MZXW6YTBOI======");
/// assert_eq!(base32::encode([0xffu8])?, "74======");
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn encode(data: impl AsRef<[u8]>) -> Result<String> {
    STANDARD.encode(data)
}

/// Decodes text with [`STANDARD`]: `A-Z 2-7`, upper case only, padding
/// required.
///
/// # Errors
///
/// As [`Base32::decode`].
///
/// # Examples
///
/// ```
/// use xbase::base32;
///
/// assert_eq!(base32::decode("MZXW6YTBOI======")?, b"foobar");
/// assert!(base32::decode("MZXW6YTBOI").is_err()); // padding is required
/// assert!(base32::decode("mzxw6ytboi======").is_err()); // upper case only
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn decode(text: impl AsRef<[u8]>) -> Result<Vec<u8>> {
    STANDARD.decode(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::alphabet::CROCKFORD as CROCKFORD_TABLE;

    const RFC4648_TABLE: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    const HEX_TABLE: &[u8; 32] = b"0123456789ABCDEFGHIJKLMNOPQRSTUV";

    fn tables() -> [(Alphabet, &'static [u8; 32]); 3] {
        [
            (Alphabet::Rfc4648, RFC4648_TABLE),
            (Alphabet::Hex, HEX_TABLE),
            (Alphabet::Crockford, CROCKFORD_TABLE),
        ]
    }

    #[test]
    fn symbol_char_matches_the_table_for_every_value() {
        for (alphabet, table) in tables() {
            for value in 0..32u8 {
                assert_eq!(
                    symbol_char(alphabet.spans(), value),
                    table[usize::from(value)],
                    "{alphabet:?} value {value}"
                );
            }
        }
    }

    #[test]
    fn symbol_value_matches_the_table_for_every_byte() {
        for (alphabet, table) in tables() {
            for fold in [0u8, 0x20] {
                for byte in 0..=255u8 {
                    let read = if fold == 0 {
                        byte
                    } else {
                        byte.to_ascii_uppercase()
                    };
                    let expected = table.iter().position(|&c| c == read).map(|n| n as u8);
                    let (value, known) = symbol_value(alphabet.spans(), &[], fold, byte);
                    match expected {
                        Some(want) => {
                            assert_eq!(
                                (value, known),
                                (want, 0xFF),
                                "{alphabet:?} byte {byte:#04x}"
                            );
                        }
                        None => {
                            assert_eq!((value, known), (0, 0), "{alphabet:?} byte {byte:#04x}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn look_alikes_match_the_plain_crockford_reader() {
        for byte in 0..=255u8 {
            let plain = crate::util::alphabet::crockford_value(byte, true);
            let (value, known) = symbol_value(CROCKFORD_SPANS, CROCKFORD_LOOK_ALIKES, 0x20, byte);
            match plain {
                Some(want) => assert_eq!((value, known), (want, 0xFF), "byte {byte:#04x}"),
                None => assert_eq!((value, known), (0, 0), "byte {byte:#04x}"),
            }
            // Upper case only: the lower-case forms are not read.
            let (_, known) = symbol_value(CROCKFORD_SPANS, CROCKFORD_LOOK_ALIKES, 0, byte);
            let upper_only = plain.is_some() && !byte.is_ascii_lowercase();
            assert_eq!(known == 0xFF, upper_only, "byte {byte:#04x}");
        }
    }

    #[test]
    fn bytes_for_is_five_bits_a_symbol() {
        for symbols in 0..1_000usize {
            assert_eq!(bytes_for(symbols), symbols * 5 / 8);
        }
        assert_eq!(bytes_for(usize::MAX), usize::MAX / 8 * 5 + 4);
    }

    #[test]
    fn symbols_for_matches_the_group_sizes() {
        for bytes in 1..=5usize {
            assert_eq!(symbols_for(bytes), (bytes * 8).div_ceil(5));
        }
    }
}
