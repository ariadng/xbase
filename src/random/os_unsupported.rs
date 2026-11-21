// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The random source on platforms that have none that safe std code can
//! reach (Windows, wasm): every call fails. Nothing weaker is used.
//!
//! An empty buffer fails like any other. Whether random numbers can be
//! had does not depend on how many are asked for, so a program that
//! tries with a length of zero learns the truth.
//!
//! This file is also compiled into the test build on Unix, so that its
//! one function is run by a test and not only type-checked.

use crate::error::{Error, Result, codes};

/// Sets the buffer to zero and returns `xbase.random.unsupported`, for
/// every buffer, the empty one included.
pub(crate) fn fill(buf: &mut [u8]) -> Result<()> {
    buf.fill(0);
    Err(Error::unsupported(
        codes::RANDOM_UNSUPPORTED,
        "this platform has no random source that xbase can use",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

    #[test]
    fn every_buffer_is_zeroed_and_refused() {
        // R27
        for len in [0usize, 1, 16, 257, 4_096] {
            let mut buf = vec![0x55u8; len];
            let error = fill(&mut buf).unwrap_err();
            assert_eq!(error.code(), "xbase.random.unsupported");
            assert_eq!(error.kind(), ErrorKind::Unsupported);
            assert!(buf.iter().all(|&b| b == 0));
        }
    }
}
