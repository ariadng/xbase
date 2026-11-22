// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Base64 text, as in RFC 4648: the standard and the URL-safe alphabet,
//! with and without padding.
//!
//! **No preset reads more than one spelling.** Only the named options
//! [`Base64::decode_padding`] and [`Base64::ignore_whitespace`] do. With
//! one of them set, two texts can give the same bytes: compare decoded
//! bytes, never text.
//!
//! # Rules
//!
//! - Decoding is canonical: a preset accepts exactly the text its
//!   encoder writes. Only the characters of its own alphabet (`+/` and
//!   `-_` are never mixed), padding exactly as the preset says, zero in
//!   the unused bits of the last character (`"Zh=="` is an error,
//!   `"Zg=="` is `f`), and no white space. So no two texts decode to the
//!   same bytes, and text can be compared or signed as it is.
//! - Lenient reading is by name only, with the two options above. There
//!   is no option to accept non-zero trailing bits or a mixed alphabet.
//! - Errors carry a code and, for a bad character, its byte position in
//!   the text as given (white space counted) as the attribute
//!   `position`. They never carry the character or any other part of the
//!   input.
//! - [`Base64::decode_into`] sets the whole output buffer to zero on
//!   every error, a buffer that is too small included, so no
//!   half-decoded secret stays in it. [`Base64::encode_into`] writes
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
//!   never more than three quarters of the size of the text.
//!
//! # Order of checks when decoding
//!
//! The first rule that the text breaks gives the error. "Characters"
//! below means the text without the white space that
//! [`Base64::ignore_whitespace`] skips. The `=` characters at the very
//! end of the text are the padding; everything before them is data.
//!
//! 1. The characters. The first data character outside the alphabet,
//!    lowest position first, is `xbase.base64.invalid_char`. White space
//!    that is not skipped is such a character, and so is an `=` that has
//!    anything but `=` after it. So `"Zm9v\n"` is an `invalid_char` at
//!    position 4 with a strict preset, not an `invalid_length`.
//! 2. The length. A number of characters, padding counted, that is one
//!    more than a multiple of four is `xbase.base64.invalid_length`.
//! 3. The padding: `xbase.base64.invalid_padding` when it is missing,
//!    too short, too long, or there at all with [`Padding::Forbidden`].
//! 4. The unused bits of the last data character:
//!    `xbase.base64.trailing_bits` when they are not zero.
//! 5. For [`Base64::decode_into`] only, and only for text that passed
//!    every rule above: the room in the output buffer,
//!    `xbase.encoding.buffer_too_small`. Bad text is always reported as
//!    bad text, whatever the size of the buffer is.
//!
//! # Errors
//!
//! | Code | When |
//! |---|---|
//! | `xbase.base64.invalid_char` | A character outside the alphabet, white space that is not skipped, or `=` before the end of the text. Attribute `position`: the byte position in the text as given. |
//! | `xbase.base64.invalid_length` | The text, counted with its `=` and without skipped white space, has a length modulo 4 of 1. No base64 text has such a length. |
//! | `xbase.base64.invalid_padding` | Missing, incomplete, extra or forbidden `=` at the end. |
//! | `xbase.base64.trailing_bits` | The unused bits of the last character are not zero. |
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
//! [`Base64::ignore_whitespace`] is on, and whether the input was valid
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
//! use xbase::base64;
//!
//! assert_eq!(base64::encode("foobar")?, "Zm9vYmFy");
//! assert_eq!(base64::decode("Zm9vYg==")?, b"foob");
//! assert_eq!(base64::URL_SAFE_NO_PAD.encode([0xfb, 0xff, 0xfe])?, "-__-");
//!
//! // Strict by default:
//! assert!(base64::decode("Zh==").is_err()); // non-zero trailing bits
//! assert!(base64::decode("Zg").is_err()); // missing padding
//! assert!(base64::decode("Zm9v\r\n").is_err()); // white space
//!
//! // Lenient by name:
//! let body = base64::STANDARD.ignore_whitespace(true).decode("Zm9v\nYmFy\n")?;
//! assert_eq!(body, b"foobar");
//! # Ok::<(), xbase::Error>(())
//! ```

