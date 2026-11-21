// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The one error type of the library family.
//!
//! An [`Error`] holds:
//!
//! - a **kind** ([`ErrorKind`]): one of a few general classes, to branch on;
//! - a **code**: a stable text such as `xbase.base64.invalid_char`, the
//!   exact identity of the failure, for logs, tests and metrics;
//! - a **message** in plain words;
//! - **context frames** added on the way up (`"decoding the key"`);
//! - small typed **attributes** (`position = 5`);
//! - an optional **cause**, another error.
//!
//! # Codes
//!
//! A code has the form `library.area.name`: two or more parts joined by
//! `.`, each part a lower-case letter followed by lower-case letters,
//! digits or `_`, 64 bytes at most. The first part is the name of the
//! library. xbase owns `xbase.` and `std.`. The codes of xbase are the
//! constants of [`codes`].
//!
//! A library of the family declares its own codes as plain constants:
//!
//! ```
//! use xbase::{Error, ErrorKind};
//!
//! const DEPTH: &str = "xdata.json.depth";
//!
//! fn too_deep(depth: usize) -> Error {
//!     Error::new(ErrorKind::LimitExceeded, DEPTH, "the JSON value is nested too deep")
//!         .with_attr("depth", depth)
//! }
//!
//! assert!(xbase::error::is_valid_code(DEPTH));
//! assert_eq!(too_deep(900).code(), DEPTH);
//! ```
//!
//! # What is printed
//!
//! - `{}` prints one line: the context frames, outermost first, then the
//!   message, joined by `": "`. The cause is not printed.
//! - `{:?}` and [`Error::report`] print the report: that line, the code
//!   and the kind, the attributes, and one `caused by:` line per cause.
//!
//! Control characters, characters that change the direction of text and
//! invisible characters are escaped in all of these, so an error can never
//! start a new line or reorder what a reader sees. [`Error::message`]
//! returns the stored text unchanged.
//!
//! # Secrets
//!
//! Errors made by xbase carry positions, lengths and counts, never bytes
//! of the input. Keep it so in your own errors when the input may be a
//! secret. [`echo`] is there for input that is not secret.
//!
//! # Caps
//!
//! An error keeps at most 32 context frames and 16 attributes. The cause
//! chain is walked for at most 32 causes.

use std::borrow::Cow;
use std::error::Error as StdError;
use std::fmt;
use std::sync::Arc;

use crate::limits::{ECHO_MAX_CHARS, MAX_ATTRS, MAX_CONTEXT_FRAMES};
use crate::util::escape::write_plain_escaped;

mod attr;
mod code;
mod context;
mod convert;
mod kind;
mod report;

pub use attr::Attr;
pub use code::{codes, is_valid_code};
pub use context::Context;
pub use kind::ErrorKind;
pub use report::{Chain, Report};

/// `Result` with [`Error`] as the error type.
///
/// # Examples
///
/// ```
/// fn half(n: u32) -> xbase::Result<u32> {
///     if n % 2 == 0 {
///         Ok(n / 2)
///     } else {
///         Err(xbase::Error::invalid_argument("app.half.odd", "the number is odd"))
///     }
/// }
///
/// assert_eq!(half(8)?, 4);
/// assert!(half(7).is_err());
/// # Ok::<(), xbase::Error>(())
/// ```
pub type Result<T, E = Error> = core::result::Result<T, E>;

/// The error type shared by every library of the family.
///
/// It is one pointer wide, `Send + Sync + 'static` and `Clone`. See the
/// [module documentation](self) for what it holds and how it prints.
///
/// # Examples
///
/// ```
/// use xbase::{Error, ErrorKind};
///
/// let error = Error::new(ErrorKind::NotFound, "app.user.missing", "no such user")
///     .with_attr("id", 42u32)
///     .context("loading the profile");
///
/// assert_eq!(error.kind(), ErrorKind::NotFound);
/// assert_eq!(error.code(), "app.user.missing");
/// assert_eq!(error.to_string(), "loading the profile: no such user");
/// assert_eq!(
///     format!("{error:?}"),
///     "loading the profile: no such user [app.user.missing, not_found] id=42"
/// );
/// ```
#[derive(Clone)]
pub struct Error(Box<Inner>);

