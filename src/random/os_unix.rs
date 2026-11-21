// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The random source on Unix: the random device of the kernel.
//!
//! Not implemented yet (package R1). When written, this is the only file
//! of the crate that opens a file.
#![allow(dead_code, unused_variables)] // SKELETON: remove when the file is written

use crate::error::Result;
use crate::util::stub;

/// Fills the buffer from the kernel. On failure the buffer is all zero.
pub(crate) fn fill(buf: &mut [u8]) -> Result<()> {
    stub()
}