use crate::error::{Error, Result, codes};
use crate::util::alloc::vec_with_capacity;
use crate::util::alphabet::{mask_eq, mask_in_range};
use crate::util::codec::{
    decode_to_vec, encode_room, finish_decode_into, is_whitespace, too_long, written_text,
};
use crate::util::internal;

pub use crate::padding::Padding;

/// The settings of a base64 codec. Start from one of the presets
/// [`STANDARD`], [`STANDARD_NO_PAD`], [`URL_SAFE`] or
/// [`URL_SAFE_NO_PAD`].
///
/// # Examples
///
/// ```
/// use xbase::base64::{self, Base64, Padding};
///
/// let codec: Base64 = base64::URL_SAFE_NO_PAD;
/// assert_eq!(codec.encode([0xff])?, "_w");
///
/// // A codec for the body of a PEM file: line breaks are skipped.
/// const PEM_BODY: Base64 = base64::STANDARD.ignore_whitespace(true);
/// assert_eq!(PEM_BODY.decode("Zm9v\nYmFy\n")?, b"foobar");
/// assert_eq!(PEM_BODY.decode_padding(Padding::Required), PEM_BODY);
/// # Ok::<(), xbase::Error>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Base64 {
    url_safe: bool,
    write_padding: bool,
    decode_padding: Padding,
    ignore_whitespace: bool,
}

/// `A-Z a-z 0-9 + /`; padding is written and required.
///
/// The padding rule of the decoder can be changed with
/// [`Base64::decode_padding`]. With [`Padding::Forbidden`] this codec
/// then refuses the padded text it writes itself; with
/// [`Padding::Optional`] it reads both forms.
///
/// # Examples
///
/// ```
/// use xbase::base64;
///
/// assert_eq!(base64::STANDARD.encode([0xfb, 0xff])?, "+/8=");
/// assert_eq!(base64::STANDARD.decode("+/8=")?, [0xfb, 0xff]);
/// assert!(base64::STANDARD.decode("+/8").is_err());
/// assert!(base64::STANDARD.decode("-_8=").is_err());
/// # Ok::<(), xbase::Error>(())
/// ```
pub const STANDARD: Base64 = Base64 {
    url_safe: false,
    write_padding: true,
    decode_padding: Padding::Required,
    ignore_whitespace: false,
};

/// `A-Z a-z 0-9 + /`; padding is not written and is forbidden.
///
/// The padding rule of the decoder can be changed with
/// [`Base64::decode_padding`]. With [`Padding::Required`] this codec
/// then refuses the unpadded text it writes itself; with
/// [`Padding::Optional`] it reads both forms.
///
/// # Examples
///
/// ```
/// use xbase::base64;
///
/// assert_eq!(base64::STANDARD_NO_PAD.encode([0xfb, 0xff])?, "+/8");
/// assert_eq!(base64::STANDARD_NO_PAD.decode("+/8")?, [0xfb, 0xff]);
/// assert!(base64::STANDARD_NO_PAD.decode("+/8=").is_err());
/// # Ok::<(), xbase::Error>(())
/// ```
pub const STANDARD_NO_PAD: Base64 = Base64 {
    url_safe: false,
    write_padding: false,
    decode_padding: Padding::Forbidden,
    ignore_whitespace: false,
};

