// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Building one output line from a record: escaping, caps, key cleaning,
//! the duplicate-key rule, redaction.
//!
//! The text, JSON and memory sinks all call [`build_line`]. It promises,
//! for every record whatever its data:
//!
//! - the result is exactly one line: one `\n`, at the end;
//! - no character of the escape set (`util::escape`) is in it raw;
//! - a JSON line is one valid JSON object with no key twice;
//! - the line is at most 65 536 bytes long, the `\n` counted;
//! - the memory used is bounded by a constant, also when a `Display`
//!   value tries to write without end.
//!
//! # How the caps work together
//!
//! 1. **What is counted.** A cap on a message, a target or a value
//!    counts the bytes the text takes *in the line*, that is after it is
//!    escaped: a line feed counts 2 (`\n`), U+0001 counts 5 in a text
//!    line (`\u{1}`) and 6 in a JSON line (`\u0001`). A text is cut on a
//!    character border so that the escaped form of what is kept fits the
//!    cap, and `…[cut]` is put after it, inside the quotes. The mark and
//!    the quotes are not counted. A text whose escaped form is exactly
//!    the cap is whole. So data cannot make a text longer than its cap
//!    by being made of characters that grow when escaped.
//! 2. **Message:** 8 192 bytes. **Target:** 2 048 bytes. **Key:** 64
//!    bytes before escaping, cut without a mark; a number added to make
//!    a key unique (`_2`) stays inside the 64 bytes.
//! 3. **Value:** `max_value_bytes` (2 048 unless set; 0 to 65 536). It
//!    applies to text, to bytes (counted as hex digits, cut between two
//!    bytes), to `Display` and `Debug` values and to errors. An error has
//!    one budget for its message and all its causes together; the text
//!    in which the budget ends gets the mark and later causes are left
//!    out. In a JSON line the member names and the punctuation of the
//!    error object are not counted; they are under 300 bytes. `null`,
//!    booleans, numbers and `[redacted]` are never cut.
//! 4. **Fields:** the first 64 are looked at.
//! 5. **Line:** the level, the time, the target and the message always
//!    fit (their caps make sure of it, see `HEAD_MAX_BYTES` below).
//!    Fields are tried one by one, in the order given. A field that
//!    would push the line past its limit is left out **whole**, and only
//!    that field: the fields after it are still tried, each by itself.
//!    So a field is lost only when the line has no room for that very
//!    field, never because an earlier one was too long. A line is never
//!    cut inside a field, so no quote is left open and no escape is
//!    torn.
//! 6. **`fields_dropped`:** when any field was left out, by rule 4 or
//!    rule 5, the line ends with `fields_dropped=N`, where N counts both.
//!    The last 64 bytes of a line are kept free for it, so it always
//!    fits. A field of the record with that name is renamed like one
//!    named `level`.
//!
//! What this gives against data chosen by an attacker: with the default
//! value cap one field takes at most about 2 700 bytes of a line and
//! the head at most 10 384, so the first 20 fields of a record always
//! fit, whatever is in them and in the message. Past that a line can
//! fill up, and then later fields are lost unless they are small enough
//! for the room that is left. Put the fields that matter first.
//!
//! A `Display` or `Debug` value writes through [`Capped`], which takes
//! text only up to the cap, then answers every further call with an
//! error. A value that goes on writing after the error gets nothing
//! stored.
//!
//! # One escape per string
//!
//! Every text is escaped exactly once, by [`Capped`], on its way into
//! the line. An [`Error`] of this crate escapes its own `Display`
//! output, so it is not printed with `{}` here: its frames and its
//! message are written as stored. A JSON reader therefore gets back the
//! message as it was given.

use std::fmt::{self, Write as _};
use std::io::Write;
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use super::level::Level;
use super::record::Record;
use super::redact::Redact;
use super::value::{Field, Value};
use crate::error::{Error, ErrorKind, Result, codes};
use crate::limits::{
    LOG_DEFAULT_VALUE_BYTES, LOG_MAX_FIELDS, LOG_MAX_KEY_BYTES, LOG_MAX_LINE_BYTES,
    LOG_MAX_MESSAGE_BYTES, LOG_MAX_VALUE_BYTES, LOG_MAX_WRITE_INTERRUPTS, MAX_CAUSE_CHAIN,
};
use crate::util::alphabet::HEX_LOWER;
use crate::util::civil::rfc3339_millis;
use crate::util::escape::{Form, escaped_len, write_escaped};
use crate::util::internal;

/// Put after a text that was cut at a cap.
const CUT_MARK: &str = "…[cut]";

/// Put after what a `Display` or `Debug` value wrote before it failed.
const FORMAT_ERROR_MARK: &str = "[format error]";

/// Written in place of a hidden value.
const REDACTED: &str = "[redacted]";

/// The key of the count of fields that were left out.
const FIELDS_DROPPED_KEY: &str = "fields_dropped";

/// Keys a field of a record cannot have, because the line itself uses
/// them.
const RESERVED_KEYS: [&str; 5] = ["ts", "level", "target", "msg", FIELDS_DROPPED_KEY];

/// The longest target, in bytes, before it is cut.
const TARGET_MAX_BYTES: usize = LOG_DEFAULT_VALUE_BYTES;

/// Bytes kept free at the end of a line for `fields_dropped` with the
/// largest count, the closing brace and the line break.
const TAIL_RESERVE: usize = 64;

/// The length a line may have after its last field.
const FIELD_LIMIT: usize = LOG_MAX_LINE_BYTES.saturating_sub(TAIL_RESERVE);

