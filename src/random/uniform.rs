// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Uniform integers by bit-mask rejection sampling.
//!
//! Not implemented yet (package R1).
#![allow(dead_code, unused_variables)] // SKELETON: remove when the file is written

use crate::error::Result;
use crate::util::stub;

/// See [`crate::random::below`].
pub(crate) fn below(end: u64) -> Result<u64> {
    stub()
}

/// See [`crate::random::between`].
pub(crate) fn between(low: u64, high: u64) -> Result<u64> {
    stub()
}

/// See [`crate::random::between_i64`].
pub(crate) fn between_i64(low: i64, high: i64) -> Result<i64> {
    stub()
}