/// `A-Z a-z 0-9 - _`; padding is written and required.
///
/// The padding rule of the decoder can be changed with
/// [`Base64::decode_padding`]. With [`Padding::Forbidden`] this codec
/// then refuses the padded text it writes itself; with
/// [`Padding::Optional`] it reads both forms.
///
/// # Examples
///
/// ```
/// use xbase::base64;
///
/// assert_eq!(base64::URL_SAFE.encode([0xfb, 0xff])?, "-_8=");
/// assert_eq!(base64::URL_SAFE.decode("-_8=")?, [0xfb, 0xff]);
/// assert!(base64::URL_SAFE.decode("-_8").is_err());
/// assert!(base64::URL_SAFE.decode("+/8=").is_err());
/// # Ok::<(), xbase::Error>(())
/// ```
pub const URL_SAFE: Base64 = Base64 {
    url_safe: true,
    write_padding: true,
    decode_padding: Padding::Required,
    ignore_whitespace: false,
};

/// `A-Z a-z 0-9 - _`; padding is not written and is forbidden.
///
/// The padding rule of the decoder can be changed with
/// [`Base64::decode_padding`]. With [`Padding::Required`] this codec
/// then refuses the unpadded text it writes itself; with
/// [`Padding::Optional`] it reads both forms.
///
/// # Examples
///
/// ```
/// use xbase::base64;
///
/// assert_eq!(base64::URL_SAFE_NO_PAD.encode([0xfb, 0xff])?, "-_8");
/// assert_eq!(base64::URL_SAFE_NO_PAD.decode("-_8")?, [0xfb, 0xff]);
/// assert!(base64::URL_SAFE_NO_PAD.decode("-_8=").is_err());
/// # Ok::<(), xbase::Error>(())
/// ```
pub const URL_SAFE_NO_PAD: Base64 = Base64 {
    url_safe: true,
    write_padding: false,
    decode_padding: Padding::Forbidden,
    ignore_whitespace: false,
};

/// The public facts about a text, found before any character is decoded:
/// lengths and the padding count.
struct Shape {
    /// All characters: the text without skipped white space.
    chars: usize,
    /// Data characters: the text without skipped white space and without
    /// the `=` characters at its end.
    data_chars: usize,
    /// The `=` characters at the end.
    padding: usize,
    /// The bytes the data characters hold.
    decoded_len: usize,
}

/// The bytes held by `chars` data characters. Never overflows.
fn bytes_of_chars(chars: usize) -> usize {
    let tail = match chars % 4 {
        2 => 1,
        3 => 2,
        _ => 0,
    };
    (chars / 4).saturating_mul(3).saturating_add(tail)
}

/// The message of the error for a state the encoder cannot reach.
const NOT_ASCII: &str = "base64: the encoder wrote a byte that is not ASCII";

/// Writes one byte to the next free place of the output. Gives `false`
/// when there is none.
fn put<'a>(slots: &mut impl Iterator<Item = &'a mut u8>, byte: u8) -> bool {
    match slots.next() {
        Some(slot) => {
            *slot = byte;
            true
        }
        None => false,
    }
}