#[derive(Clone)]
struct Inner {
    kind: ErrorKind,
    code: &'static str,
    message: Cow<'static, str>,
    /// Innermost first; printed outermost first.
    context: Vec<Cow<'static, str>>,
    /// Frames that came after the cap was reached.
    context_dropped: u32,
    attrs: Vec<(&'static str, Attr)>,
    source: Option<Arc<dyn StdError + Send + Sync + 'static>>,
}

impl Error {
    /// Makes an error from a kind, a code and a message.
    ///
    /// A message given as a `&'static str` is stored without a copy.
    ///
    /// The code is checked against the rules of [`is_valid_code`]. A code
    /// that breaks them is replaced by `xbase.error.bad_code`, and the
    /// first 64 bytes of the given text are kept, escaped, as the
    /// attribute `bad_code`. This function never panics.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::{Error, ErrorKind};
    ///
    /// let error = Error::new(ErrorKind::Timeout, "app.db.timeout", "the database did not answer");
    /// assert_eq!(error.kind(), ErrorKind::Timeout);
    /// assert_eq!(error.code(), "app.db.timeout");
    /// assert_eq!(error.message(), "the database did not answer");
    ///
    /// let bad = Error::new(ErrorKind::Other, "Not A Code", "x");
    /// assert_eq!(bad.code(), "xbase.error.bad_code");
    /// ```
    pub fn new(
        kind: ErrorKind,
        code: &'static str,
        message: impl Into<Cow<'static, str>>,
    ) -> Error {
        let mut inner = Inner {
            kind,
            code,
            message: message.into(),
            context: Vec::new(),
            context_dropped: 0,
            attrs: Vec::new(),
            source: None,
        };
        if !is_valid_code(code) {
            inner.code = codes::ERROR_BAD_CODE;
            inner.attrs.push((
                "bad_code",
                Attr::Str(Cow::Owned(code::escaped_bad_code(code))),
            ));
        }
        Error(Box::new(inner))
    }

    /// Makes an error of kind [`ErrorKind::InvalidInput`]: data from
    /// outside is malformed.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::{Error, ErrorKind};
    ///
    /// let error = Error::invalid_input("app.config.syntax", "the file is not valid");
    /// assert!(error.is(ErrorKind::InvalidInput));
    /// ```
    pub fn invalid_input(code: &'static str, message: impl Into<Cow<'static, str>>) -> Error {
        Error::new(ErrorKind::InvalidInput, code, message)
    }

    /// Makes an error of kind [`ErrorKind::InvalidArgument`]: the caller
    /// passed a wrong parameter.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::{Error, ErrorKind};
    ///
    /// let error = Error::invalid_argument("app.page.zero", "the page size is zero");
    /// assert!(error.is(ErrorKind::InvalidArgument));
    /// ```
    pub fn invalid_argument(code: &'static str, message: impl Into<Cow<'static, str>>) -> Error {
        Error::new(ErrorKind::InvalidArgument, code, message)
    }

    /// Makes an error of kind [`ErrorKind::OutOfRange`]: a number is
    /// outside what can be represented.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::{Error, ErrorKind};
    ///
    /// let error = Error::out_of_range("app.year.range", "the year does not fit");
    /// assert!(error.is(ErrorKind::OutOfRange));
    /// ```
    pub fn out_of_range(code: &'static str, message: impl Into<Cow<'static, str>>) -> Error {
        Error::new(ErrorKind::OutOfRange, code, message)
    }

    /// Makes an error of kind [`ErrorKind::Unsupported`]: not available
    /// on this platform or in this build.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::{Error, ErrorKind};
    ///
    /// let error = Error::unsupported("app.gpu.none", "no graphics device");
    /// assert!(error.is(ErrorKind::Unsupported));
    /// ```
    pub fn unsupported(code: &'static str, message: impl Into<Cow<'static, str>>) -> Error {
        Error::new(ErrorKind::Unsupported, code, message)
    }

    /// Makes an error of kind [`ErrorKind::Internal`]: a bug in the
    /// library, a state that should not be reachable.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::{Error, ErrorKind};
    ///
    /// let error = Error::internal("app.internal", "the index is past the end");
    /// assert!(error.is(ErrorKind::Internal));
    /// ```
    pub fn internal(code: &'static str, message: impl Into<Cow<'static, str>>) -> Error {
        Error::new(ErrorKind::Internal, code, message)
    }

