// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Hex (base16) text, as in RFC 4648.
//!
//! Not implemented yet: the functions below are stubs with their final
//! signatures (package E1).
//!
//! Rules that will hold:
//!
//! - [`encode`] writes lower case, [`encode_upper`] upper case.
//! - [`decode`] reads both cases, mixed too. So two texts can give the
//!   same bytes: compare decoded bytes, never text. [`LOWER`] and
//!   [`UPPER`] read one case only.
//! - No `0x` prefix, no separators, no white space.
//! - Errors carry a code and, for a bad character, its byte position.
//!   They never carry the character.
#![allow(dead_code, unused_variables)] // SKELETON: remove when the module is written

use std::fmt;

use crate::error::Result;
use crate::util::stub;

/// The settings of a hex codec. Use one of the presets [`LOWER`],
/// [`UPPER`] or [`ANY_CASE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hex {
    write_upper: bool,
    read_lower: bool,
    read_upper: bool,
}

/// Writes `a` to `f`; reads `a` to `f` only.
pub const LOWER: Hex = Hex {
    write_upper: false,
    read_lower: true,
    read_upper: false,
};

/// Writes `A` to `F`; reads `A` to `F` only.
pub const UPPER: Hex = Hex {
    write_upper: true,
    read_lower: false,
    read_upper: true,
};

/// Writes `a` to `f`; reads both cases, mixed too.
pub const ANY_CASE: Hex = Hex {
    write_upper: false,
    read_lower: true,
    read_upper: true,
};

impl Hex {
    /// Encodes bytes as hex text.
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

    /// Decodes hex text into bytes.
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
}

/// Encodes bytes as lower-case hex text ([`LOWER`]).
pub fn encode(data: impl AsRef<[u8]>) -> Result<String> {
    LOWER.encode(data)
}

/// Encodes bytes as upper-case hex text ([`UPPER`]).
pub fn encode_upper(data: impl AsRef<[u8]>) -> Result<String> {
    UPPER.encode(data)
}

/// Decodes hex text in either case ([`ANY_CASE`]).
pub fn decode(text: impl AsRef<[u8]>) -> Result<Vec<u8>> {
    ANY_CASE.decode(text)
}

/// The length of the hex text for `data_len` bytes. An error on overflow.
pub fn encoded_len(data_len: usize) -> Result<usize> {
    stub()
}

/// The number of bytes that hex text of `text_len` characters holds. An
/// error when the length is odd.
pub fn decoded_len(text_len: usize) -> Result<usize> {
    stub()
}

/// A value that prints bytes as lower-case hex, with no allocation and
/// no `Result`. Width and fill in the format string are ignored.
pub fn display(data: &[u8]) -> Display<'_> {
    Display { data }
}

/// Prints bytes as lower-case hex. Made by [`display`].
#[derive(Debug, Clone, Copy)]
pub struct Display<'a> {
    data: &'a [u8],
}

impl fmt::Display for Display<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // STUB
        Ok(())
    }
}