impl Base64 {
    /// Sets what the decoder does about `=` padding. Encoding does not
    /// change.
    ///
    /// With [`Padding::Optional`] the decoder takes either no padding or
    /// complete and correct padding, never a part of it. Two texts then
    /// decode to the same bytes: compare decoded bytes, never text.
    ///
    /// **This can make a codec that refuses its own output.** Only the
    /// decoder changes, so the rule and the encoder can disagree:
    ///
    /// | Preset | `Required` | `Forbidden` | `Optional` |
    /// |---|---|---|---|
    /// | [`STANDARD`], [`URL_SAFE`] (write padding) | the preset itself | **refuses its own output** when the text has padding | reads its own output, and text without padding |
    /// | [`STANDARD_NO_PAD`], [`URL_SAFE_NO_PAD`] (write none) | **refuses its own output** when the text would need padding | the preset itself | reads its own output, and text with padding |
    ///
    /// "When the text has padding" is every length of data that is not a
    /// multiple of three. The two combinations in bold are of no use for
    /// a round trip: such a codec fails with
    /// `xbase.base64.invalid_padding` on text it wrote itself. They are
    /// allowed because they have one honest use, a decoder for text from
    /// elsewhere that is stricter than the encoder beside it. They are
    /// not a danger to data: the decoder refuses, it never reads
    /// wrongly. Use [`Padding::Optional`] when both forms must be read.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::base64::{self, Padding};
    ///
    /// let lenient = base64::STANDARD.decode_padding(Padding::Optional);
    /// assert_eq!(lenient.decode("Zg==")?, b"f");
    /// assert_eq!(lenient.decode("Zg")?, b"f");
    /// assert!(lenient.decode("Zg=").is_err());
    ///
    /// // Encoding is as before.
    /// assert_eq!(lenient.encode("f")?, "Zg==");
    ///
    /// // A codec that refuses what it writes:
    /// let odd = base64::STANDARD_NO_PAD.decode_padding(Padding::Required);
    /// let text = odd.encode("f")?;
    /// assert_eq!(text, "Zg");
    /// assert!(odd.decode(&text).unwrap_err().has_code("xbase.base64.invalid_padding"));
    /// # Ok::<(), xbase::Error>(())
    /// ```
    #[must_use]
    pub const fn decode_padding(self, padding: Padding) -> Base64 {
        Base64 {
            url_safe: self.url_safe,
            write_padding: self.write_padding,
            decode_padding: padding,
            ignore_whitespace: self.ignore_whitespace,
        }
    }

    /// With `true`, the decoder skips space, tab, CR and LF anywhere in
    /// the text, also inside or before the padding. Encoding does not
    /// change.
    ///
    /// Nothing else is skipped: a vertical tab, a form feed or a
    /// no-break space is still an error. The length and padding rules
    /// apply to the text that is left. Many texts then decode to the
    /// same bytes: compare decoded bytes, never text.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::base64;
    ///
    /// let lenient = base64::STANDARD.ignore_whitespace(true);
    /// assert_eq!(lenient.decode("Zm9v\r\nYmFy\r\n")?, b"foobar");
    /// assert_eq!(lenient.decode("Zg =\n=")?, b"f");
    /// assert_eq!(lenient.decode(" \t\r\n")?, b"");
    /// assert!(lenient.decode("Zm9v\x0b").is_err());
    /// # Ok::<(), xbase::Error>(())
    /// ```
    #[must_use]
    pub const fn ignore_whitespace(self, yes: bool) -> Base64 {
        Base64 {
            url_safe: self.url_safe,
            write_padding: self.write_padding,
            decode_padding: self.decode_padding,
            ignore_whitespace: yes,
        }
    }

    /// The characters for the values 62 and 63.
    fn last_symbols(&self) -> (u8, u8) {
        if self.url_safe {
            (b'-', b'_')
        } else {
            (b'+', b'/')
        }
    }

    /// The character of a value 0 to 63. No branch and no table lookup
    /// on the value.
    fn symbol_of(&self, value: u8) -> u8 {
        let (symbol_62, symbol_63) = self.last_symbols();
        let upper = mask_in_range(value, 0, 25);
        let lower = mask_in_range(value, 26, 51);
        let digit = mask_in_range(value, 52, 61);
        // 'A' is 65; 'a' is 97, 26 values later; '0' is 48, 52 later.
        (upper & value.wrapping_add(65))
            | (lower & value.wrapping_add(71))
            | (digit & value.wrapping_sub(4))
            | (mask_eq(value, 62) & symbol_62)
            | (mask_eq(value, 63) & symbol_63)
    }

    /// The value (0 to 63) of a character, and `0xFF` when the character
    /// is not in the alphabet (the value is then 0). No branch and no
    /// table lookup on the character.
    fn value_of(&self, c: u8) -> (u8, u8) {
        let (symbol_62, symbol_63) = self.last_symbols();
        let upper = mask_in_range(c, b'A', b'Z');
        let lower = mask_in_range(c, b'a', b'z');
        let digit = mask_in_range(c, b'0', b'9');
        let is_62 = mask_eq(c, symbol_62);
        let is_63 = mask_eq(c, symbol_63);
        let value = (upper & c.wrapping_sub(65))
            | (lower & c.wrapping_sub(71))
            | (digit & c.wrapping_add(4))
            | (is_62 & 62)
            | (is_63 & 63);
        (value, !(upper | lower | digit | is_62 | is_63))
    }

