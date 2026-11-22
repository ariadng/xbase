// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Random numbers from the operating system, fit for keys, tokens and
//! IDs.
//!
//! ```
//! use xbase::random;
//!
//! random::ready()?; // at start-up: fail early if there is no source
//! let key = random::bytes(32)?;
//! let dice = random::between(1, 6)?;
//! let mut deck: Vec<u8> = (0..52).collect();
//! random::shuffle(&mut deck)?;
//! # assert_eq!(key.len(), 32);
//! # assert!((1..=6).contains(&dice));
//! # Ok::<(), xbase::Error>(())
//! ```
//!
//! # The promise: the kernel, or an error
//!
//! - **Every random byte comes from the kernel, or the call fails.**
//!   There is no fallback of any kind: no generator inside the program,
//!   no clock, no address, no hash seed. Where the kernel source cannot
//!   be used, every function here returns an error.
//! - **Nothing is kept.** No random byte lives longer than the call that
//!   asked for it. So there is no state that a `fork` could copy, and
//!   nothing to find in memory afterwards except what the caller holds.
//!   The price is one system call or more per call; a program that needs
//!   very many small values can take one large [`fill`] and cut it up.
//! - **On failure the caller's buffer is all zero.** A half-filled buffer
//!   must not look like a key.
//! - **`Ok` means the same for every length.** A call that needs no
//!   random bits (`fill(&mut [])`, `bytes(0)`, `array::<0>()`, a
//!   [`shuffle`] of one item, a [`choose`] from nothing) still opens and
//!   checks the source, as [`ready`] does; it only reads no byte. It
//!   succeeds where a call for real bytes would succeed and fails where
//!   that would fail. Only an argument error
//!   (`xbase.random.empty_range`) is reported without asking the source.
//! - **No function here panics**, for any argument. One thing is not a
//!   panic and is not covered by this: [`array()`] puts its `N` bytes on
//!   the stack, and a very large `N` can overflow the stack, which ends
//!   the program. `N` is fixed when the program is compiled, never by
//!   input. For large sizes use [`bytes`] or [`fill`].
//!
//! # Platforms
//!
//! | Platform | What happens | Status |
//! |---|---|---|
//! | Linux, Android | `/dev/urandom`, checked on every call to be character device 1:9; `/dev/random` (1:8) is read once for seeding | Linux x86-64: **tested**. Android and other architectures: the same code, not tested |
//! | macOS, iOS, the BSDs, other Unix | `/dev/urandom`, checked on every call to be a character device with the same device number as the first time it was opened (the numbers differ by system, so no fixed number is checked); no seeding step, as these systems seed at boot or wait | by design; type-checked, **not tested** |
//! | Windows, wasm, anything that is not Unix | **every function returns an error** with the code `xbase.random.unsupported` | type-checked, not tested |
//!
//! Safe Rust with the standard library alone has no way to reach the
//! random source of Windows, and xbase does not put something weaker in
//! its place. A Windows program can still build IDs from random bytes it
//! got elsewhere (`Uuid::v4_from_bytes` and the other `*_from_*`
//! constructors).
//!
//! # How the source is used on Unix
//!
//! - One handle to `/dev/urandom` is opened on first use and kept, so a
//!   program that later runs out of file descriptors still gets random
//!   numbers.
//! - **The handle is checked on every call**, with `fstat` on the open
//!   handle, once before the read and once after it. If other code
//!   closed the descriptor and its number went to another file, or if
//!   `/dev/urandom` is a regular file, a pipe or a link to something
//!   else, the check fails. The device is then opened and checked once
//!   more, and if that fails the call returns
//!   `xbase.random.not_a_device`.
//! - **What the check catches:** a handle that is not the random device
//!   at one of the two looks. Bytes read through such a handle are
//!   thrown away, never returned.
//! - **What the check cannot catch:**
//!   - Other code in the same program that closes the descriptor and
//!     lets another file take its number *during* a read, and puts the
//!     random device back on the number before the second look. Both
//!     looks then pass, and the bytes of that read came from the other
//!     file. Safe code has no way to read "only if this is still the
//!     same file". Only a program that closes descriptors it does not
//!     own can get there; nothing outside the program can.
//!   - The read itself, when the second look does refuse it: it has
//!     happened by then. It may have taken bytes out of a pipe or a
//!     socket of that other code, or waited on it.
//!   - A different device that root created with the same numbers. Root
//!     can do anything in any case.
//!   - On systems other than Linux and Android, whether the *first*
//!     handle was the right character device: there is no fixed number
//!     to compare with. Every later handle must be the same device as
//!     that first one.
//! - **A named pipe in the place of a device.** Opening a pipe waits
//!   for as long as nothing writes to it. On Linux and Android, on the
//!   architectures where xbase knows the value of the flag for certain
//!   (x86, ARM, RISC-V, s390x, PowerPC, LoongArch, MIPS and SPARC, 32
//!   and 64 bits), the devices are opened without waiting; a pipe then
//!   fails the check at once and the call returns an error. On every
//!   other system a pipe put there by someone with the right to change
//!   `/dev` makes the call hang. In neither case are bytes from the
//!   pipe returned.
//! - Reads are repeated until the buffer is full. An interrupted read is
//!   retried, 1 024 times in a row at most. End of file is an error.
//!
//! # Early boot on Linux
//!
//! Very early after boot, `/dev/urandom` on Linux can hand out bytes
//! before the kernel generator has been seeded. To rule that out, the
//! first call in a program reads one byte from `/dev/random`, which waits
//! until the generator is seeded. That happens once per program. On
//! kernels before 5.6 that read can also wait later, when the kernel
//! thinks it is short of entropy: slow, but never weak. (Not tested on
//! such kernels.) If `/dev/random` is missing or is not the right device,
//! random numbers are refused with `xbase.random.unavailable`, even when
//! `/dev/urandom` is there.
//!
//! # Chroots, sandboxes and small containers
//!
//! Both devices must be there when the first call is made. Call
//! [`ready`] at start-up, **before** the program enters a chroot or a
//! sandbox or drops the right to open files: the handle that is open by
//! then keeps working inside. A container without `/dev/urandom` and
//! `/dev/random` gets errors, not weak numbers.
//!
//! # IDs are not secrets
//!
//! A UUID or a ULID is made to be unique, not to be secret: parts of it
//! are a time or a counter, and it ends up in logs and URLs. For anything
//! that must not be guessed (session tokens, reset links, API keys) use
//! [`token`], [`token_hex`] or [`bytes`] with 16 bytes or more, 32 for
//! secrets that live long.
//!
//! # Error codes
//!
//! | Code | Kind | When |
//! |---|---|---|
//! | `xbase.random.unsupported` | `Unsupported` | The platform has no source that xbase can use (Windows, wasm). |
//! | `xbase.random.unavailable` | `Unavailable` | A device cannot be opened, or the seeding step cannot be done. The cause is the `std::io::Error`. |
//! | `xbase.random.not_a_device` | `Unavailable` | The file opened as `/dev/urandom` is not the random device. |
//! | `xbase.random.read_failed` | `Unavailable` | A read failed, or returned end of file. |
//! | `xbase.random.empty_range` | `InvalidArgument` | `below(0)`, or a range with `low > high`. |
//! | `xbase.alloc.failed` | `OutOfMemory` | [`bytes`] could not get its memory. |

