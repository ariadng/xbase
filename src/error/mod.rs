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
//!   The exact form, and why data cannot imitate its parts, is written
//!   down at [`Report`].
//!
//! Control characters, characters that change the direction of text and
//! the invisible characters listed below are escaped in all of these, so
//! an error can never start a new line or reorder what a reader sees.
//! [`Error::message`] returns the stored text unchanged.
//!
//! # The escape set
//!
//! One rule serves error texts and log lines: **every character that
//! prints as nothing, or as a blank that is not the plain space, or that
//! changes the layout of the text around it, is escaped.** Rust's
//! standard library has no tables of character categories, so the set
//! is a fixed list of ranges, taken from **Unicode 16.0**:
//!
//! - the controls: U+0000 to U+001F, U+007F to U+009F;
//! - the line and paragraph separators, U+2028 and U+2029;
//! - the direction controls: U+061C, U+200E, U+200F, U+202A to U+202E,
//!   U+2066 to U+2069;
//! - the other format characters: U+00AD, U+0600 to U+0605, U+06DD,
//!   U+070F, U+0890, U+0891, U+08E2, U+180E, U+200B to U+200D, U+2060
//!   to U+2064, U+206A to U+206F, U+FEFF, U+FFF9 to U+FFFB, U+110BD,
//!   U+110CD, U+13430 to U+1343F, U+1BCA0 to U+1BCA3, U+1D173 to
//!   U+1D17A;
//! - every space but the plain one: U+00A0, U+1680, U+2000 to U+200A,
//!   U+202F, U+205F, U+3000;
//! - the variation selectors: U+180B to U+180D, U+180F, U+FE00 to
//!   U+FE0F, U+E0100 to U+E01EF;
//! - other characters that print as nothing or as a blank: U+034F,
//!   U+115F, U+1160, U+17B4, U+17B5, U+2065, U+2800, U+3164, U+FFA0,
//!   U+FFF0 to U+FFF8;
//! - the tag block and the reserved code points after it, U+E0000 to
//!   U+E0FFF;
//! - the non-characters: U+FDD0 to U+FDEF, and the last two code points
//!   of every plane (U+FFFE, U+FFFF, U+1FFFE, ... U+10FFFF).
//!
//! An emoji that carries a variation selector or a joiner therefore
//! shows an escape in an error text or a log line. That was decided on
//! purpose: an escaped character in such a text harms nothing, and two
//! different values must not look the same.
//!
//! **The limits of the list.** It is fixed in the code: a format or
//! invisible character that a later version of Unicode adds is not
//! escaped until the list is brought up to date. Not escaped, and so
//! written as they are: private-use characters, code points that are
//! not assigned and not named above, U+FFFC, combining marks, and
//! letters that look like other letters. None of these can break a
//! line or change the direction of text.
//!
//! # Foreign code inside an error
//!
//! A cause can be of any type, and so can the payload of a converted
//! `std::io::Error`. Their `Display` and `Drop` are code that xbase does
//! not control:
//!
//! - When such a `Display` **returns an error**, xbase never turns that
//!   into a panic. The text written so far is kept and `<display failed>`
//!   is put after it. The text of one foreign error is cut at 8 192
//!   bytes, with `…<cut>` after it.
//! - When such a `Display` or `Drop` **panics**, the panic passes through
//!   the method of [`Error`] that called it: `{:?}`, [`Error::report`],
//!   a conversion with `?` (`From<std::io::Error>` takes the text of the
//!   payload), dropping the error. The rule is: xbase never turns an
//!   `Err` into a panic, and a panic raised inside code of the caller
//!   belongs to the caller. xbase does not catch it there, because the
//!   one place that catches panics is the log call. Inside a log call
//!   it is caught, like every panic there: the record is lost and
//!   counted in `log::stats().sink_panics`. `Display` of the [`Error`]
//!   itself (`{}`, `to_string()`) prints no cause and so runs no foreign
//!   code.
//!
//! # Long chains
//!
//! An error may be the cause of the next one any number of times (a
//! retry loop that wraps the last failure). Dropping, cloning and
//! printing such a chain use a fixed amount of stack, whatever its
//! length. At most 1 024 causes are kept below one error: when
//! [`Error::with_source`] is given an error that already has that many,
//! the deepest ones are dropped, down to the nearest 512, and counted,
//! and the report says `(N causes dropped)`. (When a clone still holds
//! a part of the chain, that part cannot be changed and the cut is made
//! above it.)
//!
//! **Wrappers of the standard library.** An [`Error`] that is given to
//! [`Error::with_source`] inside a `Box`, inside an `Arc`, as an
//! `Arc<dyn std::error::Error + Send + Sync>`, or as the payload of a
//! `std::io::Error` (`io::Error::other(error)`) is taken out of the
//! wrapper and stored as a direct cause. The same is done when `?`
//! converts such an `io::Error`. So the cap and the drop without
//! recursion hold for chains built through these wrappers too. What a
//! caller can see of it: `source()` of the result is the [`Error`], not
//! the `Box`, the `Arc` or the `io::Error`. An `Arc<Error>` that is also
//! held elsewhere is not taken apart; a clone of the error becomes the
//! cause (a clone shares the causes below it).
//!
//! **The limit that remains.** Any other type that holds an error
//! inside itself is dropped by its own code, one level of the stack per
//! level of nesting: a wrapper type of your own, a wrapper around a
//! wrapper (`Box<Box<Error>>`, `Box<Arc<Error>>`, an `Arc<dyn Error>`
//! that holds a `Box<Error>`), and an [`Error`] that is not `Send +
//! Sync`-erased in one of the four ways above. xbase can neither count
//! nor unroll what is inside a type it does not know. Some thousands of
//! levels of such nesting overflow a small stack when the chain is
//! dropped.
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
//! chain is walked for at most 32 causes, and at most 1 024 causes are
//! kept.