    /// The plain form of the same rule, for the failure path only.
    fn reads(&self, c: u8) -> bool {
        let (symbol_62, symbol_63) = self.last_symbols();
        c.is_ascii_alphanumeric() || c == symbol_62 || c == symbol_63
    }

    /// True for a character the decoder steps over.
    fn skips(&self, c: u8) -> bool {
        self.ignore_whitespace && is_whitespace(c)
    }

    /// Finds the public facts about `text`. Only white space and the
    /// `=` characters at the end are looked at, and no rule is applied.
    fn shape(&self, text: &[u8]) -> Shape {
        let chars = if self.ignore_whitespace {
            text.iter().filter(|&&c| !is_whitespace(c)).count()
        } else {
            text.len()
        };
        let padding = text
            .iter()
            .rev()
            .filter(|&&c| !self.skips(c))
            .take_while(|&&c| c == b'=')
            .count();
        let data_chars = chars.saturating_sub(padding);
        Shape {
            chars,
            data_chars,
            padding,
            decoded_len: bytes_of_chars(data_chars),
        }
    }

    /// The two rules that need only the public facts, in their order:
    /// the length, then the padding. `None` when both hold.
    fn shape_error(&self, shape: &Shape) -> Option<Error> {
        if shape.chars % 4 == 1 {
            return Some(Error::invalid_input(
                codes::BASE64_INVALID_LENGTH,
                "base64 text cannot be one character longer than a multiple of four",
            ));
        }
        self.padding_error(shape)
    }

    /// The padding rule. `None` when the padding is right.
    fn padding_error(&self, shape: &Shape) -> Option<Error> {
        let complete = match shape.data_chars % 4 {
            0 => shape.padding == 0,
            2 => shape.padding == 2,
            3 => shape.padding == 1,
            _ => false,
        };
        let message = match self.decode_padding {
            Padding::Required if complete => return None,
            Padding::Forbidden if shape.padding == 0 => return None,
            Padding::Optional if complete || shape.padding == 0 => return None,
            Padding::Forbidden => "padding is not allowed by this base64 codec",
            Padding::Required | Padding::Optional if shape.padding == 0 => {
                "base64 padding is missing"
            }
            Padding::Required | Padding::Optional => "base64 padding of the wrong length",
        };
        Some(Error::invalid_input(codes::BASE64_INVALID_PADDING, message))
    }

    /// The error for the first data character outside the alphabet.
    fn invalid_char(&self, text: &[u8], shape: &Shape) -> Error {
        let found = text
            .iter()
            .enumerate()
            .filter(|&(_, &c)| !self.skips(c))
            .take(shape.data_chars)
            .find(|&(_, &c)| !self.reads(c));
        match found {
            Some((position, _)) => Error::invalid_input(
                codes::BASE64_INVALID_CHAR,
                "a character that is not in the alphabet of this base64 codec",
            )
            .with_attr("position", position),
            None => internal("base64: the two passes of the decoder disagree"),
        }
    }

