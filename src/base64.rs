// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Base64 text, as in RFC 4648: the standard and the URL-safe alphabet,
//! with and without padding.
//!
//! Not implemented yet: the encode and decode functions below are stubs
//! with their final signatures (package E1). The presets and the two
//! option methods are final.
//!
//! Rules that will hold:
//!
//! - Decoding is canonical: a preset accepts exactly the text its
//!   encoder writes. Only the alphabet, exact padding, zero trailing
//!   bits, no white space.
//! - Lenient reading is by name only: [`Base64::decode_padding`] and
//!   [`Base64::ignore_whitespace`].
//! - Errors carry a code and, for a bad character, its byte position.
//!   They never carry the character.
#![allow(dead_code, unused_variables)] // SKELETON: remove when the module is written

use crate::error::Result;
use crate::util::stub;

pub use crate::padding::Padding;

/// The settings of a base64 codec. Start from one of the presets
/// [`STANDARD`], [`STANDARD_NO_PAD`], [`URL_SAFE`] or
/// [`URL_SAFE_NO_PAD`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Base64 {
    url_safe: bool,
    write_padding: bool,
    decode_padding: Padding,
    ignore_whitespace: bool,
}

/// `A-Z a-z 0-9 + /`; padding is written and required.
pub const STANDARD: Base64 = Base64 {
    url_safe: false,
    write_padding: true,
    decode_padding: Padding::Required,
    ignore_whitespace: false,
};

/// `A-Z a-z 0-9 + /`; padding is not written and is forbidden.
pub const STANDARD_NO_PAD: Base64 = Base64 {
    url_safe: false,
    write_padding: false,
    decode_padding: Padding::Forbidden,
    ignore_whitespace: false,
};

/// `A-Z a-z 0-9 - _`; padding is written and required.
pub const URL_SAFE: Base64 = Base64 {
    url_safe: true,
    write_padding: true,
    decode_padding: Padding::Required,
    ignore_whitespace: false,
};

/// `A-Z a-z 0-9 - _`; padding is not written and is forbidden.
pub const URL_SAFE_NO_PAD: Base64 = Base64 {
    url_safe: true,
    write_padding: false,
    decode_padding: Padding::Forbidden,
    ignore_whitespace: false,
};

impl Base64 {
    /// Sets what the decoder does about `=` padding. Encoding does not
    /// change.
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
    /// the text. Encoding does not change.
    #[must_use]
    pub const fn ignore_whitespace(self, yes: bool) -> Base64 {
        Base64 {
            url_safe: self.url_safe,
            write_padding: self.write_padding,
            decode_padding: self.decode_padding,
            ignore_whitespace: yes,
        }
    }

    /// Encodes bytes as base64 text.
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

    /// Decodes base64 text into bytes.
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
