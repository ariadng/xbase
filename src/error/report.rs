// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The report of an error, and the walk over its causes.

use std::error::Error as StdError;
use std::fmt;
use std::fmt::Write as _;

use super::{Attr, Error};
use crate::limits::{ERROR_FOREIGN_TEXT_BYTES, MAX_CAUSE_CHAIN};
use crate::util::escape::{Form, write_plain_escaped, write_text_escaped};

/// The report of an [`Error`], made by [`Error::report`]. It prints with
/// `{}` the same text that the error prints with `{:?}`:
///
/// ```text
/// decoding the key: invalid base64 character [xbase.base64.invalid_char, invalid_input] position=5
/// caused by: ...
/// caused by: ...
/// ```
///
/// # The form of a line
///
/// The first line is `text [code, kind] key=value ...`. Each cause gets
/// one line that starts with `caused by: `. A cause that is itself an
/// [`Error`] is printed in the form of the first line; any other cause
/// is its `Display` text. At most 32 causes are printed. There is no
/// line break at the end.
///
/// The parts are written so that data cannot imitate them:
///
/// - **The text** (the context frames and the message, as `{}` prints
///   them; or the text of a foreign cause) stands as it is when it holds
///   none of `[`, `]` and `=` and does not begin with `"`. Otherwise it
///   is put in double quotes, and `"` and `\` inside it are escaped. So
///   in a line that does not begin with `"`, the first `[` begins the
///   real code, and nothing before it looks like an attribute. In a line
///   that begins with `"`, the text ends at the first `"` that is not
///   part of an escape (read from the left, a backslash and the
///   character after it are one escape).
/// - **The code and the kind** follow in square brackets. A code holds
///   only lower-case letters, digits, `_` and `.`.
/// - **Attributes** follow as `key=value`. In a key, every byte outside
///   `A-Z a-z 0-9 _ . -` is written as `_`, and an empty key as `_`. A
///   number or a boolean stands bare; a text value is in double quotes
///   with `"` and `\` escaped.
/// - `(N causes dropped)` ends the first line when causes were dropped
///   at the depth cap of [`Error::with_source`].
/// - Nothing can start a new line: every line break in data is escaped.
///
/// # What is left out
///
/// - An error converted from a std error (`?` on an `io::Error`) has
///   the text of the std error as its message, and the std error as its
///   cause. The report prints that text once: the `caused by:` line that
///   would repeat it is left out. [`Error::chain`] and `source()` still
///   give the cause.
/// - The text of one foreign cause is cut at 8 192 bytes, with `…<cut>`
///   after it. When its `Display` returns an error, what it wrote is
///   kept and `<display failed>` is put after it.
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
///
/// // Text that could pass for a code or an attribute is put in quotes.
/// let forged = xbase::Error::invalid_input("app.a.b", "x [app.c.d, internal] position=1");
/// assert_eq!(
///     forged.report().to_string(),
///     "\"x [app.c.d, internal] position=1\" [app.a.b, invalid_input]"
/// );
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

/// Put after the text of a foreign error whose `Display` returned an
/// error.
const DISPLAY_FAILED: &str = "<display failed>";

/// Put after the text of a foreign error that was cut at its cap.
const CUT: &str = "…<cut>";

/// A `String` that takes text up to a number of bytes and then answers
/// every call with an error, so a `Display` that never stops writing
/// costs time but no memory.
struct CappedText {
    text: String,
    left: usize,
    cut: bool,
}

impl fmt::Write for CappedText {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if self.cut {
            return Err(fmt::Error);
        }
        let mut end = s.len().min(self.left);
        while !s.is_char_boundary(end) {
            end = end.saturating_sub(1);
        }
        let taken = s.get(..end).unwrap_or("");
        if self.text.try_reserve(taken.len()).is_err() {
            self.cut = true;
            return Err(fmt::Error);
        }
        self.text.push_str(taken);
        self.left = self.left.saturating_sub(taken.len());
        if taken.len() < s.len() {
            self.cut = true;
            return Err(fmt::Error);
        }
        Ok(())
    }
}

