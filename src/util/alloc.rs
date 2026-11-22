// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Allocation that returns an error when memory is refused.
//!
//! `Vec::with_capacity` panics when the size is past `isize::MAX` and
//! stops the program when the allocator says no. These helpers return
//! `Err(xbase.alloc.failed)` in both cases.
//!
//! Two limits no library can lift. On a system that hands out more
//! memory than it has (Linux with overcommit), the allocator may say yes
//! and the program may be killed later, when the memory is used. And
//! the error value that reports a refusal is itself a small allocation
//! made in the normal way: a program that has no memory left even for
//! that is ended by the allocator (finding S5 of the security review).

use crate::error::{Error, ErrorKind, Result, codes};

/// The error for a refused allocation of `n` bytes.
fn refused(n: usize) -> Error {
    Error::new(
        ErrorKind::OutOfMemory,
        codes::ALLOC_FAILED,
        "the memory could not be allocated",
    )
    .with_attr("bytes", n)
}

/// An empty `Vec<u8>` with room for exactly `n` bytes.
pub(crate) fn vec_with_capacity(n: usize) -> Result<Vec<u8>> {
    let mut vec = Vec::new();
    match vec.try_reserve_exact(n) {
        Ok(()) => Ok(vec),
        Err(_) => Err(refused(n)),
    }
}

/// An empty `String` with room for exactly `n` bytes.
pub(crate) fn string_with_capacity(n: usize) -> Result<String> {
    let mut string = String::new();
    match string.try_reserve_exact(n) {
        Ok(()) => Ok(string),
        Err(_) => Err(refused(n)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Attr;

    #[test]
    fn small_sizes_work() {
        assert_eq!(vec_with_capacity(0).unwrap().capacity(), 0);
        let vec = vec_with_capacity(100).unwrap();
        assert!(vec.is_empty());
        assert!(vec.capacity() >= 100);
        let string = string_with_capacity(100).unwrap();
        assert!(string.is_empty());
        assert!(string.capacity() >= 100);
        assert!(string_with_capacity(0).unwrap().is_empty());
    }

    #[test]
    fn huge_sizes_are_errors_not_crashes() {
        // Past `isize::MAX`, and far more than any machine has.
        for n in [usize::MAX, usize::MAX / 2 + 1, usize::MAX / 2] {
            let error = vec_with_capacity(n).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::OutOfMemory);
            assert_eq!(error.code(), "xbase.alloc.failed");
            assert_eq!(error.attr("bytes"), Some(&Attr::from(n)));
            let error = string_with_capacity(n).unwrap_err();
            assert_eq!(error.code(), "xbase.alloc.failed");
        }
    }
}
