// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The padding rule of the base64 and base32 decoders.
//!
//! This module is private. The type is public as
//! `xbase::base64::Padding` and `xbase::base32::Padding`, which are the
//! same type.

/// What a decoder does about `=` padding at the end of the text.
///
/// Every preset uses `Required` or `Forbidden`, so that each byte string
/// has exactly one text. `Optional` is only reached through
/// `decode_padding`, by name.
///
/// # Examples
///
/// ```
/// use xbase::base64::{self, Padding};
///
/// let lenient = base64::STANDARD.decode_padding(Padding::Optional);
/// assert_ne!(lenient, base64::STANDARD);
///
/// // base64 and base32 share the type.
/// let same: xbase::base32::Padding = Padding::Required;
/// assert_eq!(same, Padding::Required);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Padding {
    /// The text must end in exactly the right number of `=`.
    Required,
    /// The text must hold no `=` at all.
    Forbidden,
    /// Either no padding, or complete and correct padding. Never a part
    /// of it. With this rule two texts decode to the same bytes, so
    /// compare decoded bytes, never text.
    Optional,
}
