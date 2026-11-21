// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The 26-character text of a ULID.
//!
//! Not implemented yet (package U2).
#![allow(dead_code, unused_variables)] // SKELETON: remove when the file is written

use core::fmt;

use super::Ulid;
use crate::error::Result;
use crate::util::stub;

impl Ulid {
    /// Reads 26 characters in either case. `I`, `L`, `O` and `U` are
    /// errors, and so is a first character above `7`.
    pub fn parse(text: &str) -> Result<Ulid> {
        stub()
    }

    /// As [`parse`](Ulid::parse), with Crockford's rule for text typed by
    /// hand: `I`, `i`, `L`, `l` read as 1, and `O`, `o` as 0. `U` stays
    /// an error.
    pub fn parse_lenient(text: &str) -> Result<Ulid> {
        stub()
    }

    /// As [`parse`](Ulid::parse), for text that is not known to be UTF-8.
    pub fn parse_bytes(text: &[u8]) -> Result<Ulid> {
        stub()
    }

    /// Writes the 26 upper-case characters into `out` and returns them
    /// as text. Nothing is allocated.
    pub fn encode_into<'a>(&self, out: &'a mut [u8; 26]) -> &'a str {
        // STUB
        ""
    }
}

/// 26 upper-case characters.
impl fmt::Display for Ulid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // STUB
        Ok(())
    }
}

/// `Ulid(` then the text of `Display` then `)`.
impl fmt::Debug for Ulid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // STUB
        f.write_str("Ulid()")
    }
}
