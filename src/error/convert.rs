// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Conversions from the error types of the standard library, so that `?`
//! works on them in a function that returns [`Result`](crate::Result).
//!
//! | From | Code | Kind |
//! |---|---|---|
//! | `std::io::Error` | `std.io` | from its `io::ErrorKind`, see below |
//! | `std::fmt::Error` | `std.fmt` | `Other` |
//! | `std::str::Utf8Error`, `std::string::FromUtf8Error` | `std.utf8` | `InvalidInput` |
//! | `std::num::ParseIntError` | `std.parse_int` | `InvalidInput` |
//! | `std::num::ParseFloatError` | `std.parse_float` | `InvalidInput` |
//! | `std::char::ParseCharError` | `std.parse_char` | `InvalidInput` |
//! | `std::num::TryFromIntError` | `std.int_conversion` | `InvalidInput` |
//! | `std::net::AddrParseError` | `std.addr_parse` | `InvalidInput` |
//! | `std::time::SystemTimeError` | `std.time` | `OutOfRange` |
//! | `std::collections::TryReserveError` | `std.alloc` | `OutOfMemory` |
//!
//! The message is the text of the std error, and the std error is kept as
//! the cause, for `source()`, [`Error::chain`] and
//! [`Error::find_source`]. One exception: a `FromUtf8Error` owns the bad
//! bytes, which could be a secret, so only its inner `Utf8Error` is kept.
//!
//! Because the message already is the text of the cause, the report
//! (`{:?}`) and the log sinks print that text once: they leave out the
//! cause line that would repeat it.
//!
//! An `io::Error` can carry a payload of any type
//! (`io::Error::other(x)`). When the `Display` of that payload returns
//! an error, the conversion does not panic: the message is what was
//! written, then `<display failed>`. The text taken from a std error is
//! cut at 8 192 bytes, with `…<cut>` after it.
//!
//! `io::ErrorKind` maps like this: `NotFound`, `PermissionDenied`,
//! `AlreadyExists`, `OutOfMemory` and `Unsupported` keep their names;
//! `TimedOut` is `Timeout`; `InvalidInput` is `InvalidArgument`;
//! `InvalidData` is `InvalidInput`; everything else is `Io`.

use std::error::Error as StdError;

use super::report::foreign_text;
use super::{Error, ErrorKind, codes};

/// The message is the text of `error`; `error` becomes the cause.
fn from_std<E>(kind: ErrorKind, code: &'static str, error: E) -> Error
where
    E: StdError + Send + Sync + 'static,
{
    // Not `to_string()`: that panics when a `Display` returns an error,
    // and the payload of an `io::Error` can be any type.
    let message = foreign_text(&error);
    Error::new(kind, code, message).with_source_as_message(error)
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Error {
        use std::io::ErrorKind as Io;
        let kind = match error.kind() {
            Io::NotFound => ErrorKind::NotFound,
            Io::PermissionDenied => ErrorKind::PermissionDenied,
            Io::AlreadyExists => ErrorKind::AlreadyExists,
            Io::TimedOut => ErrorKind::Timeout,
            Io::OutOfMemory => ErrorKind::OutOfMemory,
            Io::Unsupported => ErrorKind::Unsupported,
            Io::InvalidInput => ErrorKind::InvalidArgument,
            Io::InvalidData => ErrorKind::InvalidInput,
            _ => ErrorKind::Io,
        };
        from_std(kind, codes::STD_IO, error)
    }
}

impl From<std::fmt::Error> for Error {
    fn from(error: std::fmt::Error) -> Error {
        from_std(ErrorKind::Other, codes::STD_FMT, error)
    }
}

impl From<std::str::Utf8Error> for Error {
    fn from(error: std::str::Utf8Error) -> Error {
        from_std(ErrorKind::InvalidInput, codes::STD_UTF8, error)
    }
}

impl From<std::string::FromUtf8Error> for Error {
    fn from(error: std::string::FromUtf8Error) -> Error {
        // The bytes inside `error` are dropped here, on purpose.
        Error::from(error.utf8_error())
    }
}

impl From<std::num::ParseIntError> for Error {
    fn from(error: std::num::ParseIntError) -> Error {
        from_std(ErrorKind::InvalidInput, codes::STD_PARSE_INT, error)
    }
}

impl From<std::num::ParseFloatError> for Error {
    fn from(error: std::num::ParseFloatError) -> Error {
        from_std(ErrorKind::InvalidInput, codes::STD_PARSE_FLOAT, error)
    }
}

impl From<std::num::TryFromIntError> for Error {
    fn from(error: std::num::TryFromIntError) -> Error {
        from_std(ErrorKind::InvalidInput, codes::STD_INT_CONVERSION, error)
    }
}

impl From<std::time::SystemTimeError> for Error {
    fn from(error: std::time::SystemTimeError) -> Error {
        from_std(ErrorKind::OutOfRange, codes::STD_TIME, error)
    }
}

impl From<std::char::ParseCharError> for Error {
    fn from(error: std::char::ParseCharError) -> Error {
        from_std(ErrorKind::InvalidInput, codes::STD_PARSE_CHAR, error)
    }
}

impl From<std::net::AddrParseError> for Error {
    fn from(error: std::net::AddrParseError) -> Error {
        from_std(ErrorKind::InvalidInput, codes::STD_ADDR_PARSE, error)
    }
}

impl From<std::collections::TryReserveError> for Error {
    fn from(error: std::collections::TryReserveError) -> Error {
        from_std(ErrorKind::OutOfMemory, codes::STD_ALLOC, error)
    }
}