use crate::error::Result;
use crate::util::alloc::vec_with_capacity;

mod os;
#[cfg(unix)]
mod os_unix;
#[cfg(any(not(unix), test))]
mod os_unsupported;
mod seq;
mod token;
mod uniform;

pub use seq::{choose, shuffle};
pub use token::{token, token_hex};

/// Opens and checks the random source now, without taking a byte.
///
/// Call it at start-up to fail early, and before the program enters a
/// chroot or a sandbox: the handle opened here keeps working inside. On
/// Linux this is also where the one-time wait for the kernel generator to
/// be seeded happens. Calling it again is cheap and checks again.
///
/// # Errors
///
/// `xbase.random.unsupported` on a platform with no source;
/// `xbase.random.unavailable` or `xbase.random.not_a_device` when the
/// source is missing or is not the right device.
///
/// # Examples
///
/// ```
/// fn main() -> xbase::Result<()> {
///     xbase::random::ready()?;
///     // ... enter the sandbox, start the work ...
///     Ok(())
/// }
/// ```
pub fn ready() -> Result<()> {
    os::fill(&mut [])
}

/// Fills the buffer with random bytes from the kernel.
///
/// An empty buffer takes no bytes but still checks the source, as
/// [`ready`] does.
///
/// # Errors
///
/// Any `xbase.random.*` code but `empty_range` (see the
/// [module](self#error-codes)). **On failure the buffer is all zero.**
///
/// # Examples
///
/// ```
/// let mut key = [0u8; 32];
/// xbase::random::fill(&mut key)?;
/// assert_ne!(key, [0u8; 32]);
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn fill(buf: &mut [u8]) -> Result<()> {
    os::fill(buf)
}