    /// The general class of the failure. Branch on this.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::{Error, ErrorKind};
    ///
    /// let error = Error::invalid_input("app.a.b", "bad");
    /// assert_eq!(error.kind(), ErrorKind::InvalidInput);
    /// ```
    pub fn kind(&self) -> ErrorKind {
        self.0.kind
    }

    /// The stable code: the exact identity of the failure.
    ///
    /// # Examples
    ///
    /// ```
    /// let error = xbase::Error::invalid_input("app.a.b", "bad");
    /// assert_eq!(error.code(), "app.a.b");
    /// ```
    pub fn code(&self) -> &'static str {
        self.0.code
    }

    /// The message, exactly as it was given. It is not escaped.
    ///
    /// # Examples
    ///
    /// ```
    /// let error = xbase::Error::invalid_input("app.a.b", "bad\ninput");
    /// assert_eq!(error.message(), "bad\ninput");
    /// assert_eq!(error.to_string(), "bad\\ninput");
    /// ```
    pub fn message(&self) -> &str {
        &self.0.message
    }

    /// True when the error is of the given kind.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::{Error, ErrorKind};
    ///
    /// let error = Error::unsupported("app.a.b", "not here");
    /// assert!(error.is(ErrorKind::Unsupported));
    /// assert!(!error.is(ErrorKind::Io));
    /// ```
    pub fn is(&self, kind: ErrorKind) -> bool {
        self.0.kind == kind
    }

    /// True when the error carries exactly the given code.
    ///
    /// # Examples
    ///
    /// ```
    /// let error = xbase::Error::invalid_input("app.a.b", "bad");
    /// assert!(error.has_code("app.a.b"));
    /// assert!(!error.has_code("app.a"));
    /// ```
    pub fn has_code(&self, code: &str) -> bool {
        self.0.code == code
    }

    /// Adds a context frame: what was being done when the error came up.
    ///
    /// Frames print outermost first. An error keeps 32 frames; frames
    /// added after that are dropped and counted, and `{}` then ends in
    /// `(N more)`.
    ///
    /// # Examples
    ///
    /// ```
    /// let error = xbase::Error::invalid_input("app.key.bad", "the key is not valid")
    ///     .context("decoding the key")
    ///     .context("starting the server");
    /// assert_eq!(
    ///     error.to_string(),
    ///     "starting the server: decoding the key: the key is not valid"
    /// );
    /// ```
    #[must_use]
    pub fn context(mut self, context: impl Into<Cow<'static, str>>) -> Error {
        if self.0.context.len() < MAX_CONTEXT_FRAMES {
            self.0.context.push(context.into());
        } else {
            self.0.context_dropped = self.0.context_dropped.saturating_add(1);
        }
        self
    }

    /// Sets the cause of this error. A second call replaces the first.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::error::Error as _;
    ///
    /// let cause = std::io::Error::other("the disk is gone");
    /// let error = xbase::Error::internal("app.store.failed", "saving failed").with_source(cause);
    /// assert_eq!(error.source().map(|e| e.to_string()), Some("the disk is gone".to_string()));
    /// ```
    #[must_use]
    pub fn with_source(mut self, source: impl StdError + Send + Sync + 'static) -> Error {
        self.0.source = Some(Arc::new(source));
        self
    }

    /// Sets a small typed attribute, such as a position or a length.
    ///
    /// Setting a key again replaces its value. An error keeps 16
    /// attributes; a new key past that is dropped.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::{Attr, Error};
    ///
    /// let error = Error::invalid_input("app.text.bad", "bad character").with_attr("position", 5usize);
    /// assert_eq!(error.attr("position"), Some(&Attr::U64(5)));
    /// assert_eq!(error.position(), Some(5));
    /// ```
    #[must_use]
    pub fn with_attr(mut self, key: &'static str, value: impl Into<Attr>) -> Error {
        let value = value.into();
        if let Some(slot) = self.0.attrs.iter_mut().find(|(k, _)| *k == key) {
            slot.1 = value;
        } else if self.0.attrs.len() < MAX_ATTRS {
            self.0.attrs.push((key, value));
        }
        self
    }

