// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Base32 text: RFC 4648 base32 and base32hex, and Crockford's alphabet.
//!
//! Not implemented yet: the encode and decode functions below are stubs
//! with their final signatures (package E2). The presets and the three
//! option methods are final.
//!
//! Rules that will hold:
//!
//! - Decoding is canonical: a preset accepts exactly the text its
//!   encoder writes. The one exception is [`CROCKFORD`], which reads as
//!   Crockford's text says (both cases, `I` and `L` as 1, `O` as 0), so
//!   two texts can give the same bytes there: compare decoded bytes,
//!   never text, or use [`CROCKFORD_STRICT`].
//! - Lenient reading is by name only: [`Base32::decode_padding`],
//!   [`Base32::ignore_case`] and [`Base32::ignore_whitespace`].
//! - Errors carry a code and, for a bad character, its byte position.
//!   They never carry the character.
#![allow(dead_code, unused_variables)] // SKELETON: remove when the module is written

use crate::error::Result;
use crate::util::stub;

pub use crate::padding::Padding;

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

/// The settings of a base32 codec. Start from one of the presets
/// [`STANDARD`], [`STANDARD_NO_PAD`], [`HEX`], [`HEX_NO_PAD`],
/// [`CROCKFORD`] or [`CROCKFORD_STRICT`].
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

/// `A-Z 2-7`, padded, upper case only.
pub const STANDARD: Base32 = Base32 {
    alphabet: Alphabet::Rfc4648,
    write_padding: true,
    decode_padding: Padding::Required,
    ignore_case: false,
    ignore_whitespace: false,
    read_look_alikes: false,
};

/// `A-Z 2-7`, no padding, upper case only.
pub const STANDARD_NO_PAD: Base32 = Base32 {
    alphabet: Alphabet::Rfc4648,
    write_padding: false,
    decode_padding: Padding::Forbidden,
    ignore_case: false,
    ignore_whitespace: false,
    read_look_alikes: false,
};

/// `0-9 A-V` ("base32hex"), padded, upper case only.
pub const HEX: Base32 = Base32 {
    alphabet: Alphabet::Hex,
    write_padding: true,
    decode_padding: Padding::Required,
    ignore_case: false,
    ignore_whitespace: false,
    read_look_alikes: false,
};

/// `0-9 A-V` ("base32hex"), no padding, upper case only.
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
pub const CROCKFORD: Base32 = Base32 {
    alphabet: Alphabet::Crockford,
    write_padding: false,
    decode_padding: Padding::Forbidden,
    ignore_case: true,
    ignore_whitespace: false,
    read_look_alikes: true,
};

/// Crockford's alphabet; no padding. Reads the 32 upper-case symbols
/// only.
pub const CROCKFORD_STRICT: Base32 = Base32 {
    alphabet: Alphabet::Crockford,
    write_padding: false,
    decode_padding: Padding::Forbidden,
    ignore_case: false,
    ignore_whitespace: false,
    read_look_alikes: false,
};

impl Base32 {
    /// Sets what the decoder does about `=` padding. Encoding does not
    /// change.
    #[must_use]
    pub const fn decode_padding(self, padding: Padding) -> Base32 {
        Base32 {
            alphabet: self.alphabet,
            write_padding: self.write_padding,
            decode_padding: padding,
            ignore_case: self.ignore_case,
            ignore_whitespace: self.ignore_whitespace,
            read_look_alikes: self.read_look_alikes,
        }
    }

    /// With `true`, the decoder reads lower-case letters as their
    /// upper-case forms. Encoding does not change.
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
    /// the text. Encoding does not change.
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
    /// Fails only when the length overflows or memory is refused.
    pub fn encode(&self, data: impl AsRef<[u8]>) -> Result<String> {
        stub()
    }

    /// Encodes into `out` and returns the written part as text.
    ///
    /// Nothing is allocated. A buffer that is too short is an error and
    /// nothing is written.
    pub fn encode_into<'a>(&self, data: &[u8], out: &'a mut [u8]) -> Result<&'a str> {
        stub()
    }

    /// The length of the text for `data_len` bytes. An error on overflow.
    pub fn encoded_len(&self, data_len: usize) -> Result<usize> {
        stub()
    }

    /// Decodes base32 text into bytes.
    pub fn decode(&self, text: impl AsRef<[u8]>) -> Result<Vec<u8>> {
        stub()
    }

    /// Decodes into `out` and returns the written part.
    ///
    /// Nothing is allocated. On any error the whole of `out` is set to
    /// zero.
    pub fn decode_into<'a>(&self, text: &[u8], out: &'a mut [u8]) -> Result<&'a [u8]> {
        stub()
    }

    /// Enough room for the bytes of any valid text of `text_len`
    /// characters. Never overflows.
    pub fn decoded_len_max(&self, text_len: usize) -> usize {
        // STUB
        text_len
    }
}

/// Encodes bytes with [`STANDARD`].
pub fn encode(data: impl AsRef<[u8]>) -> Result<String> {
    STANDARD.encode(data)
}

/// Decodes text with [`STANDARD`].
pub fn decode(text: impl AsRef<[u8]>) -> Result<Vec<u8>> {
    STANDARD.decode(text)
}
