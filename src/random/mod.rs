// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Random numbers from the operating system.
//!
//! Not implemented yet: the functions below are stubs with their final
//! signatures (package R1; `token` and `token_hex` are package U2).
//!
//! Rules that will hold:
//!
//! - Every byte comes from the kernel, or the call fails. There is no
//!   weaker fallback, and no random bytes are kept between calls.
//! - On Windows and wasm every function that needs the source returns an
//!   error with the code `xbase.random.unsupported`.
//! - On failure a caller's buffer is set to zero.
#![allow(dead_code, unused_variables)] // SKELETON: remove when the module is written

use crate::error::Result;
use crate::util::stub;

mod os;
#[cfg(unix)]
mod os_unix;
#[cfg(not(unix))]
mod os_unsupported;
mod seq;
mod token;
mod uniform;

pub use seq::{choose, shuffle};
pub use token::{token, token_hex};

/// Opens and checks the random source now. Call it at start-up, and
/// before entering a sandbox or a chroot, to fail early.
pub fn ready() -> Result<()> {
    stub()
}

/// Fills the buffer with random bytes. On failure the buffer is all zero.
pub fn fill(buf: &mut [u8]) -> Result<()> {
    os::fill(buf)
}

/// A vector of `len` random bytes.
pub fn bytes(len: usize) -> Result<Vec<u8>> {
    stub()
}

/// An array of `N` random bytes.
pub fn array<const N: usize>() -> Result<[u8; N]> {
    stub()
}

/// A random `u8`.
pub fn u8() -> Result<u8> {
    stub()
}

/// A random `u16`.
pub fn u16() -> Result<u16> {
    stub()
}

/// A random `u32`.
pub fn u32() -> Result<u32> {
    stub()
}

/// A random `u64`.
pub fn u64() -> Result<u64> {
    stub()
}

/// A random `u128`.
pub fn u128() -> Result<u128> {
    stub()
}

/// A random `bool`.
pub fn bool() -> Result<bool> {
    stub()
}

/// A random `f64`, uniform in `[0, 1)`, with 53 random bits.
pub fn f64() -> Result<f64> {
    stub()
}

/// A random number, uniform in `[0, end)`. `end == 0` is an error.
pub fn below(end: u64) -> Result<u64> {
    uniform::below(end)
}

/// A random number, uniform in `[low, high]`, both ends included.
/// `low > high` is an error.
pub fn between(low: u64, high: u64) -> Result<u64> {
    uniform::between(low, high)
}

/// As [`between`], for signed numbers.
pub fn between_i64(low: i64, high: i64) -> Result<i64> {
    uniform::between_i64(low, high)
}