    /// The context frames, outermost first. They are not escaped.
    ///
    /// # Examples
    ///
    /// ```
    /// let error = xbase::Error::invalid_input("app.a.b", "bad").context("inner").context("outer");
    /// let frames: Vec<&str> = error.contexts().collect();
    /// assert_eq!(frames, ["outer", "inner"]);
    /// ```
    pub fn contexts(&self) -> impl Iterator<Item = &str> {
        self.0.context.iter().rev().map(|frame| frame.as_ref())
    }

    /// The attribute with the given key, if there is one.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::{Attr, Error};
    ///
    /// let error = Error::invalid_input("app.a.b", "bad").with_attr("ok", true);
    /// assert_eq!(error.attr("ok"), Some(&Attr::Bool(true)));
    /// assert_eq!(error.attr("other"), None);
    /// ```
    pub fn attr(&self, key: &str) -> Option<&Attr> {
        self.0
            .attrs
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, value)| value)
    }

    /// Every attribute, in the order the keys were first set.
    ///
    /// # Examples
    ///
    /// ```
    /// let error = xbase::Error::invalid_input("app.a.b", "bad")
    ///     .with_attr("needed", 8usize)
    ///     .with_attr("got", 3usize);
    /// let keys: Vec<&str> = error.attrs().map(|(key, _)| key).collect();
    /// assert_eq!(keys, ["needed", "got"]);
    /// ```
    pub fn attrs(&self) -> impl Iterator<Item = (&'static str, &Attr)> {
        self.0.attrs.iter().map(|(key, value)| (*key, value))
    }

    /// The attribute `position`, when it is an unsigned number.
    ///
    /// The decoders and parsers of xbase set it to the byte position of
    /// the first bad character.
    ///
    /// # Examples
    ///
    /// ```
    /// let error = xbase::Error::invalid_input("app.a.b", "bad").with_attr("position", 17u64);
    /// assert_eq!(error.position(), Some(17));
    ///
    /// let other = xbase::Error::invalid_input("app.a.b", "bad").with_attr("position", "start");
    /// assert_eq!(other.position(), None);
    /// ```
    pub fn position(&self) -> Option<u64> {
        match self.attr("position") {
            Some(Attr::U64(position)) => Some(*position),
            _ => None,
        }
    }

    /// This error, then its cause, then the cause of that, and so on.
    ///
    /// At most 32 causes are walked, so a cause that points back at
    /// itself cannot make this run for ever.
    ///
    /// # Examples
    ///
    /// ```
    /// let cause = std::io::Error::other("the disk is gone");
    /// let error = xbase::Error::internal("app.store.failed", "saving failed").with_source(cause);
    /// let texts: Vec<String> = error.chain().map(|e| e.to_string()).collect();
    /// assert_eq!(texts, ["saving failed", "the disk is gone"]);
    /// ```
    pub fn chain(&self) -> Chain<'_> {
        Chain::new(self)
    }

    /// The last error of [`chain`](Error::chain): the first thing that
    /// went wrong. It is this error itself when there is no cause.
    ///
    /// # Examples
    ///
    /// ```
    /// let cause = std::io::Error::other("the disk is gone");
    /// let error = xbase::Error::internal("app.store.failed", "saving failed").with_source(cause);
    /// assert_eq!(error.root_cause().to_string(), "the disk is gone");
    /// ```
    pub fn root_cause(&self) -> &(dyn StdError + 'static) {
        self.chain().last().unwrap_or(self)
    }

    /// The first cause of the given type, at any depth up to 32.
    ///
    /// The error itself is not looked at, only its causes.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Error;
    ///
    /// let cause = std::io::Error::other("the disk is gone");
    /// let error = Error::internal("app.store.failed", "saving failed").with_source(cause);
    /// assert!(error.find_source::<std::io::Error>().is_some());
    /// assert!(error.find_source::<std::fmt::Error>().is_none());
    /// ```
    pub fn find_source<T: StdError + 'static>(&self) -> Option<&T> {
        self.chain()
            .skip(1)
            .find_map(|cause| cause.downcast_ref::<T>())
    }

    /// The report: the same text as `{:?}`, as a value that prints with
    /// `{}`. Use it when a program prints its errors itself.
    ///
    /// # Examples
    ///
    /// ```
    /// let cause = std::io::Error::other("the disk is gone");
    /// let error = xbase::Error::internal("app.store.failed", "saving failed")
    ///     .with_source(cause)
    ///     .context("closing the session");
    /// assert_eq!(
    ///     error.report().to_string(),
    ///     "closing the session: saving failed [app.store.failed, internal]\n\
    ///      caused by: the disk is gone"
    /// );
    /// ```
    pub fn report(&self) -> Report<'_> {
        Report::new(self)
    }
}

