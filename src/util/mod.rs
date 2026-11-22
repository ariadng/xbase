// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Small helpers shared by the whole crate. Nothing here is public.

use crate::error::{Error, codes};

pub(crate) mod alloc;
pub(crate) mod alphabet;
pub(crate) mod civil;
pub(crate) mod clock;
pub(crate) mod codec;
pub(crate) mod escape;

/// The error for a state that should not be reachable. Use it where other
/// code would panic. `what` says which check failed, in plain words.
pub(crate) fn internal(what: &'static str) -> Error {
    Error::internal(codes::INTERNAL, what)
}

/// `usize` to `u64`. It cannot fail on any platform Rust supports today;
/// if it ever could, the result is the largest `u64`.
pub(crate) fn u64_from_usize(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

    #[test]
    fn internal_keeps_the_text() {
        let error = internal("the counter went down");
        assert_eq!(error.kind(), ErrorKind::Internal);
        assert_eq!(error.message(), "the counter went down");
    }

    #[test]
    fn usize_converts() {
        assert_eq!(u64_from_usize(0), 0);
        assert_eq!(u64_from_usize(7), 7);
    }
}
