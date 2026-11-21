// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Writing UUID text.
//!
//! Not implemented yet (package U1).
#![allow(dead_code, unused_variables)] // SKELETON: remove when the file is written

use core::fmt;

use super::Uuid;

impl Uuid {
    /// 32 lower-case hex digits, no hyphens.
    pub fn to_simple(&self) -> String {
        // STUB
        String::new()
    }

    /// The URN form: `urn:uuid:` and then the `8-4-4-4-12` text.
    pub fn to_urn(&self) -> String {
        // STUB
        String::new()
    }

    /// The `8-4-4-4-12` form in upper case.
    pub fn to_upper(&self) -> String {
        // STUB
        String::new()
    }

    /// Writes the `8-4-4-4-12` form in lower case into `out` and returns
    /// it as text. Nothing is allocated.
    pub fn encode_into<'a>(&self, out: &'a mut [u8; 36]) -> &'a str {
        // STUB
        ""
    }
}

/// The `8-4-4-4-12` form in lower case, as RFC 9562 writes it.
impl fmt::Display for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // STUB
        Ok(())
    }
}

/// `Uuid(` then the text of `Display` then `)`.
impl fmt::Debug for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // STUB
        f.write_str("Uuid()")
    }
}