/// One line: the context frames, outermost first, then the message,
/// joined by `": "`. Unsafe characters are escaped. The cause is not
/// printed; use `{:?}` or [`Error::report`] for that.
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for frame in self.contexts() {
            if !first {
                f.write_str(": ")?;
            }
            write_plain_escaped(f, frame)?;
            first = false;
        }
        if !self.0.message.is_empty() {
            if !first {
                f.write_str(": ")?;
            }
            write_plain_escaped(f, &self.0.message)?;
        }
        if self.0.context_dropped > 0 {
            write!(f, " ({} more)", self.0.context_dropped)?;
        }
        Ok(())
    }
}

/// The report, as [`Error::report`] prints it. This is what
/// `fn main() -> Result<()>` and a failed test show.
impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        report::write_report(f, self)
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match &self.0.source {
            Some(source) => Some(&**source),
            None => None,
        }
    }
}

/// Cuts text to at most 120 characters and escapes it, so it can be put
/// into an error message.
///
/// Control characters, characters that change the direction of text and
/// invisible characters are escaped (`\n`, `\u{202e}`, ...), and so is
/// the backslash. The cut is made on a character border.
///
/// **Do not use it for input that may be a secret** (a key, a token, a
/// password): the text ends up in error messages and from there in logs.
/// It is meant for file names, field names and the like.
///
/// # Examples
///
/// ```
/// use xbase::error::echo;
///
/// assert_eq!(echo("config.toml"), "config.toml");
/// assert_eq!(echo("two\nlines"), "two\\nlines");
/// assert_eq!(echo(&"x".repeat(500)).len(), 120);
/// ```
pub fn echo(input: &str) -> String {
    let end = input
        .char_indices()
        .nth(ECHO_MAX_CHARS)
        .map_or(input.len(), |(index, _)| index);
    let kept = input.get(..end).unwrap_or(input);
    let mut out = String::new();
    // Writing into a `String` cannot fail.
    let _ = write_plain_escaped(&mut out, kept);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_is_one_pointer_wide() {
        // E16
        assert_eq!(size_of::<Error>(), size_of::<usize>());
        assert_eq!(size_of::<Result<()>>(), size_of::<usize>());
    }

    #[test]
    fn a_static_message_is_borrowed() {
        // E1
        let error = Error::new(ErrorKind::Other, "a.b", "static text");
        assert!(matches!(error.0.message, Cow::Borrowed("static text")));
        let owned = Error::new(ErrorKind::Other, "a.b", String::from("owned text"));
        assert!(matches!(owned.0.message, Cow::Owned(_)));
    }

    #[test]
    fn frames_past_the_cap_use_no_memory() {
        // E5
        let mut error = Error::new(ErrorKind::Other, "a.b", "m");
        for _ in 0..1_000 {
            error = error.context("frame");
        }
        assert_eq!(error.0.context.len(), MAX_CONTEXT_FRAMES);
        assert!(error.0.context.capacity() <= 64);
        assert_eq!(error.0.context_dropped, 968);
    }

    #[test]
    fn the_dropped_counter_saturates() {
        let mut error = Error::new(ErrorKind::Other, "a.b", "m");
        error.0.context_dropped = u32::MAX;
        for _ in 0..40 {
            error = error.context("frame");
        }
        assert_eq!(error.0.context_dropped, u32::MAX);
    }

    #[test]
    fn a_clone_shares_the_cause() {
        // E14
        let error = Error::new(ErrorKind::Other, "a.b", "m").with_source(std::fmt::Error);
        let copy = error.clone();
        match (&error.0.source, &copy.0.source) {
            (Some(a), Some(b)) => assert!(Arc::ptr_eq(a, b)),
            _ => panic!("both must have a cause"),
        }
    }
}
