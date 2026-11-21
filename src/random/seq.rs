// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Random order and random choice.
//!
//! Not implemented yet (package R1).
#![allow(dead_code, unused_variables)] // SKELETON: remove when the file is written

use crate::error::Result;
use crate::util::stub;

/// Puts the items into a random order (Fisher-Yates). Every order is
/// equally likely.
///
/// If the random source fails part of the way, the slice is left as some
/// rearrangement of its items and the error is returned.
pub fn shuffle<T>(items: &mut [T]) -> Result<()> {
    stub()
}

/// One item picked at random, each equally likely. `None` for an empty
/// slice.
pub fn choose<T>(items: &[T]) -> Result<Option<&T>> {
    stub()
}