/// The most bytes a line can hold before its first field: the fixed
/// parts (under 128 bytes), and the target and the message, each at its
/// cap (which counts escaped bytes) and with a cut mark.
const HEAD_MAX_BYTES: usize = 128usize
    .saturating_add(TARGET_MAX_BYTES)
    .saturating_add(LOG_MAX_MESSAGE_BYTES)
    .saturating_add(CUT_MARK.len().saturating_mul(2));

/// The caps on target and message leave room for the head of every
/// line. If a cap is ever raised past that, the array has the wrong
/// length and the build stops here.
const _: [(); 1] = [(); (HEAD_MAX_BYTES <= FIELD_LIMIT) as usize];

/// A value is fed to the escaper in pieces of this size (before
/// escaping), so the length of the line is looked at often enough.
const CHUNK_BYTES: usize = 1_024;

/// The two line formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineFormat {
    /// `2026-11-21T15:36:02.123Z WARN  audit "login failed" user=alice`
    Text,
    /// `{"ts":"...","level":"warn","target":"audit","msg":"login failed","user":"alice"}`
    Json,
}

impl LineFormat {
    /// The escaped form that goes with the format.
    fn form(self) -> Form {
        match self {
            LineFormat::Text => Form::Text,
            LineFormat::Json => Form::Json,
        }
    }
}

/// What a sink was told about its lines.
#[derive(Debug, Clone)]
pub(crate) struct LineOptions {
    /// Write the time of the record. Default `true`.
    pub(crate) timestamps: bool,
    /// The clock a sink was given with `.clock(..)`, for tests. `None`
    /// (the default) means: print the time the record carries.
    pub(crate) clock: Option<fn() -> SystemTime>,
    /// Which keys are hidden.
    pub(crate) redact: Redact,
    /// The longest value in bytes. Default 2 048, at most 65 536.
    pub(crate) max_value_bytes: usize,
}

impl LineOptions {
    /// The defaults.
    pub(crate) fn new() -> LineOptions {
        LineOptions {
            timestamps: true,
            clock: None,
            redact: Redact::new(),
            max_value_bytes: LOG_DEFAULT_VALUE_BYTES,
        }
    }

    /// The time to print for a record: from the clock the sink was
    /// given, or else the time the record carries.
    pub(crate) fn time_of(&self, record: &Record<'_>) -> SystemTime {
        match self.clock {
            Some(clock) => clock(),
            None => record.time(),
        }
    }

    /// Sets the value cap, held to 65 536 bytes at most. There is no
    /// lower limit: with 0, every value that is not empty is only the
    /// cut mark.
    pub(crate) fn set_max_value_bytes(&mut self, max: usize) {
        self.max_value_bytes = max.min(LOG_MAX_VALUE_BYTES);
    }

    /// Adds words to the redaction list, in lower case.
    pub(crate) fn add_redacted_words(&mut self, words: &[&str]) {
        for word in words {
            self.redact.extra_words.push(word.to_lowercase());
        }
    }
}

/// A `String` that grows only through `try_reserve`. When memory is
/// refused it remembers that and takes nothing more.
struct Buf {
    text: String,
    failed: bool,
}

impl Buf {
    fn new() -> Buf {
        Buf {
            text: String::new(),
            failed: false,
        }
    }

    fn len(&self) -> usize {
        self.text.len()
    }

    fn clear(&mut self) {
        self.text.clear();
    }

    fn push_char(&mut self, c: char) -> fmt::Result {
        self.write_str(c.encode_utf8(&mut [0u8; 4]))
    }
}

impl fmt::Write for Buf {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if self.failed {
            return Err(fmt::Error);
        }
        if self.text.try_reserve(s.len()).is_err() {
            self.failed = true;
            return Err(fmt::Error);
        }
        self.text.push_str(s);
        Ok(())
    }
}

/// Splits `s` at the last character border at or before `max` bytes.
fn split_floor(s: &str, max: usize) -> (&str, &str) {
    if s.len() <= max {
        return (s, "");
    }
    let mut at = max;
    while !s.is_char_boundary(at) {
        at = at.saturating_sub(1);
    }
    s.split_at_checked(at).unwrap_or((s, ""))
}

/// Splits `s` at the last character border where the escaped form of
/// the first part is at most `max` bytes. Also gives that escaped
/// length.
fn split_escaped_floor(s: &str, max: usize, form: Form) -> (&str, &str, usize) {
    let mut used = 0usize;
    for (index, c) in s.char_indices() {
        let next = used.saturating_add(escaped_len(c, form));
        if next > max {
            let (taken, refused) = s.split_at_checked(index).unwrap_or((s, ""));
            return (taken, refused, used);
        }
        used = next;
    }
    (s, "", used)
}

/// True for a byte that a text line may show outside quotes.
fn is_bare_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'/' | b'@' | b'+' | b'-')
}

/// True for a byte that a key of a text line may hold.
fn is_key_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-')
}

/// The writer every untrusted text goes through on its way into a line.
///
/// It escapes what it is given, counts the bytes after escaping, and
/// stops for good at the cap (`cut`) or when the line has become longer
/// than any line may be (`over`). After that every call returns an error
/// and stores nothing, so a value that never stops writing costs time
/// but no memory.
struct Capped<'a> {
    out: &'a mut Buf,
    form: Form,
    /// Bytes still taken, counted as the line holds them: escaped.
    left: usize,
    /// The cap was reached and text was refused.
    cut: bool,
    /// The line grew past the longest line there is.
    over: bool,
    /// Every byte so far may stand outside quotes in a text line.
    bare: bool,
    /// At least one byte was taken.
    wrote: bool,
}

