// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The random source on platforms that have none that safe std code can
//! reach (Windows, wasm): every call fails. Nothing weaker is used.

use crate::error::{Error, Result, codes};

/// Sets the buffer to zero and returns `xbase.random.unsupported`.
pub(crate) fn fill(buf: &mut [u8]) -> Result<()> {
    // STUB: package R1 decides what an empty buffer gives here.
    for byte in buf.iter_mut() {
        *byte = 0;
    }
    Err(Error::unsupported(
        codes::RANDOM_UNSUPPORTED,
        "this platform has no random source that xbase can use",
    ))
}