/// A vector of `len` random bytes.
///
/// `bytes(0)` is an empty vector; the source is still checked.
///
/// # Errors
///
/// The errors of [`fill`], and `xbase.alloc.failed` when the size
/// overflows or the memory for `len` bytes is refused. The memory is
/// asked for before the random source is read.
///
/// What holds, exactly: a size that is too large and a reservation that
/// the allocator refuses come back as this error. With no memory left
/// at all (not even for the small error value), or on a system that
/// hands out more memory than it has (Linux with overcommit, a
/// container with a memory limit), the program can still be stopped by
/// the system: there the request is granted and the program is killed
/// later, when the memory is written. Do not pass a length that comes
/// from outside without a limit of your own.
///
/// # Examples
///
/// ```
/// use xbase::{Secret, random};
///
/// let key = Secret::new(random::bytes(32)?);
/// assert_eq!(key.expose().len(), 32);
///
/// let error = random::bytes(usize::MAX).unwrap_err();
/// assert_eq!(error.code(), "xbase.alloc.failed");
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn bytes(len: usize) -> Result<Vec<u8>> {
    let mut bytes = vec_with_capacity(len)?;
    bytes.resize(len, 0);
    fill(&mut bytes)?;
    Ok(bytes)
}

/// An array of `N` random bytes.
///
/// `array::<0>()` is an empty array; the source is still checked.
///
/// **The array lives on the stack**, here and in the caller. That is
/// right for keys, nonces and IDs. A very large `N` (megabytes) can
/// overflow the stack, and a stack overflow ends the program; it is not
/// an error that can be returned. `N` is fixed at compile time, never by
/// input. For large sizes use [`bytes`], which puts them on the heap and
/// returns an error when the memory cannot be had, or [`fill`] on a
/// buffer of your own.
///
/// # Errors
///
/// The errors of [`fill`].
///
/// # Examples
///
/// ```
/// let nonce: [u8; 12] = xbase::random::array()?;
/// let key = xbase::random::array::<32>()?;
/// assert_ne!(key, [0u8; 32]);
/// # let _ = nonce;
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn array<const N: usize>() -> Result<[u8; N]> {
    let mut array = [0u8; N];
    fill(&mut array)?;
    Ok(array)
}

/// A random `u8`: each of the 256 values is equally likely.
///
/// # Errors
///
/// The errors of [`fill`].
///
/// # Examples
///
/// ```
/// let byte: u8 = xbase::random::u8()?;
/// # let _ = byte;
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn u8() -> Result<u8> {
    Ok(u8::from_le_bytes(array()?))
}

/// A random `u16`: every value is equally likely.
///
/// # Errors
///
/// The errors of [`fill`].
///
/// # Examples
///
/// ```
/// let port_salt: u16 = xbase::random::u16()?;
/// # let _ = port_salt;
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn u16() -> Result<u16> {
    Ok(u16::from_le_bytes(array()?))
}

/// A random `u32`: every value is equally likely.
///
/// # Errors
///
/// The errors of [`fill`].
///
/// # Examples
///
/// ```
/// let salt: u32 = xbase::random::u32()?;
/// # let _ = salt;
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn u32() -> Result<u32> {
    Ok(u32::from_le_bytes(array()?))
}

/// A random `u64`: every value is equally likely.
///
/// # Errors
///
/// The errors of [`fill`].
///
/// # Examples
///
/// ```
/// let a = xbase::random::u64()?;
/// let b = xbase::random::u64()?;
/// # let _ = (a, b);
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn u64() -> Result<u64> {
    Ok(u64::from_le_bytes(array()?))
}

/// A random `u128`: every value is equally likely.
///
/// # Errors
///
/// The errors of [`fill`].
///
/// # Examples
///
/// ```
/// let a = xbase::random::u128()?;
/// let b = xbase::random::u128()?;
/// assert_ne!(a, b); // equal with a chance of 2^-128
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn u128() -> Result<u128> {
    Ok(u128::from_le_bytes(array()?))
}

/// A random `bool`: `true` and `false` are equally likely.
///
/// # Errors
///
/// The errors of [`fill`].
///
/// # Examples
///
/// ```
/// let heads: bool = xbase::random::bool()?;
/// # let _ = heads;
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn bool() -> Result<bool> {
    Ok(low_bit(u8()?))
}

/// A random `f64`, uniform in `[0, 1)`, with 53 random bits.
///
/// Every result is a multiple of 2^-53, and each of the 2^53 multiples
/// below 1 is equally likely. The largest result is `1 - 2^-53`; `1.0`
/// never comes out, `0.0` can.
///
/// # Errors
///
/// The errors of [`fill`].
///
/// # Examples
///
/// ```
/// let x = xbase::random::f64()?;
/// assert!((0.0..1.0).contains(&x));
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn f64() -> Result<f64> {
    Ok(unit_f64(u64()?))
}