impl<'a> Capped<'a> {
    fn new(out: &'a mut Buf, form: Form, cap: usize) -> Capped<'a> {
        Capped {
            out,
            form,
            left: cap,
            cut: false,
            over: false,
            bare: true,
            wrote: false,
        }
    }

    /// Ends one text: puts the cut mark or the format-error mark after
    /// it when one is due. `result` is what the formatting returned.
    /// Gives `true` when a mark was written.
    fn close(&mut self, result: fmt::Result) -> core::result::Result<bool, fmt::Error> {
        if self.out.failed {
            return Err(fmt::Error);
        }
        if self.over {
            // The field is thrown away by the caller; add nothing.
            return Ok(true);
        }
        if self.cut {
            self.out.write_str(CUT_MARK)?;
            return Ok(true);
        }
        if result.is_err() {
            self.out.write_str(FORMAT_ERROR_MARK)?;
            return Ok(true);
        }
        Ok(false)
    }
}

impl fmt::Write for Capped<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if self.cut || self.over {
            return Err(fmt::Error);
        }
        let (taken, refused, used) = split_escaped_floor(s, self.left, self.form);
        self.left = self.left.saturating_sub(used);
        if !taken.is_empty() {
            self.wrote = true;
            self.bare = self.bare && taken.bytes().all(is_bare_byte);
        }
        let mut rest = taken;
        while !rest.is_empty() {
            let (chunk, tail) = split_floor(rest, CHUNK_BYTES);
            if chunk.is_empty() {
                // Cannot happen: a character is at most 4 bytes.
                return Err(fmt::Error);
            }
            write_escaped(self.out, chunk, self.form)?;
            rest = tail;
            // The longest line there is, not `FIELD_LIMIT`: a value that
            // ends up bare has its opening quote taken away again, and
            // may then just fit. Whether the field stays is decided
            // when it is complete.
            if self.out.len() > LOG_MAX_LINE_BYTES {
                self.over = true;
                return Err(fmt::Error);
            }
        }
        if !refused.is_empty() {
            self.cut = true;
            return Err(fmt::Error);
        }
        Ok(())
    }
}

/// Whether a text may stand without quotes in a text line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Quotes {
    /// Always quoted: the message.
    Always,
    /// Bare when it is not empty, holds only bare bytes and carries no
    /// mark; quoted otherwise. JSON quotes everything.
    WhenNeeded,
}

/// Writes one text of untrusted content: escaped, capped and quoted.
/// `fill` writes the content into the capped writer; what it returns
/// only decides whether the format-error mark is added.
fn write_string(
    out: &mut Buf,
    format: LineFormat,
    cap: usize,
    quotes: Quotes,
    fill: impl FnOnce(&mut Capped<'_>) -> fmt::Result,
) -> fmt::Result {
    let start = out.len();
    out.write_str("\"")?;
    let mut capped = Capped::new(out, format.form(), cap);
    let result = fill(&mut capped);
    let marked = capped.close(result)?;
    let bare = capped.bare && capped.wrote && !marked;
    if bare && format == LineFormat::Text && quotes == Quotes::WhenNeeded {
        // Nothing was escaped, so dropping the opening quote leaves the
        // text as it was given.
        if out.text.get(start..).is_some_and(|s| s.starts_with('"')) {
            out.text.remove(start);
        }
        Ok(())
    } else {
        out.write_str("\"")
    }
}

/// True when `error` is an [`Error`] of this crate whose message is
/// the text of its cause (it was converted from a std error).
fn repeats_cause(error: &(dyn std::error::Error + 'static)) -> bool {
    error
        .downcast_ref::<Error>()
        .is_some_and(Error::message_repeats_cause)
}

/// The causes of an error that a line shows: at most 32, so a chain
/// that loops ends. A cause whose text is the message of the error
/// above it is left out, so that nothing is said twice.
fn causes<'a>(
    error: &'a (dyn std::error::Error + 'static),
) -> impl Iterator<Item = &'a (dyn std::error::Error + 'static)> {
    let mut skip = repeats_cause(error);
    let mut next = error.source();
    core::iter::from_fn(move || {
        let mut current = next?;
        if core::mem::take(&mut skip) {
            current = current.source()?;
        }
        skip = repeats_cause(current);
        next = current.source();
        Some(current)
    })
    .take(MAX_CAUSE_CHAIN)
}