    /// Writes the text for `data` to `out`, which must be exactly as
    /// long as [`Base64::encoded_len`] says.
    fn encode_exact(&self, data: &[u8], out: &mut [u8]) -> Result<()> {
        let mut slots = out.iter_mut();
        let mut fits = true;
        for chunk in data.chunks(3) {
            // The shape of the chunk is a matter of length, not of data.
            match *chunk {
                [a, b, c] => {
                    fits &= put(&mut slots, self.symbol_of(a.wrapping_shr(2)));
                    fits &= put(
                        &mut slots,
                        self.symbol_of((a & 0x03).wrapping_shl(4) | b.wrapping_shr(4)),
                    );
                    fits &= put(
                        &mut slots,
                        self.symbol_of((b & 0x0F).wrapping_shl(2) | c.wrapping_shr(6)),
                    );
                    fits &= put(&mut slots, self.symbol_of(c & 0x3F));
                }
                [a, b] => {
                    fits &= put(&mut slots, self.symbol_of(a.wrapping_shr(2)));
                    fits &= put(
                        &mut slots,
                        self.symbol_of((a & 0x03).wrapping_shl(4) | b.wrapping_shr(4)),
                    );
                    fits &= put(&mut slots, self.symbol_of((b & 0x0F).wrapping_shl(2)));
                    if self.write_padding {
                        fits &= put(&mut slots, b'=');
                    }
                }
                [a] => {
                    fits &= put(&mut slots, self.symbol_of(a.wrapping_shr(2)));
                    fits &= put(&mut slots, self.symbol_of((a & 0x03).wrapping_shl(4)));
                    if self.write_padding {
                        fits &= put(&mut slots, b'=');
                        fits &= put(&mut slots, b'=');
                    }
                }
                _ => {}
            }
        }
        if !fits || slots.next().is_some() {
            return Err(internal("base64: the encoded length was computed wrongly"));
        }
        Ok(())
    }

    /// Reads the data characters of `text`, however many there are, and
    /// writes their bytes into `out` for as long as `out` has room. No
    /// early exit, and no branch on a character. Returns two flags, each
    /// zero when all is well: a character was outside the alphabet; the
    /// unused bits of the last character were not zero.
    fn decode_pass(&self, text: &[u8], shape: &Shape, out: &mut [u8]) -> (u8, u8) {
        let mut slots = out.iter_mut();
        let mut bad = 0u8;
        // Up to four values of six bits each, the first one highest.
        let mut group = 0u32;
        let mut in_group = 0u32;
        let data = text
            .iter()
            .filter(|&&c| !self.skips(c))
            .take(shape.data_chars);
        for &c in data {
            let (value, invalid) = self.value_of(c);
            bad |= invalid;
            group = group.wrapping_shl(6) | u32::from(value);
            in_group = in_group.wrapping_add(1);
            if in_group == 4 {
                let [_, first, second, third] = group.to_be_bytes();
                put(&mut slots, first);
                put(&mut slots, second);
                put(&mut slots, third);
                group = 0;
                in_group = 0;
            }
        }
        // The last, short group: move it to the top of the 24 bits. What
        // is not written out must be zero.
        let empty_places = 4u32.wrapping_sub(in_group) % 4;
        let [_, first, second, third] = group
            .wrapping_shl(empty_places.wrapping_mul(6))
            .to_be_bytes();
        let unused = match in_group {
            2 => {
                put(&mut slots, first);
                second | third
            }
            3 => {
                put(&mut slots, first);
                put(&mut slots, second);
                third
            }
            // 0: nothing is left. 1: such text has no bytes for its last
            // character, and the length rule or the padding rule refuses
            // it.
            _ => 0,
        };
        (bad, unused)
    }

    /// The rules for text, in their order: characters, the length, the
    /// padding, the unused bits. `out` gets the bytes for as long as it
    /// has room; a buffer that is too small is the business of the
    /// caller, after this. On an error `out` holds partial data: the
    /// caller sets it to zero.
    fn decode_text(&self, text: &[u8], shape: &Shape, out: &mut [u8]) -> Result<()> {
        let (bad, unused) = self.decode_pass(text, shape, out);
        if bad != 0 {
            return Err(self.invalid_char(text, shape));
        }
        if let Some(error) = self.shape_error(shape) {
            return Err(error);
        }
        if unused != 0 {
            return Err(Error::invalid_input(
                codes::BASE64_TRAILING_BITS,
                "the unused bits of the last base64 character are not zero",
            ));
        }
        Ok(())
    }