use std::any::Any;
use std::borrow::Cow;
use std::error::Error as StdError;
use std::fmt;
use std::sync::Arc;

use crate::limits::{
    CAUSE_DEPTH_AFTER_CUT, ECHO_MAX_CHARS, MAX_ATTRS, MAX_CAUSE_DEPTH, MAX_CONTEXT_FRAMES,
};
use crate::util::escape::{Form, write_escaped, write_plain_escaped};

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
/// No method of `Error` panics by itself, and none turns an `Err`
/// returned by the `Display` of a cause into a panic. A cause is code of
/// the caller, though: when its `Display` or its `Drop` panics, that
/// panic passes through the method that ran it. See
/// [Foreign code inside an error](self#foreign-code-inside-an-error).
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
    /// The message is the text of the cause: this error was converted
    /// from a std error. Printing both would say the same thing twice.
    source_is_message: bool,
    /// How many causes are below this error, as far as it can be
    /// counted: a cause that is an [`Error`] counts itself and its own
    /// number, a foreign cause counts as one.
    cause_depth: u32,
    /// Causes that were dropped below this error at the depth cap.
    causes_dropped: u32,
}

/// The type of a stored cause.
type Cause = Arc<dyn StdError + Send + Sync + 'static>;

/// The cause as an [`Error`] that may be changed: only when it is one,
/// and no clone shares it.
fn own_error_mut(cause: &mut Cause) -> Option<&mut Error> {
    let cause: &mut (dyn StdError + Send + Sync + 'static) = Arc::get_mut(cause)?;
    cause.downcast_mut::<Error>()
}

/// Takes the value out of `slot` when its type is `T`.
///
/// This is how a generic value is looked at by type in safe Rust: the
/// slot is seen as `dyn Any` and asked whether it is an `Option<T>`.
fn take_as<E: 'static, T: 'static>(slot: &mut Option<E>) -> Option<T> {
    let any: &mut dyn Any = slot;
    any.downcast_mut::<Option<T>>().and_then(Option::take)
}

/// Makes the stored cause from what `with_source` was given.
///
/// An [`Error`] of this crate that comes inside one of the wrappers of
/// the standard library is taken out of the wrapper and stored as a
/// direct cause, so that the cap on the depth of a chain and the drop
/// without recursion hold for it (finding S1 of the security review):
///
/// - `Box<Error>`: the error inside;
/// - `Arc<Error>`: the error inside when nothing else holds the `Arc`,
///   or else a clone of it (a clone shares the causes below it);
/// - `Arc<dyn std::error::Error + Send + Sync>`: stored as it is, with
///   no second `Arc` around it;
/// - `std::io::Error` that carries an [`Error`]: converted as `?` would
///   convert it, which takes the inner error out (see
///   `error/convert.rs`).
///
/// Every other type is stored as it is given.
fn into_cause<E>(source: E) -> Cause
where
    E: StdError + Send + Sync + 'static,
{
    let mut slot = Some(source);
    if let Some(boxed) = take_as::<E, Box<Error>>(&mut slot) {
        return Arc::new(*boxed);
    }
    if let Some(shared) = take_as::<E, Arc<Error>>(&mut slot) {
        return Arc::new(Arc::try_unwrap(shared).unwrap_or_else(|shared| (*shared).clone()));
    }
    if let Some(cause) = take_as::<E, Cause>(&mut slot) {
        return cause;
    }
    if let Some(io) = take_as::<E, std::io::Error>(&mut slot) {
        return if convert::carries_own_error(&io) {
            Arc::new(Error::from(io))
        } else {
            Arc::new(io)
        };
    }
    match slot {
        Some(source) => Arc::new(source),
        // Cannot happen: each branch above that empties the slot returns.
        None => Arc::new(crate::util::internal("the cause of an error was lost")),
    }
}

/// Lets go of the cause chain without recursion.
///
/// Left to itself, dropping an error drops its cause, which drops its
/// cause, and so on: one level of the stack per cause, and a long chain
/// overflows the stack. Here each cause that is an [`Error`] held by
/// nobody else has its own cause taken out before it is dropped, so the
/// chain is walked in a loop. A cause that a clone still holds is left
/// alone; its last holder unrolls it the same way.
impl Drop for Inner {
    fn drop(&mut self) {
        let mut next = self.source.take();
        while let Some(mut cause) = next {
            next = match own_error_mut(&mut cause) {
                Some(error) => error.0.source.take(),
                None => None,
            };
        }
    }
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
            source_is_message: false,
            cause_depth: 0,
            causes_dropped: 0,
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
    /// An [`Error`] that comes inside a `Box`, an `Arc`, an `Arc<dyn
    /// std::error::Error + Send + Sync>` or a `std::io::Error` is taken
    /// out of the wrapper and becomes the direct cause; see "Long
    /// chains" in the docs of [`crate::error`](mod@crate::error). Every other type is
    /// stored as it is given.
    ///
    /// At most 1 024 causes are kept below one error. When `source` is
    /// an [`Error`] that already has that many, its deepest causes are
    /// dropped, down to the nearest 512, and counted; the report then
    /// says `(N causes dropped)`. The nearest causes, the ones a report
    /// shows, always stay.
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
    pub fn with_source(self, source: impl StdError + Send + Sync + 'static) -> Error {
        self.with_cause(into_cause(source))
    }

    /// Stores a cause as it is given, and counts the causes below it.
    fn with_cause(mut self, mut source: Cause) -> Error {
        let mut depth = 1u32;
        let mut dropped = 0u32;
        if let Some(cause) = own_error_mut(&mut source) {
            // Nothing else holds this cause, so it can be changed.
            if cause.0.cause_depth >= MAX_CAUSE_DEPTH {
                cause.trim_causes(CAUSE_DEPTH_AFTER_CUT);
            }
            depth = cause.0.cause_depth.saturating_add(1);
            dropped = cause.0.causes_dropped;
        } else if let Some(cause) = source.downcast_ref::<Error>() {
            // A cause that is shared (it came in as an `Arc` that
            // someone else holds too) cannot be cut. It is counted.
            depth = cause.0.cause_depth.saturating_add(1);
            dropped = cause.0.causes_dropped;
        }
        self.0.source = Some(source);
        self.0.source_is_message = false;
        self.0.cause_depth = depth;
        self.0.causes_dropped = dropped;
        self
    }

    /// As [`with_source`](Error::with_source), for a cause that is
    /// stored as it is, with no look inside it.
    pub(crate) fn with_plain_source(self, source: impl StdError + Send + Sync + 'static) -> Error {
        self.with_cause(Arc::new(source))
    }

    /// As [`with_source`](Error::with_source), for a std error whose
    /// text is already the message of this error. Reports and log lines
    /// then print the text once.
    pub(crate) fn with_source_as_message(
        self,
        source: impl StdError + Send + Sync + 'static,
    ) -> Error {
        let mut error = self.with_plain_source(source);
        error.0.source_is_message = true;
        error
    }

    /// As [`with_source_as_message`](Error::with_source_as_message),
    /// for a cause that is an [`Error`]: it is counted and, when it is
    /// too deep, cut, like every cause of that kind.
    pub(crate) fn with_error_as_message(self, source: Error) -> Error {
        let mut error = self.with_cause(Arc::new(source));
        error.0.source_is_message = true;
        error
    }

    /// True when the message of this error is the text of its cause, so
    /// that whoever prints both leaves the cause out.
    pub(crate) fn message_repeats_cause(&self) -> bool {
        self.0.source_is_message
    }

    /// The cause as an [`Error`] that may be changed.
    fn own_cause_mut(&mut self) -> Option<&mut Error> {
        own_error_mut(self.0.source.as_mut()?)
    }

    /// Cuts the cause chain so that at most `keep` causes stay below
    /// this error, and counts the ones that went, on this error and on
    /// every cause that stays.
    ///
    /// The cut is made `keep` levels down. When the walk meets a cause
    /// that a clone shares, or one that is not an [`Error`], before
    /// that, the cut is made there: such a cause cannot be changed.
    fn trim_causes(&mut self, keep: u32) {
        let before = self.0.cause_depth;
        // How far down the chain can be changed.
        let mut reach = 0u32;
        let mut level: &mut Error = self;
        while reach < keep {
            match level.own_cause_mut() {
                Some(next) => {
                    level = next;
                    reach = reach.saturating_add(1);
                }
                None => break,
            }
        }
        // Walk again: every level above the cut gets its new depth and
        // the count of what went from below it. Then cut below the last.
        let cut = before.saturating_sub(reach);
        let mut level: &mut Error = self;
        let mut below = reach;
        while below > 0 {
            level.0.cause_depth = below;
            level.0.causes_dropped = level.0.causes_dropped.saturating_add(cut);
            let Some(next) = level.own_cause_mut() else {
                // The first walk came this far, so this one does too.
                return;
            };
            level = next;
            below = below.saturating_sub(1);
        }
        level.0.source = None;
        level.0.source_is_message = false;
        level.0.cause_depth = 0;
        level.0.causes_dropped = level.0.causes_dropped.saturating_add(cut);
    }

    /// Writes the one-line text: the frames, outermost first, then the
    /// message, joined by `": "`, then the count of dropped frames.
    /// With a form each piece is escaped; without one it is written as
    /// stored, for a writer that escapes by itself.
    pub(crate) fn write_line(&self, out: &mut dyn fmt::Write, form: Option<Form>) -> fmt::Result {
        let piece = |mut out: &mut dyn fmt::Write, text: &str| match form {
            Some(form) => write_escaped(&mut out, text, form),
            None => out.write_str(text),
        };
        let mut first = true;
        for frame in self.contexts() {
            if !first {
                out.write_str(": ")?;
            }
            piece(out, frame)?;
            first = false;
        }
        if !self.0.message.is_empty() {
            if !first {
                out.write_str(": ")?;
            }
            piece(out, &self.0.message)?;
        }
        if self.0.context_dropped > 0 {
            write!(out, " ({} more)", self.0.context_dropped)?;
        }
        Ok(())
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
    /// Printing the report (and `{:?}`) runs the `Display` of every
    /// cause that is not an [`Error`]. A `Display` that returns an error
    /// gives `<display failed>`; a `Display` that **panics** is not
    /// caught, and the panic passes through to the caller. See "Foreign
    /// code inside an error" in the docs of [`crate::error`](mod@crate::error).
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
        self.write_line(f, Some(Form::Plain))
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

    /// A chain of `depth` errors below one, built without `with_source`,
    /// so that the depth cap does not come into it.
    fn raw_chain(depth: usize) -> Error {
        let mut error = Error::new(ErrorKind::Other, "a.b", "root");
        for _ in 0..depth {
            let mut next = Error::new(ErrorKind::Other, "a.b", "level");
            next.0.source = Some(Arc::new(error));
            error = next;
        }
        error
    }

    /// Runs `work` on a thread with a stack of 128 KiB.
    fn on_a_small_stack(work: impl FnOnce() + Send + 'static) {
        std::thread::Builder::new()
            .stack_size(128 * 1024)
            .spawn(work)
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn a_chain_of_a_million_is_dropped_without_recursion() {
        // Finding B4 of the wave 1 review. With the recursive drop this
        // overflows the stack and the test run is killed.
        on_a_small_stack(|| {
            let error = raw_chain(1_000_000);
            assert_eq!(error.chain().count(), 33);
            assert_eq!(error.to_string(), "level");
            assert!(error.find_source::<std::io::Error>().is_none());
            assert_eq!(format!("{error:?}").lines().count(), 33);
            let copy = error.clone();
            drop(error);
            drop(copy);
        });
    }

    #[test]
    fn a_shared_chain_is_dropped_without_recursion_by_its_last_holder() {
        on_a_small_stack(|| {
            let error = raw_chain(300_000);
            let first = error.clone();
            let second = first.clone();
            drop(error);
            drop(first);
            assert_eq!(second.chain().count(), 33);
            drop(second);
        });
    }

    #[test]
    fn dropping_a_chain_drops_every_cause_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        #[derive(Debug)]
        struct Counted;
        impl fmt::Display for Counted {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("counted")
            }
        }
        impl StdError for Counted {}
        impl Drop for Counted {
            fn drop(&mut self) {
                DROPS.fetch_add(1, Ordering::SeqCst);
            }
        }
        let mut error = Error::new(ErrorKind::Other, "a.b", "root").with_source(Counted);
        for _ in 0..10 {
            error = Error::new(ErrorKind::Other, "a.b", "level").with_source(error);
        }
        let copy = error.clone();
        drop(error);
        assert_eq!(DROPS.load(Ordering::SeqCst), 0);
        drop(copy);
        assert_eq!(DROPS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_depth_is_counted_and_capped() {
        let foreign = Error::new(ErrorKind::Other, "a.b", "m").with_source(std::fmt::Error);
        assert_eq!(foreign.0.cause_depth, 1);
        let mut error = Error::new(ErrorKind::Other, "a.b", "root");
        assert_eq!(error.0.cause_depth, 0);
        for round in 1..=MAX_CAUSE_DEPTH {
            error = Error::new(ErrorKind::Other, "a.b", "level").with_source(error);
            assert_eq!(error.0.cause_depth, round);
            assert_eq!(error.0.causes_dropped, 0);
        }
        // One more: the chain is cut to 512 below the cause, 513 below
        // the new error, and 512 causes are counted as dropped.
        error = Error::new(ErrorKind::Other, "a.b", "top").with_source(error);
        assert_eq!(error.0.cause_depth, CAUSE_DEPTH_AFTER_CUT + 1);
        assert_eq!(
            error.0.causes_dropped,
            MAX_CAUSE_DEPTH - CAUSE_DEPTH_AFTER_CUT
        );
        let mut real = 0u32;
        let mut cause = StdError::source(&error);
        while let Some(current) = cause {
            real += 1;
            let own = current.downcast_ref::<Error>().unwrap();
            assert_eq!(own.0.cause_depth, error.0.cause_depth - real);
            cause = current.source();
        }
        assert_eq!(real, CAUSE_DEPTH_AFTER_CUT + 1);
        // Every cause that stayed knows how many went from below it.
        let mut cause = StdError::source(&error);
        while let Some(current) = cause {
            let own = current.downcast_ref::<Error>().unwrap();
            assert_eq!(
                own.0.causes_dropped,
                MAX_CAUSE_DEPTH - CAUSE_DEPTH_AFTER_CUT
            );
            cause = current.source();
        }
        // A new cause replaces the count with its own.
        let error = error.with_source(std::fmt::Error);
        assert_eq!((error.0.cause_depth, error.0.causes_dropped), (1, 0));
    }

    #[test]
    fn a_part_of_the_chain_that_a_clone_holds_is_cut_off_whole() {
        // The cause 10 levels down is shared with a clone, so it cannot
        // be changed; the cut is made above it.
        let mut error = Error::new(ErrorKind::Other, "a.b", "root");
        let mut held = None;
        for round in 1..=MAX_CAUSE_DEPTH {
            error = Error::new(ErrorKind::Other, "a.b", "level").with_source(error);
            if round == MAX_CAUSE_DEPTH - 10 {
                held = Some(error.clone());
            }
        }
        let error = Error::new(ErrorKind::Other, "a.b", "top").with_source(error);
        assert_eq!(error.0.cause_depth, 11);
        assert_eq!(error.0.causes_dropped, MAX_CAUSE_DEPTH - 10);
        assert_eq!(error.chain().count(), 12);
        // The clone still has all of its own chain.
        assert_eq!(held.unwrap().0.cause_depth, MAX_CAUSE_DEPTH - 10);
    }

    #[test]
    fn the_dropped_cause_counter_saturates() {
        let mut error = Error::new(ErrorKind::Other, "a.b", "root");
        for _ in 0..MAX_CAUSE_DEPTH {
            error = Error::new(ErrorKind::Other, "a.b", "level").with_source(error);
        }
        error.0.causes_dropped = u32::MAX - 3;
        let error = Error::new(ErrorKind::Other, "a.b", "top").with_source(error);
        assert_eq!(error.0.causes_dropped, u32::MAX);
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