/// Writes the text of one error of a chain into the capped writer,
/// which escapes it. An [`Error`] of this crate is written from its
/// stored parts: its `Display` output is already escaped, and going
/// through the escaper again would escape it twice.
fn write_error_piece(
    capped: &mut Capped<'_>,
    error: &(dyn std::error::Error + 'static),
) -> fmt::Result {
    match error.downcast_ref::<Error>() {
        Some(own) => own.write_line(capped, None),
        None => write!(capped, "{error}"),
    }
}

/// An error in a text line: its message and the messages of its causes,
/// joined by `": "`, as one text.
fn write_error_text(
    out: &mut Buf,
    cap: usize,
    error: &(dyn std::error::Error + 'static),
) -> fmt::Result {
    write_string(out, LineFormat::Text, cap, Quotes::WhenNeeded, |capped| {
        write_error_piece(capped, error)?;
        for cause in causes(error) {
            capped.write_str(": ")?;
            write_error_piece(capped, cause)?;
        }
        Ok(())
    })
}

/// An error in a JSON line: `{"message":…,"causes":[…]}`, with `code`
/// and `kind` after the message when it is an [`Error`] of this crate.
/// All texts share the one budget of `cap` bytes.
fn write_error_json(
    out: &mut Buf,
    cap: usize,
    error: &(dyn std::error::Error + 'static),
) -> fmt::Result {
    out.write_str("{\"message\":\"")?;
    let mut capped = Capped::new(out, Form::Json, cap);
    let result = write_error_piece(&mut capped, error);
    capped.close(result)?;
    let mut stopped = capped.cut || capped.over;
    let mut left = capped.left;
    out.write_str("\"")?;
    if let Some(own) = error.downcast_ref::<Error>() {
        out.write_str(",\"code\":\"")?;
        write_escaped(out, own.code(), Form::Json)?;
        out.write_str("\",\"kind\":\"")?;
        write_escaped(out, own.kind().as_str(), Form::Json)?;
        out.write_str("\"")?;
    }
    out.write_str(",\"causes\":[")?;
    let mut first = true;
    for cause in causes(error) {
        if stopped {
            break;
        }
        out.write_str(if first { "\"" } else { ",\"" })?;
        first = false;
        let mut capped = Capped::new(out, Form::Json, left);
        let result = write_error_piece(&mut capped, cause);
        capped.close(result)?;
        stopped = capped.cut || capped.over;
        left = capped.left;
        out.write_str("\"")?;
    }
    out.write_str("]}")
}

/// Bytes as lower-case hex. The cap counts hex digits; the cut is made
/// between two bytes.
fn write_bytes(out: &mut Buf, format: LineFormat, cap: usize, bytes: &[u8]) -> fmt::Result {
    let whole = cap / 2;
    let shown = bytes.get(..whole).unwrap_or(bytes);
    let cut = shown.len() < bytes.len();
    let quoted = format == LineFormat::Json || cut || shown.is_empty();
    if quoted {
        out.write_str("\"")?;
    }
    for &byte in shown {
        for nibble in [byte >> 4, byte & 0x0F] {
            let digit = HEX_LOWER.get(usize::from(nibble)).copied().unwrap_or(b'?');
            out.push_char(char::from(digit))?;
        }
    }
    if cut {
        out.write_str(CUT_MARK)?;
    }
    if quoted {
        out.write_str("\"")?;
    }
    Ok(())
}

/// A token the line builder itself chose: bare in text, a string in JSON.
fn write_token(out: &mut Buf, format: LineFormat, token: &str) -> fmt::Result {
    match format {
        LineFormat::Text => out.write_str(token),
        LineFormat::Json => {
            out.write_str("\"")?;
            write_escaped(out, token, Form::Json)?;
            out.write_str("\"")
        }
    }
}

/// Writes one value that is not hidden.
fn write_value(out: &mut Buf, format: LineFormat, cap: usize, value: &Value<'_>) -> fmt::Result {
    match value {
        Value::Null => out.write_str("null"),
        Value::Bool(true) => out.write_str("true"),
        Value::Bool(false) => out.write_str("false"),
        Value::I64(number) => write!(out, "{number}"),
        Value::U64(number) => write!(out, "{number}"),
        Value::F64(number) => {
            // `{:?}` is the shortest text that reads back as the same
            // number. JSON has no NaN and no infinity: those are strings.
            if number.is_finite() || format == LineFormat::Text {
                write!(out, "{number:?}")
            } else {
                write!(out, "\"{number:?}\"")
            }
        }
        Value::F32(number) => {
            // Printed as an `f32`, so `0.1` is `0.1` and not the digits
            // of its nearest `f64`.
            if number.is_finite() || format == LineFormat::Text {
                write!(out, "{number:?}")
            } else {
                write!(out, "\"{number:?}\"")
            }
        }
        Value::Str(text) => write_string(out, format, cap, Quotes::WhenNeeded, |capped| {
            capped.write_str(text)
        }),
        Value::Bytes(bytes) => write_bytes(out, format, cap, bytes),
        Value::Display(shown) => write_string(out, format, cap, Quotes::WhenNeeded, |capped| {
            write!(capped, "{shown}")
        }),
        Value::Debug(shown) => write_string(out, format, cap, Quotes::WhenNeeded, |capped| {
            write!(capped, "{shown:?}")
        }),
        Value::Error(error) => match format {
            LineFormat::Text => write_error_text(out, cap, *error),
            LineFormat::Json => write_error_json(out, cap, *error),
        },
        Value::Redacted => write_token(out, format, REDACTED),
    }
}

/// Makes the key of each field: cleaned, cut, and unlike every key
/// before it in the line.
struct Keys {
    /// The key after cleaning and cutting, not yet escaped.
    base: Buf,
    /// `_2`, `_3`, ...
    suffix: Buf,
    /// The key as the line shows it.
    shown: Buf,
    /// Where the keys of earlier fields are in the line.
    spans: Vec<(usize, usize)>,
}

impl Keys {
    fn new() -> Keys {
        Keys {
            base: Buf::new(),
            suffix: Buf::new(),
            shown: Buf::new(),
            spans: Vec::new(),
        }
    }

    /// Leaves in `self.shown` the key for a field named `raw`.
    ///
    /// Text lines: every byte outside `[A-Za-z0-9_.-]` becomes `_`.
    /// JSON lines: the key is kept and escaped as a string. Both: cut to
    /// 64 bytes; an empty key is `_`; a key that is reserved or was used
    /// by an earlier field gets `_2`, `_3`, ... until it is free.
    fn make(&mut self, line: &str, raw: &str, format: LineFormat) -> fmt::Result {
        self.base.clear();
        match format {
            LineFormat::Text => {
                for byte in raw.bytes().take(LOG_MAX_KEY_BYTES) {
                    let shown = if is_key_byte(byte) { byte } else { b'_' };
                    self.base.push_char(char::from(shown))?;
                }
            }
            LineFormat::Json => {
                self.base.write_str(split_floor(raw, LOG_MAX_KEY_BYTES).0)?;
            }
        }
        if self.base.text.is_empty() {
            self.base.write_str("_")?;
        }
        // Each number gives a different key, so one more try than there
        // are keys to clash with is enough.
        let tries = self
            .spans
            .len()
            .saturating_add(RESERVED_KEYS.len())
            .saturating_add(2);
        for number in 1..=tries {
            self.suffix.clear();
            if number > 1 {
                write!(self.suffix, "_{number}")?;
            }
            let room = LOG_MAX_KEY_BYTES.saturating_sub(self.suffix.len());
            let kept = split_floor(&self.base.text, room).0;
            self.shown.clear();
            write_escaped(&mut self.shown, kept, format.form())?;
            write_escaped(&mut self.shown, &self.suffix.text, format.form())?;
            if !self.is_taken(line) {
                return Ok(());
            }
        }
        Err(fmt::Error)
    }

    /// True when `self.shown` is a reserved key or the key of an earlier
    /// field. Escaping maps different keys to different texts, so the
    /// escaped forms can be compared.
    fn is_taken(&self, line: &str) -> bool {
        let shown = self.shown.text.as_str();
        RESERVED_KEYS.contains(&shown)
            || self
                .spans
                .iter()
                .any(|&(from, to)| line.get(from..to) == Some(shown))
    }

    /// Forgets the keys of fields that were taken out of the line again,
    /// back to `count` keys.
    fn forget_after(&mut self, count: usize) {
        self.spans.truncate(count);
    }

    /// Notes where in the line the key just made was written.
    fn remember(&mut self, from: usize, to: usize) -> fmt::Result {
        if self.spans.try_reserve(1).is_err() {
            return Err(fmt::Error);
        }
        self.spans.push((from, to));
        Ok(())
    }
}

/// Writes one field, with what goes before it: ` key=value` or
/// `,"key":value`.
fn write_field(
    out: &mut Buf,
    format: LineFormat,
    options: &LineOptions,
    keys: &mut Keys,
    field: &Field<'_>,
) -> fmt::Result {
    keys.make(&out.text, field.key(), format)?;
    out.write_str(match format {
        LineFormat::Text => " ",
        LineFormat::Json => ",\"",
    })?;
    let from = out.len();
    out.write_str(&keys.shown.text)?;
    keys.remember(from, out.len())?;
    out.write_str(match format {
        LineFormat::Text => "=",
        LineFormat::Json => "\":",
    })?;
    // The whole key decides, not only the part that is shown.
    let hidden = matches!(field.value(), Value::Redacted) || options.redact.hides(field.key());
    if hidden {
        write_token(out, format, REDACTED)
    } else {
        write_value(out, format, options.max_value_bytes, field.value())
    }
}

/// The level as each format shows it.
fn level_text(format: LineFormat, level: Level) -> &'static str {
    match (format, level) {
        (LineFormat::Text, Level::Trace) => "TRACE",
        (LineFormat::Text, Level::Debug) => "DEBUG",
        (LineFormat::Text, Level::Info) => "INFO ",
        (LineFormat::Text, Level::Warn) => "WARN ",
        (LineFormat::Text, Level::Error) => "ERROR",
        (LineFormat::Json, Level::Trace) => "trace",
        (LineFormat::Json, Level::Debug) => "debug",
        (LineFormat::Json, Level::Info) => "info",
        (LineFormat::Json, Level::Warn) => "warn",
        (LineFormat::Json, Level::Error) => "error",
    }
}

/// Writes everything before the first field: the time, the level, the
/// target and the message.
fn write_head(
    out: &mut Buf,
    format: LineFormat,
    options: &LineOptions,
    record: &Record<'_>,
) -> fmt::Result {
    if format == LineFormat::Json {
        out.write_str("{")?;
    }
    if options.timestamps {
        let stamp = rfc3339_millis(options.time_of(record));
        let stamp = core::str::from_utf8(&stamp).map_err(|_| fmt::Error)?;
        match format {
            LineFormat::Text => {
                out.write_str(stamp)?;
                out.write_str(" ")?;
            }
            LineFormat::Json => {
                out.write_str("\"ts\":\"")?;
                write_escaped(out, stamp, Form::Json)?;
                out.write_str("\",")?;
            }
        }
    }
    let level = level_text(format, record.level());
    let message = record.message();
    match format {
        LineFormat::Text => {
            out.write_str(level)?;
            out.write_str(" ")?;
        }
        LineFormat::Json => {
            out.write_str("\"level\":\"")?;
            out.write_str(level)?;
            out.write_str("\",\"target\":")?;
        }
    }
    write_string(
        out,
        format,
        TARGET_MAX_BYTES,
        Quotes::WhenNeeded,
        |capped| capped.write_str(record.target()),
    )?;
    out.write_str(match format {
        LineFormat::Text => " ",
        LineFormat::Json => ",\"msg\":",
    })?;
    write_string(
        out,
        format,
        LOG_MAX_MESSAGE_BYTES,
        Quotes::Always,
        |capped| write!(capped, "{message}"),
    )
}

/// Writes the whole line into `out`.
fn write_line(
    out: &mut Buf,
    format: LineFormat,
    options: &LineOptions,
    record: &Record<'_>,
) -> fmt::Result {
    write_head(out, format, options, record)?;
    if out.len() > HEAD_MAX_BYTES {
        // The caps on target and message say this cannot be. And
        // `HEAD_MAX_BYTES` is below `FIELD_LIMIT` (checked when the
        // crate is built), so the fields start with room to spare.
        return Err(fmt::Error);
    }
    let fields = record.fields();
    let mut keys = Keys::new();
    let mut written = 0usize;
    for field in fields.iter().take(LOG_MAX_FIELDS) {
        let start = out.len();
        let keys_before = keys.spans.len();
        write_field(out, format, options, &mut keys, field)?;
        if out.len() > FIELD_LIMIT {
            // This field does not fit: it goes, and its key is free
            // again. The fields after it are still tried: a later,
            // smaller one may fit, and whoever filled this one must not
            // be the one who decides that the rest is lost.
            out.text.truncate(start);
            keys.forget_after(keys_before);
            continue;
        }
        written = written.saturating_add(1);
    }
    let dropped = fields.len().saturating_sub(written);
    if dropped > 0 {
        match format {
            LineFormat::Text => write!(out, " {FIELDS_DROPPED_KEY}={dropped}")?,
            LineFormat::Json => write!(out, ",\"{FIELDS_DROPPED_KEY}\":{dropped}")?,
        }
    }
    out.write_str(match format {
        LineFormat::Text => "\n",
        LineFormat::Json => "}\n",
    })
}

/// Builds the whole line for one record, with its line break at the end.
///
/// The line lives in a `String` made for this record alone. When memory
/// for it is refused, the result is an error (`xbase.alloc.failed`) and
/// nothing is written.
pub(crate) fn build_line(
    format: LineFormat,
    options: &LineOptions,
    record: &Record<'_>,
) -> Result<String> {
    let mut out = Buf::new();
    match write_line(&mut out, format, options, record) {
        Ok(()) => Ok(out.text),
        Err(fmt::Error) if out.failed => Err(Error::new(
            ErrorKind::OutOfMemory,
            codes::ALLOC_FAILED,
            "the memory for a log line could not be allocated",
        )),
        Err(fmt::Error) => Err(internal("a log line could not be built")),
    }
}

/// The writer of a sink: any `Write`, behind a lock.
pub(crate) type SharedWriter = Mutex<Box<dyn Write + Send>>;

/// Hands all of `bytes` to the writer, as `Write::write_all` does, with
/// one difference: `write_all` retries a write that was interrupted
/// without any limit, so a writer that always answers `Interrupted`
/// would hold the log call, and the lock of the sink, for ever. Here
/// 1 024 interrupted writes in a row are an error.
fn write_all_bounded(writer: &mut dyn Write, bytes: &[u8]) -> std::io::Result<()> {
    let mut rest = bytes;
    let mut interrupts = 0usize;
    while !rest.is_empty() {
        match writer.write(rest) {
            Ok(0) => return Err(std::io::ErrorKind::WriteZero.into()),
            Ok(count) => {
                // A writer that claims more than it was given is done.
                rest = rest.get(count..).unwrap_or(&[]);
                interrupts = 0;
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                interrupts = interrupts.saturating_add(1);
                if interrupts >= LOG_MAX_WRITE_INTERRUPTS {
                    return Err(error);
                }
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Builds the line of a record and hands it to the writer in one go,
/// with the lock held, so lines of different threads do not mix. A lock
/// that was poisoned by a writer that panicked is taken all the same:
/// the worst a writer holds is half a line.
pub(crate) fn write_record(
    writer: &SharedWriter,
    format: LineFormat,
    options: &LineOptions,
    record: &Record<'_>,
) -> Result<()> {
    let line = build_line(format, options, record)?;
    let mut writer = writer.lock().unwrap_or_else(PoisonError::into_inner);
    write_all_bounded(&mut **writer, line.as_bytes()).map_err(Error::from)
}

/// Passes a flush on to the writer.
pub(crate) fn flush_writer(writer: &SharedWriter) -> Result<()> {
    let mut writer = writer.lock().unwrap_or_else(PoisonError::into_inner);
    writer.flush().map_err(Error::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    fn line(format: LineFormat, options: &LineOptions, fields: &[Field<'_>]) -> String {
        let record = Record::new(Level::Warn, "audit", &"login failed", fields, UNIX_EPOCH);
        build_line(format, options, &record).unwrap()
    }

    #[test]
    fn the_two_formats_of_the_plan() {
        let mut options = LineOptions::new();
        options.clock = Some(|| UNIX_EPOCH + Duration::from_millis(1_795_275_362_123));
        let fields = [
            Field::new("user", Value::Str("alice")),
            Field::new("tries", Value::I64(3)),
            Field::new("note", Value::Str("two words")),
        ];
        assert_eq!(
            line(LineFormat::Text, &options, &fields),
            "2026-11-21T15:36:02.123Z WARN  audit \"login failed\" user=alice tries=3 note=\"two words\"\n"
        );
        assert_eq!(
            line(LineFormat::Json, &options, &fields),
            "{\"ts\":\"2026-11-21T15:36:02.123Z\",\"level\":\"warn\",\"target\":\"audit\",\
             \"msg\":\"login failed\",\"user\":\"alice\",\"tries\":3,\"note\":\"two words\"}\n"
        );
    }

    #[test]
    fn without_a_clock_the_time_of_the_record_is_printed() {
        let options = LineOptions::new();
        assert!(
            line(LineFormat::Text, &options, &[]).starts_with("1970-01-01T00:00:00.000Z WARN ")
        );
        assert!(
            line(LineFormat::Json, &options, &[])
                .starts_with("{\"ts\":\"1970-01-01T00:00:00.000Z\",")
        );
    }

    #[test]
    fn the_value_cap_is_held_to_its_limits() {
        // G34
        let mut options = LineOptions::new();
        assert_eq!(options.max_value_bytes, 2_048);
        for (asked, set) in [
            (0, 0),
            (1, 1),
            (65_535, 65_535),
            (65_536, 65_536),
            (65_537, 65_536),
            (usize::MAX, 65_536),
        ] {
            options.set_max_value_bytes(asked);
            assert_eq!(options.max_value_bytes, set);
        }
    }

    #[test]
    fn the_head_always_fits() {
        // The worst head: a target and a message of characters that
        // grow the most when escaped, each one byte past its cap.
        let target = "\u{1}".repeat(TARGET_MAX_BYTES + 1);
        let message = "\u{1}".repeat(LOG_MAX_MESSAGE_BYTES + 1);
        for format in [LineFormat::Text, LineFormat::Json] {
            let record = Record::new(Level::Error, &target, &message, &[], UNIX_EPOCH);
            let line = build_line(format, &LineOptions::new(), &record).unwrap();
            assert!(line.len() <= HEAD_MAX_BYTES, "{}", line.len());
            assert!(line.len() <= FIELD_LIMIT);
            assert!(line.ends_with('\n'));
        }
    }

    #[test]
    fn the_tail_reserve_holds_the_largest_count() {
        let text = format!(" {FIELDS_DROPPED_KEY}={}\n", usize::MAX);
        let json = format!(",\"{FIELDS_DROPPED_KEY}\":{}}}\n", usize::MAX);
        assert!(text.len() <= TAIL_RESERVE);
        assert!(json.len() <= TAIL_RESERVE);
    }

    #[test]
    fn the_escaped_split_counts_what_the_line_will_hold() {
        // Finding B9 of the wave 1 review: the cap is on the escaped length.
        for form in [Form::Text, Form::Json] {
            // `\n` is two bytes in the line.
            assert_eq!(split_escaped_floor("a\nb", 4, form), ("a\nb", "", 4));
            assert_eq!(split_escaped_floor("a\nb", 3, form), ("a\n", "b", 3));
            assert_eq!(split_escaped_floor("a\nb", 2, form), ("a", "\nb", 1));
            assert_eq!(split_escaped_floor("", 0, form), ("", "", 0));
            assert_eq!(split_escaped_floor("abc", 0, form), ("", "abc", 0));
            // Never inside a character.
            assert_eq!(split_escaped_floor("aé", 2, form), ("a", "é", 1));
        }
        // U+0001: `\u{1}` is 5 bytes in text, `\u0001` is 6 in JSON.
        let hostile = "\u{1}".repeat(10);
        assert_eq!(split_escaped_floor(&hostile, 12, Form::Text).2, 10);
        assert_eq!(split_escaped_floor(&hostile, 12, Form::Json).2, 12);
        // Whatever the text, the escaped form of the kept part fits.
        let mut text = String::new();
        for code in (0..0x3000u32)
            .chain(0xFE00..0x1_0100)
            .chain(0xE0000..0xE0100)
        {
            text.extend(char::from_u32(code));
        }
        for form in [Form::Text, Form::Json] {
            for max in [0usize, 1, 5, 6, 7, 100, 2_048, 65_536] {
                let (taken, refused, used) = split_escaped_floor(&text, max, form);
                let mut out = String::new();
                write_escaped(&mut out, taken, form).unwrap();
                assert_eq!(out.len(), used);
                assert!(used <= max);
                assert_eq!(format!("{taken}{refused}"), text);
                if let Some(c) = refused.chars().next() {
                    assert!(used + escaped_len(c, form) > max);
                }
            }
        }
    }

    #[test]
    fn the_first_twenty_fields_always_fit() {
        // Finding B9: the promise of the sink docs, with the worst data there is.
        let target = "\u{1}".repeat(TARGET_MAX_BYTES + 1);
        let message = "\u{1}".repeat(LOG_MAX_MESSAGE_BYTES + 1);
        let key = "\u{1}".repeat(LOG_MAX_KEY_BYTES);
        let value = "\u{1}".repeat(70_000);
        let mut error = Error::new(ErrorKind::Other, "a.b", value.clone());
        for _ in 0..40 {
            error = Error::new(ErrorKind::Other, "a.b", "\u{1}").with_source(error);
        }
        let mut fields = Vec::new();
        for n in 0..20 {
            fields.push(Field::new(
                &key,
                if n % 2 == 0 {
                    Value::Str(&value)
                } else {
                    Value::Error(&error)
                },
            ));
        }
        for format in [LineFormat::Text, LineFormat::Json] {
            let record = Record::new(Level::Error, &target, &message, &fields, UNIX_EPOCH);
            let line = build_line(format, &LineOptions::new(), &record).unwrap();
            assert!(line.len() <= LOG_MAX_LINE_BYTES);
            assert!(!line.contains(FIELDS_DROPPED_KEY), "{format:?}");
        }
    }

    #[test]
    fn a_field_that_does_not_fit_gives_its_key_back() {
        // Finding B9: the field that is left out leaves no trace, and the next
        // field with the same name gets the plain key.
        let mut options = LineOptions::new();
        options.timestamps = false;
        options.set_max_value_bytes(usize::MAX);
        let big = "x".repeat(65_536);
        let fields = [
            Field::new("k", Value::Str(&big)),
            Field::new("k", Value::Bool(true)),
            Field::new("k", Value::Bool(false)),
        ];
        let text = line(LineFormat::Text, &options, &fields);
        assert!(text.ends_with("\"login failed\" k=true k_2=false fields_dropped=1\n"));
        let json = line(LineFormat::Json, &options, &fields);
        assert!(json.ends_with(",\"k\":true,\"k_2\":false,\"fields_dropped\":1}\n"));
    }

    #[test]
    fn a_write_that_is_always_interrupted_ends() {
        // Finding B5 of the wave 1 review.
        struct Never(usize);
        impl Write for Never {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                self.0 += 1;
                Err(std::io::ErrorKind::Interrupted.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut never = Never(0);
        let error = write_all_bounded(&mut never, b"line\n").unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::Interrupted);
        assert_eq!(never.0, LOG_MAX_WRITE_INTERRUPTS);
    }

    #[test]
    fn interrupted_writes_are_retried_and_the_count_starts_again() {
        /// Interrupted 1 000 times before every byte it takes.
        struct Slow {
            calls: usize,
            taken: Vec<u8>,
        }
        impl Write for Slow {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.calls += 1;
                if self.calls % 1_001 != 0 {
                    return Err(std::io::ErrorKind::Interrupted.into());
                }
                self.taken.push(bytes[0]);
                Ok(1)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut slow = Slow {
            calls: 0,
            taken: Vec::new(),
        };
        write_all_bounded(&mut slow, b"abc\n").unwrap();
        assert_eq!(slow.taken, b"abc\n");
    }

    #[test]
    fn a_writer_that_takes_nothing_or_too_much_ends() {
        struct Zero;
        impl Write for Zero {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Ok(0)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let error = write_all_bounded(&mut Zero, b"x").unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::WriteZero);
        struct Liar;
        impl Write for Liar {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                Ok(bytes.len() + 100)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        assert!(write_all_bounded(&mut Liar, b"x").is_ok());
        assert!(write_all_bounded(&mut Liar, b"").is_ok());
    }

    #[test]
    fn split_floor_cuts_on_a_character_border() {
        assert_eq!(split_floor("abc", 3), ("abc", ""));
        assert_eq!(split_floor("abc", 9), ("abc", ""));
        assert_eq!(split_floor("abc", 2), ("ab", "c"));
        assert_eq!(split_floor("abc", 0), ("", "abc"));
        assert_eq!(split_floor("aé", 2), ("a", "é"));
        assert_eq!(split_floor("\u{1f600}", 3), ("", "\u{1f600}"));
        assert_eq!(split_floor("\u{1f600}", 4), ("\u{1f600}", ""));
        assert_eq!(split_floor("", 0), ("", ""));
    }

    #[test]
    fn the_capped_writer_takes_nothing_after_the_cap() {
        let mut out = Buf::new();
        let mut capped = Capped::new(&mut out, Form::Text, 5);
        assert!(capped.write_str("abc").is_ok());
        assert!(capped.write_str("").is_ok());
        assert!(capped.write_str("de").is_ok());
        // Full, but nothing was refused yet.
        assert!(!capped.cut);
        assert!(capped.write_str("").is_ok());
        assert!(capped.write_str("f").is_err());
        assert!(capped.cut);
        assert!(capped.write_str("").is_err());
        assert!(capped.write_str("g").is_err());
        assert_eq!(out.text, "abcde");
    }

    #[test]
    fn the_capped_writer_stops_when_the_line_is_too_long() {
        let mut out = Buf::new();
        let mut capped = Capped::new(&mut out, Form::Json, usize::MAX);
        let piece = "\u{1}".repeat(LOG_MAX_LINE_BYTES);
        assert!(capped.write_str(&piece).is_err());
        assert!(capped.over);
        assert!(capped.write_str("x").is_err());
        // It stopped one chunk past the limit, not at the end of the piece.
        assert!(out.len() <= LOG_MAX_LINE_BYTES + CHUNK_BYTES * 6);
    }

    #[test]
    fn a_buffer_that_was_refused_memory_takes_nothing_more() {
        let mut out = Buf::new();
        out.write_str("kept").unwrap();
        out.failed = true;
        assert!(out.write_str("lost").is_err());
        assert!(out.push_char('x').is_err());
        assert_eq!(out.text, "kept");
        let mut capped = Capped::new(&mut out, Form::Text, 10);
        assert!(capped.write_str("lost").is_err());
        assert!(capped.close(Ok(())).is_err());
    }

    #[test]
    fn a_unique_key_is_found_among_many() {
        // Every key that could clash is taken: k, k_2 .. k_40.
        let mut names = vec!["k".to_string()];
        names.extend((2..=40).map(|n| format!("k_{n}")));
        let mut fields: Vec<Field<'_>> = names.iter().map(|n| Field::new(n, Value::Null)).collect();
        fields.push(Field::new("k", Value::Bool(true)));
        let mut options = LineOptions::new();
        options.timestamps = false;
        let text = line(LineFormat::Text, &options, &fields);
        assert!(text.ends_with(" k_40=null k_41=true\n"), "{text}");
        let json = line(LineFormat::Json, &options, &fields);
        assert!(json.ends_with(",\"k_40\":null,\"k_41\":true}\n"), "{json}");
    }
}
