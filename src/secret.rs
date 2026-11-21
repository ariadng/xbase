// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A wrapper for values that must not be printed, and best-effort wiping.

use std::fmt;
use std::hint::black_box;

use crate::ct;

/// Overwrites a value with zeros, as well as safe Rust can.
///
/// `wipe` writes zeros over the whole buffer the value owns **now**. For
/// a `Vec<u8>` and a `String` that is the full capacity, not only the
/// length, and the value is empty afterwards. It then passes a reference
/// to the buffer through `black_box`.
///
/// # What it cannot promise
///
/// - Zeroing is best effort. Safe Rust has no volatile write; the
///   compiler is allowed to drop a store to memory that is about to be
///   freed. `black_box` makes that unlikely, not impossible.
/// - Copies made **before** the wipe are not reached: a `Vec` that grew
///   and moved, a `[u8; N]` that was moved (a move is a byte copy),
///   values in registers or on the stack, bytes written to a file or
///   socket, swap space, core dumps.
///
/// It is implemented for `Vec<u8>`, `String`, `Box<[u8]>`, `[u8; N]`,
/// `u8`, `u16`, `u32`, `u64` and `u128`. Implement it for your own type
/// by wiping each field.
///
/// # Examples
///
/// ```
/// use xbase::Wipe;
///
/// let mut key = vec![1u8, 2, 3];
/// key.wipe();
/// assert!(key.is_empty());
///
/// let mut pin = [9u8; 4];
/// pin.wipe();
/// assert_eq!(pin, [0; 4]);
///
/// struct Login {
///     user: String,
///     password: String,
/// }
/// impl Wipe for Login {
///     fn wipe(&mut self) {
///         self.password.wipe();
///     }
/// }
/// ```
pub trait Wipe {
    /// Overwrites the value with zeros. See the trait for the limits.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Wipe;
    ///
    /// let mut password = String::from("hunter2");
    /// password.wipe();
    /// assert_eq!(password, "");
    /// ```
    fn wipe(&mut self);
}

/// Sets the length to the full capacity, with every byte zero. The
/// buffer does not move: the new length is never above the capacity.
fn zero_whole_buffer(bytes: &mut Vec<u8>) {
    for byte in bytes.iter_mut() {
        *byte = 0;
    }
    bytes.clear();
    let capacity = bytes.capacity();
    bytes.resize(capacity, 0);
    black_box(bytes.as_slice());
}

impl Wipe for Vec<u8> {
    fn wipe(&mut self) {
        zero_whole_buffer(self);
        self.clear();
    }
}

impl Wipe for String {
    fn wipe(&mut self) {
        // `into_bytes` keeps the same buffer.
        let mut bytes = std::mem::take(self).into_bytes();
        bytes.wipe();
        // An empty vector is valid UTF-8, so the buffer goes back.
        *self = String::from_utf8(bytes).unwrap_or_default();
    }
}

impl Wipe for Box<[u8]> {
    fn wipe(&mut self) {
        for byte in self.iter_mut() {
            *byte = 0;
        }
        black_box(&**self);
    }
}

impl<const N: usize> Wipe for [u8; N] {
    fn wipe(&mut self) {
        *self = [0; N];
        black_box(&*self);
    }
}

impl Wipe for u8 {
    fn wipe(&mut self) {
        *self = 0;
        black_box(&*self);
    }
}

impl Wipe for u16 {
    fn wipe(&mut self) {
        *self = 0;
        black_box(&*self);
    }
}

impl Wipe for u32 {
    fn wipe(&mut self) {
        *self = 0;
        black_box(&*self);
    }
}

impl Wipe for u64 {
    fn wipe(&mut self) {
        *self = 0;
        black_box(&*self);
    }
}

impl Wipe for u128 {
    fn wipe(&mut self) {
        *self = 0;
        black_box(&*self);
    }
}

/// A value that must not be printed or logged, such as a key, a token or
/// a password.
///
/// # What it promises
///
/// - `Debug` prints `Secret([redacted])`. There is no `Display`, `Deref`,
///   `PartialEq`, `Hash` or `Ord`. Reading the value takes the word
///   `expose` in the source, which is easy to search for in a review.
/// - As a log field it is always `[redacted]`.
/// - `Drop` calls [`Wipe::wipe`], which writes zeros over the whole
///   buffer the value owns **now** (for `Vec<u8>` and `String`, the full
///   capacity, not only the length), then passes a reference to the
///   buffer through `black_box`.
///
/// # What it cannot promise
///
/// - Zeroing is best effort. Safe Rust has no volatile write; the
///   compiler is allowed to drop a store to memory that is about to be
///   freed. `black_box` makes that unlikely, not impossible.
/// - Copies made **before** the wipe are not reached: a `Vec` that grew
///   and moved, a `[u8; N]` that was moved (a move is a byte copy),
///   values in registers or on the stack, bytes written to a file or
///   socket, swap space, core dumps.
/// - `expose().clone()` makes a plain copy that nothing wipes.
///
/// # Examples
///
/// ```
/// use xbase::Secret;
///
/// let key = Secret::new(vec![0x13u8, 0x37, 0xC0, 0xDE]);
/// assert_eq!(format!("{key:?}"), "Secret([redacted])");
/// assert_eq!(key.expose().len(), 4);
///
/// // Compare without leaking, through timing, where the bytes differ.
/// let presented = Secret::new(vec![0x13u8, 0x37, 0xC0, 0xDE]);
/// assert!(key.eq_ct(&presented));
/// ```
///
/// A secret cannot be printed with `{}`:
///
/// ```compile_fail
/// let secret = xbase::Secret::new(String::from("hunter2"));
/// let text = format!("{}", secret);
/// ```
///
/// And it cannot be compared with `==`, which would not be constant time:
///
/// ```compile_fail
/// let secret = xbase::Secret::new(String::from("hunter2"));
/// let same = secret == secret;
/// ```
// S14: the two `compile_fail` examples above.
pub struct Secret<T: Wipe>(T);