    /// Encodes bytes as base64 text.
    ///
    /// Fails only when the length overflows (`xbase.encoding.too_long`)
    /// or memory is refused (`xbase.alloc.failed`).
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::base64;
    ///
    /// assert_eq!(base64::STANDARD.encode("fo")?, "Zm8=");
    /// assert_eq!(base64::STANDARD_NO_PAD.encode("fo")?, "Zm8");
    /// assert_eq!(base64::URL_SAFE.encode([0xff, 0xff])?, "__8=");
    /// assert_eq!(base64::STANDARD.encode(b"")?, "");
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn encode(&self, data: impl AsRef<[u8]>) -> Result<String> {
        let data = data.as_ref();
        let len = self.encoded_len(data.len())?;
        let mut buf = vec_with_capacity(len)?;
        buf.resize(len, 0);
        self.encode_exact(data, &mut buf)?;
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
    /// use xbase::base64;
    ///
    /// let mut buf = [0u8; 16];
    /// let text = base64::STANDARD.encode_into(b"foob", &mut buf)?;
    /// assert_eq!(text, "Zm9vYg==");
    ///
    /// let mut small = [0x2Eu8; 7];
    /// let error = base64::STANDARD.encode_into(b"foob", &mut small).unwrap_err();
    /// assert!(error.has_code("xbase.encoding.buffer_too_small"));
    /// assert_eq!(small, [0x2E; 7]);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn encode_into<'a>(&self, data: &[u8], out: &'a mut [u8]) -> Result<&'a str> {
        let room = encode_room(out, self.encoded_len(data.len())?)?;
        self.encode_exact(data, room)?;
        written_text(room, NOT_ASCII)
    }

    /// The length of the text for `data_len` bytes. An error
    /// (`xbase.encoding.too_long`) on overflow.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::base64;
    ///
    /// assert_eq!(base64::STANDARD.encoded_len(4)?, 8);
    /// assert_eq!(base64::STANDARD_NO_PAD.encoded_len(4)?, 6);
    /// assert_eq!(base64::STANDARD.encoded_len(0)?, 0);
    /// assert!(base64::STANDARD.encoded_len(usize::MAX).is_err());
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn encoded_len(&self, data_len: usize) -> Result<usize> {
        let blocks = data_len / 3;
        let rest = data_len % 3;
        let len = if self.write_padding {
            blocks
                .checked_add(usize::from(rest != 0))
                .and_then(|blocks| blocks.checked_mul(4))
        } else {
            let tail = match rest {
                0 => 0,
                1 => 2,
                _ => 3,
            };
            blocks.checked_mul(4).and_then(|len| len.checked_add(tail))
        };
        len.ok_or_else(too_long)
    }

    /// Decodes base64 text into bytes.
    ///
    /// The text is any bytes: a `&str`, a `String`, a `&[u8]`. Text that
    /// is not valid UTF-8 is a plain `xbase.base64.invalid_char`. The
    /// order of the checks is in the [module
    /// documentation](self#order-of-checks-when-decoding): a bad
    /// character is reported before a bad length.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::base64;
    ///
    /// assert_eq!(base64::STANDARD.decode("Zm9vYmE=")?, b"fooba");
    /// assert_eq!(base64::URL_SAFE_NO_PAD.decode("-__-")?, [0xfb, 0xff, 0xfe]);
    ///
    /// let error = base64::STANDARD.decode("Zm9v*mE=").unwrap_err();
    /// assert!(error.has_code("xbase.base64.invalid_char"));
    /// assert_eq!(error.position(), Some(4));
    ///
    /// let error = base64::STANDARD.decode("Zm9vYmE").unwrap_err();
    /// assert!(error.has_code("xbase.base64.invalid_padding"));
    ///
    /// let error = base64::STANDARD.decode("Zm9vYmF=").unwrap_err();
    /// assert!(error.has_code("xbase.base64.trailing_bits"));
    ///
    /// let error = base64::STANDARD.decode("Zm9vY").unwrap_err();
    /// assert!(error.has_code("xbase.base64.invalid_length"));
    ///
    /// // A bad character comes before the length rule.
    /// let error = base64::STANDARD.decode("Zm9v\n").unwrap_err();
    /// assert!(error.has_code("xbase.base64.invalid_char"));
    /// assert_eq!(error.position(), Some(4));
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn decode(&self, text: impl AsRef<[u8]>) -> Result<Vec<u8>> {
        let text = text.as_ref();
        let shape = self.shape(text);
        // Text with a bad length or bad padding is refused whatever its
        // characters are, so no memory is asked for it. It is still
        // read, for the first rule of the order.
        let size = match self.shape_error(&shape) {
            None => shape.decoded_len,
            Some(_) => 0,
        };
        decode_to_vec(size, |buf| self.decode_text(text, &shape, buf))
    }

