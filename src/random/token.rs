// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Random tokens as text.
//!
//! Not implemented yet (package U2).
#![allow(dead_code, unused_variables)] // SKELETON: remove when the file is written

use crate::error::Result;
use crate::util::stub;

/// That many random bytes as URL-safe base64 text without padding.
///
/// Use 16 bytes or more; 32 for secrets that live long. 32 bytes give 43
/// characters. `0` gives an empty string.
pub fn token(bytes: usize) -> Result<String> {
    stub()
}

/// That many random bytes as lower-case hex text.
///
/// `0` gives an empty string.
pub fn token_hex(bytes: usize) -> Result<String> {
    stub()
}