/// A random number, uniform in `[0, end)`: `0` is included, `end` is not.
///
/// Exactly uniform: no value is more likely than another by even a
/// little (no modulo is used).
///
/// # Errors
///
/// `xbase.random.empty_range` for `end == 0`, and the errors of [`fill`].
///
/// # Examples
///
/// ```
/// use xbase::random;
///
/// let index = random::below(10)?;
/// assert!(index < 10);
/// assert_eq!(random::below(1)?, 0);
///
/// let error = random::below(0).unwrap_err();
/// assert_eq!(error.code(), "xbase.random.empty_range");
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn below(end: u64) -> Result<u64> {
    uniform::below(end)
}

/// A random number, uniform in `[low, high]`, both ends included.
///
/// Both ends are included so that the whole range can be asked for:
/// `between(0, u64::MAX)`. Exactly uniform, as [`below`].
///
/// # Errors
///
/// `xbase.random.empty_range` for `low > high`, and the errors of
/// [`fill`].
///
/// # Examples
///
/// ```
/// use xbase::random;
///
/// let dice = random::between(1, 6)?;
/// assert!((1..=6).contains(&dice));
/// assert_eq!(random::between(5, 5)?, 5);
///
/// let error = random::between(7, 3).unwrap_err();
/// assert_eq!(error.code(), "xbase.random.empty_range");
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn between(low: u64, high: u64) -> Result<u64> {
    uniform::between(low, high)
}

/// As [`between`], for signed numbers: uniform in `[low, high]`, both
/// ends included.
///
/// # Errors
///
/// `xbase.random.empty_range` for `low > high`, and the errors of
/// [`fill`].
///
/// # Examples
///
/// ```
/// use xbase::random;
///
/// let step = random::between_i64(-1, 1)?;
/// assert!((-1..=1).contains(&step));
/// let any = random::between_i64(i64::MIN, i64::MAX)?;
/// # let _ = any;
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn between_i64(low: i64, high: i64) -> Result<i64> {
    uniform::between_i64(low, high)
}

/// The lowest bit of a byte, as a `bool`.
const fn low_bit(byte: u8) -> bool {
    byte & 1 == 1
}

/// The top 53 bits of `bits`, times 2^-53.
///
/// Every step is exact: the two halves of the 53 bits are whole numbers
/// below 2^21 and 2^32, their sum is a whole number below 2^53, which an
/// `f64` holds exactly, and so is that number times a power of two.
fn unit_f64(bits: u64) -> f64 {
    /// 2^32.
    const TWO_32: f64 = 4_294_967_296.0;
    /// 2^-53.
    const TWO_MINUS_53: f64 = 1.0 / 9_007_199_254_740_992.0;
    let [b0, b1, b2, b3, b4, b5, b6, b7] = (bits >> 11).to_be_bytes();
    let high = u32::from_be_bytes([b0, b1, b2, b3]);
    let low = u32::from_be_bytes([b4, b5, b6, b7]);
    (f64::from(high) * TWO_32 + f64::from(low)) * TWO_MINUS_53
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_ones_give_the_largest_f64_below_one() {
        // R14
        let largest = unit_f64(u64::MAX);
        assert!(largest < 1.0);
        assert_eq!(largest, 1.0 - f64::EPSILON / 2.0);
        assert_eq!(largest, 1.0 - 2f64.powi(-53));
        // The next `f64` above it is 1.0.
        assert_eq!(f64::from_bits(largest.to_bits() + 1), 1.0);
    }

    #[test]
    fn the_f64_is_the_top_53_bits() {
        // R14
        assert_eq!(unit_f64(0), 0.0);
        // The low 11 bits do not count.
        assert_eq!(unit_f64(0x7FF), 0.0);
        assert_eq!(unit_f64(0x800), 2f64.powi(-53));
        assert_eq!(unit_f64(1 << 63), 0.5);
        assert_eq!(unit_f64(1 << 62), 0.25);
        assert_eq!(unit_f64(3 << 62), 0.75);
        assert_eq!(unit_f64(u64::MAX - 0x7FF), 1.0 - 2f64.powi(-53));
        // The same as the plain conversion, for bits on both sides of
        // the split into two halves.
        let mut bits = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..10_000 {
            bits = bits
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let expected = (bits >> 11) as f64 / 9_007_199_254_740_992.0;
            assert_eq!(unit_f64(bits), expected);
            assert!((0.0..1.0).contains(&unit_f64(bits)));
        }
    }

    #[test]
    fn the_bool_is_the_low_bit() {
        // R15
        assert!(!low_bit(0));
        assert!(low_bit(1));
        assert!(!low_bit(0xFE));
        assert!(low_bit(0xFF));
    }
}
