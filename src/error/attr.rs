// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Attributes of an error.

use std::borrow::Cow;

/// A small typed value attached to an [`Error`](crate::Error) under a key,
/// such as a position, a length or a count.
///
/// Every unsigned integer type converts to `U64`, every signed one to
/// `I64`. A `usize` or `isize` that does not fit (no such platform exists
/// today) becomes the largest or smallest value.
///
/// # Examples
///
/// ```
/// use xbase::{Attr, Error};
///
/// let error = Error::invalid_input("app.a.b", "bad")
///     .with_attr("position", 7usize)
///     .with_attr("offset", -2i32)
///     .with_attr("strict", true)
///     .with_attr("field", "name");
///
/// assert_eq!(error.attr("position"), Some(&Attr::U64(7)));
/// assert_eq!(error.attr("offset"), Some(&Attr::I64(-2)));
/// assert_eq!(error.attr("strict"), Some(&Attr::Bool(true)));
/// assert_eq!(error.attr("field"), Some(&Attr::from("name")));
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Attr {
    /// An unsigned number.
    U64(u64),
    /// A signed number.
    I64(i64),
    /// A yes or no.
    Bool(bool),
    /// A short text.
    Str(Cow<'static, str>),
}

impl From<u8> for Attr {
    fn from(value: u8) -> Attr {
        Attr::U64(u64::from(value))
    }
}

impl From<u16> for Attr {
    fn from(value: u16) -> Attr {
        Attr::U64(u64::from(value))
    }
}

impl From<u32> for Attr {
    fn from(value: u32) -> Attr {
        Attr::U64(u64::from(value))
    }
}

impl From<u64> for Attr {
    fn from(value: u64) -> Attr {
        Attr::U64(value)
    }
}

impl From<usize> for Attr {
    fn from(value: usize) -> Attr {
        Attr::U64(u64::try_from(value).unwrap_or(u64::MAX))
    }
}

impl From<i8> for Attr {
    fn from(value: i8) -> Attr {
        Attr::I64(i64::from(value))
    }
}

impl From<i16> for Attr {
    fn from(value: i16) -> Attr {
        Attr::I64(i64::from(value))
    }
}

impl From<i32> for Attr {
    fn from(value: i32) -> Attr {
        Attr::I64(i64::from(value))
    }
}

impl From<i64> for Attr {
    fn from(value: i64) -> Attr {
        Attr::I64(value)
    }
}

impl From<isize> for Attr {
    fn from(value: isize) -> Attr {
        let fallback = if value < 0 { i64::MIN } else { i64::MAX };
        Attr::I64(i64::try_from(value).unwrap_or(fallback))
    }
}

impl From<bool> for Attr {
    fn from(value: bool) -> Attr {
        Attr::Bool(value)
    }
}

impl From<&'static str> for Attr {
    fn from(value: &'static str) -> Attr {
        Attr::Str(Cow::Borrowed(value))
    }
}

impl From<String> for Attr {
    fn from(value: String) -> Attr {
        Attr::Str(Cow::Owned(value))
    }
}
