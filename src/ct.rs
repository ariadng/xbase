// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Comparing secrets without telling, through timing, where they differ.
//!
//! Use [`eq`] wherever a token, a key or a password hash that came from
//! outside is compared with the right one. A plain `==` stops at the
//! first byte that differs, and the time it takes can tell an attacker
//! how many leading bytes were right.
//!
//! # What is promised, and what is not
//!
//! Written so that, for input of a given length, the same instructions
//! run whatever the bytes are. Checked for correctness against a plain
//! table for all 256 byte values. **Not** checked on the machine code:
//! Rust has no stable, safe way to stop the compiler from turning this
//! code into branches or tables, and `black_box` is, by its own
//! documentation, only a hint. Treat it as careful best effort, not as a
//! proof.
//!
//! The lengths of the two slices are not hidden.

use std::hint::black_box;

/// True when both slices have the same length and the same bytes.
///
/// The time depends on the lengths only, as far as safe Rust can make it
/// so. If the lengths differ, the answer is `false` at once: a length is
/// not a secret. Otherwise every byte pair is looked at, with no early
/// stop. See the [module documentation](self) for the limits of this
/// promise.
///
/// # Examples
///
/// ```
/// use xbase::ct;
///
/// let stored = b"s3cr3t-token";
/// assert!(ct::eq(stored, b"s3cr3t-token"));
/// assert!(!ct::eq(stored, b"s3cr3t-tokem"));
/// assert!(!ct::eq(stored, b"s3cr3t"));
/// assert!(ct::eq(b"", b""));
/// ```
pub fn eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut acc = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        acc |= x ^ y;
    }
    black_box(acc) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_byte_pairs() {
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                assert_eq!(eq(&[a], &[b]), a == b);
                assert_eq!(eq(&[7, a], &[7, b]), a == b);
                assert_eq!(eq(&[a, 7], &[b, 7]), a == b);
            }
        }
    }

    #[test]
    fn a_difference_at_any_place_is_found() {
        let base = [0x5Au8; 67];
        for index in 0..base.len() {
            for bit in 0..8 {
                let mut other = base;
                other[index] ^= 1 << bit;
                assert!(!eq(&base, &other));
                assert!(!eq(&other, &base));
            }
        }
        assert!(eq(&base, &base));
    }
}
