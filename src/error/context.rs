// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `.context(..)` on a `Result`.

use std::borrow::Cow;

use super::{Error, Result};

/// Adds a context frame to the error of a `Result`.
///
/// It is implemented for every `Result<T, E>` whose error converts into
/// [`Error`], so one call both converts the error and says what was being
/// done. An `Ok` value passes through untouched.
///
/// # Examples
///
/// ```
/// use xbase::{Context, ErrorKind, Result};
///
/// fn port(text: &str) -> Result<u16> {
///     text.parse::<u16>().context("reading the port")
/// }
///
/// assert_eq!(port("8080")?, 8080);
///
/// let error = port("eighty").unwrap_err();
/// assert_eq!(error.kind(), ErrorKind::InvalidInput);
/// assert_eq!(error.code(), "std.parse_int");
/// assert!(error.to_string().starts_with("reading the port: "));
/// # Ok::<(), xbase::Error>(())
/// ```
pub trait Context<T> {
    /// Converts the error into [`Error`] and adds a context frame.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Context;
    ///
    /// let result: Result<u8, std::fmt::Error> = Err(std::fmt::Error);
    /// let error = result.context("writing the header").unwrap_err();
    /// assert!(error.to_string().starts_with("writing the header: "));
    /// ```
    fn context(self, context: impl Into<Cow<'static, str>>) -> Result<T>;

    /// As [`context`](Context::context), but the text is made only when
    /// there is an error. Use it when making the text costs something.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Context;
    ///
    /// let name = "users";
    /// let result: Result<u8, std::fmt::Error> = Err(std::fmt::Error);
    /// let error = result.with_context(|| format!("writing table {name}")).unwrap_err();
    /// assert!(error.to_string().starts_with("writing table users: "));
    /// ```
    fn with_context<C: Into<Cow<'static, str>>>(self, f: impl FnOnce() -> C) -> Result<T>;
}

impl<T, E: Into<Error>> Context<T> for core::result::Result<T, E> {
    fn context(self, context: impl Into<Cow<'static, str>>) -> Result<T> {
        match self {
            Ok(value) => Ok(value),
            Err(error) => Err(error.into().context(context)),
        }
    }

    fn with_context<C: Into<Cow<'static, str>>>(self, f: impl FnOnce() -> C) -> Result<T> {
        match self {
            Ok(value) => Ok(value),
            Err(error) => Err(error.into().context(f())),
        }
    }
}
