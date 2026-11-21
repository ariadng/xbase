// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The kinds of error.

use std::fmt;

/// The general class of an [`Error`](crate::Error). Branch on this.
///
/// Kinds are few and stable. The exact identity of a failure is its code,
/// see [`Error::code`](crate::Error::code). New kinds may be added, so a
/// `match` needs a `_` arm.
///
/// # Examples
///
/// ```
/// use xbase::{Error, ErrorKind};
///
/// let error = Error::new(ErrorKind::NotFound, "app.file.missing", "no such file");
/// match error.kind() {
///     ErrorKind::NotFound => {}
///     other => panic!("not expected: {other}"),
/// }
/// assert_eq!(ErrorKind::NotFound.as_str(), "not_found");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// Data from outside is malformed (bad base64, bad UUID text).
    InvalidInput,
    /// The caller passed a wrong parameter (empty range, buffer too small).
    InvalidArgument,
    /// A number is outside what can be represented.
    OutOfRange,
    /// A documented cap was hit (size overflow, too many fields).
    LimitExceeded,
    /// The thing asked for does not exist.
    NotFound,
    /// The thing to create is already there.
    AlreadyExists,
    /// The caller is not allowed to do this.
    PermissionDenied,
    /// Not available on this platform or in this build.
    Unsupported,
    /// A needed resource cannot be used now (random source missing).
    Unavailable,
    /// The work took too long.
    Timeout,
    /// Any other failure of reading or writing.
    Io,
    /// A counter or an ID space ran out.
    Exhausted,
    /// An allocation was refused.
    OutOfMemory,
    /// The work was stopped on request.
    Cancelled,
    /// A bug in the library: a state that should not be reachable.
    Internal,
    /// Anything else.
    Other,
}

impl ErrorKind {
    /// The machine name of the kind: lower case, words joined by `_`.
    /// These sixteen texts are stable.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::ErrorKind;
    ///
    /// assert_eq!(ErrorKind::InvalidInput.as_str(), "invalid_input");
    /// assert_eq!(ErrorKind::Io.as_str(), "io");
    /// ```
    pub const fn as_str(self) -> &'static str {
        match self {
            ErrorKind::InvalidInput => "invalid_input",
            ErrorKind::InvalidArgument => "invalid_argument",
            ErrorKind::OutOfRange => "out_of_range",
            ErrorKind::LimitExceeded => "limit_exceeded",
            ErrorKind::NotFound => "not_found",
            ErrorKind::AlreadyExists => "already_exists",
            ErrorKind::PermissionDenied => "permission_denied",
            ErrorKind::Unsupported => "unsupported",
            ErrorKind::Unavailable => "unavailable",
            ErrorKind::Timeout => "timeout",
            ErrorKind::Io => "io",
            ErrorKind::Exhausted => "exhausted",
            ErrorKind::OutOfMemory => "out_of_memory",
            ErrorKind::Cancelled => "cancelled",
            ErrorKind::Internal => "internal",
            ErrorKind::Other => "other",
        }
    }
}

/// The same text as [`ErrorKind::as_str`].
impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
