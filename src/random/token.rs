// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Random tokens as text.

use crate::base64;
use crate::error::Result;
use crate::hex;
use crate::secret::Wipe;

/// That many random bytes from the operating system, as URL-safe base64
/// text without padding: the characters `A-Z`, `a-z`, `0-9`, `-` and
/// `_`.
///
/// **Use 16 bytes or more; 32 for secrets that live long.** 16 bytes
/// give 22 characters, 32 bytes give 43. A token is a secret: do not log
/// it, and compare it with [`ct::eq`](crate::ct::eq), not with `==`.
///
/// `token(0)` is an empty string; the random source is still checked,
/// so the call fails wherever a call for real bytes would fail.
///
/// The bytes the text was made from are wiped before the call returns.
/// The text itself is the caller's to guard.
///
/// # Errors
///
/// The `xbase.random.*` codes when the source fails (always
/// `xbase.random.unsupported` on Windows and wasm);
/// `xbase.encoding.too_long` when the text would be longer than a
/// string can be, and `xbase.alloc.failed` when the memory for `bytes`
/// bytes is refused. Both are found before the random source is asked.
///
/// What holds, exactly: a size that overflows and a reservation that
/// the allocator refuses come back as these errors. With no memory left
/// at all (not even for the small error value), or on a system that
/// hands out more memory than it has (Linux with overcommit, a
/// container with a memory limit), the program can still be stopped by
/// the system: there a very large request is granted and the program
/// is killed later, when the memory is written. Do not pass a length
/// that comes from outside without a limit of your own.
///
/// # Examples
///
/// ```
/// # #[cfg(unix)]
/// # fn main() -> xbase::Result<()> {
/// use xbase::{ct, random};
///
/// let session = random::token(32)?;
/// assert_eq!(session.len(), 43);
///
/// // Compare tokens in constant time.
/// let presented = session.clone();
/// assert!(ct::eq(session.as_bytes(), presented.as_bytes()));
///
/// assert!(random::token(usize::MAX).is_err());
/// # Ok(())
/// # }
/// # #[cfg(not(unix))]
/// # fn main() {}
/// ```
pub fn token(bytes: usize) -> Result<String> {
    // The length of the text is checked before any memory is asked for.
    base64::URL_SAFE_NO_PAD.encoded_len(bytes)?;
    random_text(bytes, |raw| base64::URL_SAFE_NO_PAD.encode(raw))
}

/// That many random bytes from the operating system, as lower-case hex
/// text: two characters of `0-9`, `a-f` for each byte.
///
/// **Use 16 bytes or more; 32 for secrets that live long.** A token is
/// a secret: do not log it, and compare it with
/// [`ct::eq`](crate::ct::eq), not with `==`.
///
/// `token_hex(0)` is an empty string; the random source is still
/// checked, so the call fails wherever a call for real bytes would fail.
///
/// The bytes the text was made from are wiped before the call returns.
///
/// # Errors
///
/// As [`token`].
///
/// # Examples
///
/// ```
/// # #[cfg(unix)]
/// # fn main() -> xbase::Result<()> {
/// use xbase::random;
///
/// let key_id = random::token_hex(16)?;
/// assert_eq!(key_id.len(), 32);
/// assert!(key_id.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')));
/// # Ok(())
/// # }
/// # #[cfg(not(unix))]
/// # fn main() {}
/// ```
pub fn token_hex(bytes: usize) -> Result<String> {
    hex::encoded_len(bytes)?;
    random_text(bytes, |raw| hex::LOWER.encode(raw))
}

/// Draws `bytes` random bytes, writes them as text with `encode`, and
/// wipes the bytes, whether `encode` worked or not.
///
/// The source is asked for every length, also 0. When the draw fails
/// there is nothing to wipe: `bytes` zeroes its buffer itself.
fn random_text(bytes: usize, encode: impl FnOnce(&[u8]) -> Result<String>) -> Result<String> {
    let mut raw = super::bytes(bytes)?;
    let text = encode(&raw);
    raw.wipe();
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{Error, codes};
    use std::cell::Cell;

    #[cfg(unix)]
    #[test]
    fn the_bytes_are_the_ones_in_the_text() {
        let seen = Cell::new(Vec::new());
        let text = random_text(24, |raw| {
            seen.set(raw.to_vec());
            hex::LOWER.encode(raw)
        })
        .unwrap();
        let raw = seen.take();
        assert_eq!(raw.len(), 24);
        assert_eq!(hex::decode(&text).unwrap(), raw);
    }

    #[cfg(unix)]
    #[test]
    fn an_encoder_error_comes_back() {
        let error =
            random_text(8, |_| Err(Error::internal(codes::INTERNAL, "made up"))).unwrap_err();
        assert_eq!(error.message(), "made up");
    }

    #[cfg(not(unix))]
    #[test]
    fn no_source_no_token_for_any_length() {
        for bytes in [0, 1, 32] {
            assert_eq!(token(bytes).unwrap_err().code(), "xbase.random.unsupported");
            assert_eq!(
                token_hex(bytes).unwrap_err().code(),
                "xbase.random.unsupported"
            );
        }
    }
}