    /// Decodes into `out` and returns the written part.
    ///
    /// Nothing is allocated. The buffer must hold the bytes of this
    /// text; [`Base64::decoded_len_max`] is always enough. A larger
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
    /// use xbase::base64;
    ///
    /// let mut buf = [0xAAu8; 6];
    /// assert_eq!(base64::STANDARD.decode_into(b"Zm9vYg==", &mut buf)?, b"foob");
    ///
    /// let mut buf = [0xAAu8; 6];
    /// assert!(base64::STANDARD.decode_into(b"Zm9vYh==", &mut buf).is_err());
    /// assert_eq!(buf, [0; 6]);
    ///
    /// let mut small = [0xAAu8; 3];
    /// let error = base64::STANDARD.decode_into(b"Zm9vYg==", &mut small).unwrap_err();
    /// assert!(error.has_code("xbase.encoding.buffer_too_small"));
    /// assert_eq!(small, [0; 3]);
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn decode_into<'a>(&self, text: &[u8], out: &'a mut [u8]) -> Result<&'a [u8]> {
        let shape = self.shape(text);
        let result = self
            .decode_text(text, &shape, out)
            .map(|()| shape.decoded_len);
        finish_decode_into(out, result)
    }

    /// Enough room for the bytes of any valid text of `text_len`
    /// characters. Never overflows.
    ///
    /// The real size can be up to two bytes less with padding, and less
    /// again with white space.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::base64;
    ///
    /// assert_eq!(base64::STANDARD.decoded_len_max(8), 6);
    /// assert_eq!(base64::STANDARD_NO_PAD.decoded_len_max(6), 4);
    /// assert_eq!(base64::STANDARD.decoded_len_max(0), 0);
    ///
    /// let text = b"Zm9vYg==";
    /// let mut buf = vec![0u8; base64::STANDARD.decoded_len_max(text.len())];
    /// assert_eq!(base64::STANDARD.decode_into(text, &mut buf)?, b"foob");
    /// # Ok::<(), xbase::Error>(())
    /// ```
    pub fn decoded_len_max(&self, text_len: usize) -> usize {
        bytes_of_chars(text_len)
    }
}

/// Encodes bytes with [`STANDARD`].
///
/// # Examples
///
/// ```
/// assert_eq!(xbase::base64::encode("foobar")?, "Zm9vYmFy");
/// assert_eq!(xbase::base64::encode([0xffu8])?, "/w==");
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn encode(data: impl AsRef<[u8]>) -> Result<String> {
    STANDARD.encode(data)
}

/// Decodes text with [`STANDARD`]: canonical text only.
///
/// # Examples
///
/// ```
/// use xbase::base64;
///
/// assert_eq!(base64::decode("Zm9vYmFy")?, b"foobar");
/// assert_eq!(base64::decode("")?, b"");
/// assert!(base64::decode("Zh==").is_err());
/// assert!(base64::decode("Zm9v\n").is_err());
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn decode(text: impl AsRef<[u8]>) -> Result<Vec<u8>> {
    STANDARD.decode(text)
}
