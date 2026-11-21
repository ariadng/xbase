// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The report of an error, and the walk over its causes.

use std::error::Error as StdError;
use std::fmt;
use std::fmt::Write as _;

use super::{Attr, Error};
use crate::limits::MAX_CAUSE_CHAIN;
use crate::util::escape::{Form, escaped, write_plain_escaped, write_text_escaped};

/// The report of an [`Error`], made by [`Error::report`]. It prints with
/// `{}` the same text that the error prints with `{:?}`:
///
/// ```text
/// decoding the key: invalid base64 character [xbase.base64.invalid_char, invalid_input] position=5
/// caused by: ...
/// caused by: ...
/// ```
///
/// The first line holds the one-line text of the error, then the code and
/// the kind in square brackets, then the attributes as `key=value` (text
/// values in double quotes). Each cause gets one `caused by:` line; a
/// cause that is itself an [`Error`] is printed in the same form as the
/// first line. At most 32 causes are printed. There is no line break at
/// the end.
///
/// # Examples
///
/// ```
/// let error = xbase::Error::invalid_input("app.key.bad", "the key is not valid")
///     .with_attr("position", 5usize)
///     .context("decoding the key");
/// assert_eq!(
///     error.report().to_string(),
///     "decoding the key: the key is not valid [app.key.bad, invalid_input] position=5"
/// );
/// assert_eq!(format!("{:?}", error.report()), format!("{error:?}"));
/// ```
#[derive(Clone, Copy)]
pub struct Report<'a> {
    error: &'a Error,
}

impl<'a> Report<'a> {
    pub(super) fn new(error: &'a Error) -> Report<'a> {
        Report { error }
    }
}

impl fmt::Display for Report<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_report(f, self.error)
    }
}

/// The same text as `Display`.
impl fmt::Debug for Report<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_report(f, self.error)
    }
}

/// An iterator over an error and its causes, made by [`Error::chain`].
///
/// The first item is the error itself. It stops after 32 causes.
///
/// # Examples
///
/// ```
/// let error = xbase::Error::internal("app.a.b", "outer").with_source(std::fmt::Error);
/// assert_eq!(error.chain().count(), 2);
/// ```
#[derive(Clone)]
pub struct Chain<'a> {
    next: Option<&'a (dyn StdError + 'static)>,
    causes_left: usize,
}

impl<'a> Chain<'a> {
    pub(super) fn new(error: &'a Error) -> Chain<'a> {
        Chain {
            next: Some(error),
            causes_left: MAX_CAUSE_CHAIN,
        }
    }
}

impl<'a> Iterator for Chain<'a> {
    type Item = &'a (dyn StdError + 'static);

    fn next(&mut self) -> Option<Self::Item> {
        let current = self.next.take()?;
        if let Some(left) = self.causes_left.checked_sub(1) {
            self.causes_left = left;
            self.next = current.source();
        }
        Some(current)
    }
}

impl fmt::Debug for Chain<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Chain")
    }
}

/// Writes the whole report of `error`. No line break at the end.
pub(super) fn write_report(f: &mut fmt::Formatter<'_>, error: &Error) -> fmt::Result {
    write_summary(f, error)?;
    for cause in error.chain().skip(1) {
        f.write_str("\ncaused by: ")?;
        match cause.downcast_ref::<Error>() {
            Some(inner) => write_summary(f, inner)?,
            // A foreign error prints whatever it likes; escape all of it.
            None => write!(escaped(f, Form::Plain), "{cause}")?,
        }
    }
    Ok(())
}

/// Writes `text [code, kind] key=value ...` for one error.
fn write_summary(f: &mut fmt::Formatter<'_>, error: &Error) -> fmt::Result {
    let has_text = !error.0.message.is_empty() || !error.0.context.is_empty();
    if has_text {
        write!(f, "{error} ")?;
    }
    f.write_str("[")?;
    write_plain_escaped(f, error.0.code)?;
    f.write_str(", ")?;
    f.write_str(error.0.kind.as_str())?;
    f.write_str("]")?;
    for (key, value) in error.attrs() {
        f.write_str(" ")?;
        write_plain_escaped(f, key)?;
        f.write_str("=")?;
        match value {
            Attr::U64(number) => write!(f, "{number}")?,
            Attr::I64(number) => write!(f, "{number}")?,
            Attr::Bool(flag) => write!(f, "{flag}")?,
            Attr::Str(text) => {
                f.write_str("\"")?;
                write_text_escaped(f, text)?;
                f.write_str("\"")?;
            }
        }
    }
    Ok(())
}
