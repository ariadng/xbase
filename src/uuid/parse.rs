// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Reading UUID text.
//!
//! Not implemented yet (package U1).
#![allow(dead_code, unused_variables)] // SKELETON: remove when the file is written

use super::Uuid;
use crate::error::Result;
use crate::util::stub;

impl Uuid {
    /// Reads the `8-4-4-4-12` form only, in either case. No white space,
    /// no prefix, no braces.
    pub fn parse(text: &str) -> Result<Uuid> {
        stub()
    }

    /// As [`parse`](Uuid::parse), and also 32 hex digits with no hyphens,
    /// the `urn:uuid:` form, and the `{...}` form.
    pub fn parse_lenient(text: &str) -> Result<Uuid> {
        stub()
    }

    /// As [`parse`](Uuid::parse), for text that is not known to be UTF-8.
    pub fn parse_bytes(text: &[u8]) -> Result<Uuid> {
        stub()
    }
}