/// The `Display` text of a value that is not of this crate, as stored
/// text (not escaped), at most [`ERROR_FOREIGN_TEXT_BYTES`] long.
///
/// `to_string()` and `format!` panic when a `Display` returns an error;
/// this does not. What was written is kept, and a mark says what
/// happened: `…<cut>` at the cap, `<display failed>` after an error.
pub(super) fn foreign_text(value: &dyn fmt::Display) -> String {
    let mut out = CappedText {
        text: String::new(),
        left: ERROR_FOREIGN_TEXT_BYTES,
        cut: false,
    };
    let result = write!(out, "{value}");
    let mark = if out.cut {
        CUT
    } else if result.is_err() {
        DISPLAY_FAILED
    } else {
        ""
    };
    let mut text = out.text;
    // Without memory for the mark the text stays as it is.
    if text.try_reserve(mark.len()).is_ok() {
        text.push_str(mark);
    }
    text
}

/// True for a character that is part of the form of a report line.
fn is_structural(c: char) -> bool {
    matches!(c, '[' | ']' | '=')
}

/// True when a text must be put in quotes, so that it cannot pass for
/// the code or an attribute.
fn needs_quotes(text: &str) -> bool {
    text.starts_with('"') || text.contains(is_structural)
}

/// The same question for the one-line text of an error, asked of its
/// stored parts. Escaping adds none of the characters looked for, and
/// the text begins with the outermost frame, or else with the message.
fn line_needs_quotes(error: &Error) -> bool {
    let first = error.contexts().next().unwrap_or(&error.0.message);
    first.starts_with('"')
        || error.0.message.contains(is_structural)
        || error.contexts().any(|frame| frame.contains(is_structural))
}

/// Writes the whole report of `error`. No line break at the end.
pub(super) fn write_report(f: &mut fmt::Formatter<'_>, error: &Error) -> fmt::Result {
    write_summary(f, error, true)?;
    // An error converted from a std error says in its message what its
    // cause would say again.
    let mut skip = error.0.source_is_message;
    for cause in error.chain().skip(1) {
        let own = cause.downcast_ref::<Error>();
        let skip_this = skip;
        skip = own.is_some_and(|inner| inner.0.source_is_message);
        if skip_this {
            continue;
        }
        f.write_str("\ncaused by: ")?;
        match own {
            Some(inner) => write_summary(f, inner, false)?,
            None => {
                // A foreign error prints whatever it likes, and may fail.
                let text = foreign_text(&cause);
                if needs_quotes(&text) {
                    f.write_str("\"")?;
                    write_text_escaped(f, &text)?;
                    f.write_str("\"")?;
                } else {
                    write_plain_escaped(f, &text)?;
                }
            }
        }
    }
    Ok(())
}

/// Writes `text [code, kind] key=value ...` for one error. The count
/// of causes dropped at the depth cap is written for the first line of
/// a report only: every cause that stayed carries the same count, and
/// once is enough.
fn write_summary(f: &mut fmt::Formatter<'_>, error: &Error, first_line: bool) -> fmt::Result {
    let has_text = !error.0.message.is_empty() || !error.0.context.is_empty();
    if has_text {
        if line_needs_quotes(error) {
            f.write_str("\"")?;
            error.write_line(f, Some(Form::Text))?;
            f.write_str("\" ")?;
        } else {
            error.write_line(f, Some(Form::Plain))?;
            f.write_str(" ")?;
        }
    }
    f.write_str("[")?;
    write_plain_escaped(f, error.0.code)?;
    f.write_str(", ")?;
    f.write_str(error.0.kind.as_str())?;
    f.write_str("]")?;
    for (key, value) in error.attrs() {
        f.write_str(" ")?;
        write_key(f, key)?;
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
    if first_line && error.0.causes_dropped > 0 {
        write!(f, " ({} causes dropped)", error.0.causes_dropped)?;
    }
    Ok(())
}

/// Writes the key of an attribute: every byte outside `A-Z a-z 0-9 _ .
/// -` becomes `_`, and an empty key is `_`. A key is written in the
/// code, not taken from data; it is cleaned all the same, so that no
/// key can look like two attributes.
fn write_key(f: &mut fmt::Formatter<'_>, key: &str) -> fmt::Result {
    if key.is_empty() {
        return f.write_str("_");
    }
    for byte in key.bytes() {
        let shown = if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-') {
            char::from(byte)
        } else {
            '_'
        };
        f.write_char(shown)?;
    }
    Ok(())
}