impl<T: Wipe> Secret<T> {
    /// Wraps a value. From here on it is wiped when dropped and never
    /// printed.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Secret;
    ///
    /// let pin = Secret::new([1u8, 2, 3, 4]);
    /// assert_eq!(pin.expose(), &[1, 2, 3, 4]);
    /// ```
    pub fn new(value: T) -> Secret<T> {
        Secret(value)
    }

    /// Gives the value to read. What you do with the reference is up to
    /// you: a copy made from it is not wiped.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Secret;
    ///
    /// let password = Secret::new(String::from("hunter2"));
    /// assert_eq!(password.expose().len(), 7);
    /// ```
    pub fn expose(&self) -> &T {
        &self.0
    }

    /// Gives the value to change in place.
    ///
    /// Take care with a `Vec<u8>` or `String`: growing it past its
    /// capacity moves the bytes to a new buffer, and the old buffer is
    /// freed without being wiped.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Secret;
    ///
    /// let mut key = Secret::new([0u8; 4]);
    /// key.expose_mut().copy_from_slice(&[1, 2, 3, 4]);
    /// assert_eq!(key.expose(), &[1, 2, 3, 4]);
    /// ```
    pub fn expose_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T: Wipe + AsRef<[u8]>> Secret<T> {
    /// True when both secrets hold the same bytes. Uses
    /// [`ct::eq`](crate::ct::eq), so the time depends on the lengths
    /// only, within the limits stated there.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Secret;
    ///
    /// let stored = Secret::new(String::from("token-a"));
    /// assert!(stored.eq_ct(&Secret::new(String::from("token-a"))));
    /// assert!(!stored.eq_ct(&Secret::new(String::from("token-b"))));
    /// assert!(!stored.eq_ct(&Secret::new(String::from("token"))));
    /// ```
    pub fn eq_ct(&self, other: &Secret<T>) -> bool {
        ct::eq(self.0.as_ref(), other.0.as_ref())
    }
}

impl<T: Wipe> From<T> for Secret<T> {
    fn from(value: T) -> Secret<T> {
        Secret(value)
    }
}

/// The clone is a second, independent secret. It is wiped on its own
/// drop.
impl<T: Wipe + Clone> Clone for Secret<T> {
    fn clone(&self) -> Secret<T> {
        Secret(self.0.clone())
    }
}

/// Always exactly `Secret([redacted])`, also with `{:#?}`.
impl<T: Wipe> fmt::Debug for Secret<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([redacted])")
    }
}

/// Wipes the value. See [`Wipe`] for what that can and cannot do.
impl<T: Wipe> Drop for Secret<T> {
    fn drop(&mut self) {
        self.0.wipe();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_capacity_is_zeroed_in_place() {
        // S7
        let mut bytes = Vec::with_capacity(64);
        bytes.extend_from_slice(&[0xAA, 0xBB, 0xCC]);
        let pointer = bytes.as_ptr();
        let capacity = bytes.capacity();
        zero_whole_buffer(&mut bytes);
        // The length is now the whole capacity, so every byte of the
        // buffer can be read: all zero, and the buffer did not move.
        assert_eq!(bytes.len(), capacity);
        assert!(bytes.iter().all(|&byte| byte == 0));
        assert_eq!(bytes.as_ptr(), pointer);
        assert_eq!(bytes.capacity(), capacity);
    }

    #[test]
    fn a_full_vector_is_zeroed_in_place() {
        let mut bytes = vec![0xFFu8; 1000];
        let pointer = bytes.as_ptr();
        let capacity = bytes.capacity();
        zero_whole_buffer(&mut bytes);
        assert_eq!(bytes.len(), capacity);
        assert!(bytes.iter().all(|&byte| byte == 0));
        assert_eq!(bytes.as_ptr(), pointer);
    }

    #[test]
    fn drop_wipes_through_a_shared_view() {
        // A type that records what `wipe` saw, to prove `Drop` calls it.
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct Counted(Arc<AtomicUsize>);
        impl Wipe for Counted {
            fn wipe(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let wipes = Arc::new(AtomicUsize::new(0));
        let secret = Secret::new(Counted(Arc::clone(&wipes)));
        assert_eq!(wipes.load(Ordering::SeqCst), 0);
        drop(secret);
        assert_eq!(wipes.load(Ordering::SeqCst), 1);
    }
}
