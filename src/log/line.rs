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
//!    Fields are written in two rounds.
//!    **Round one:** the fields are tried one by one, in the order
//!    given. A field that fits is written: whole, or cut at its value
//!    cap. A field that would push the line past its limit is **set
//!    aside**, and only that field: the fields after it are still
//!    tried, each by itself. So an earlier field that is too long never
//!    takes the room of a later one.
//!    **Round two:** the fields that were set aside are written after
//!    all the others, in their order, each **cut to the room that is
//!    left**, with the cut mark. A long value is therefore shown cut,
//!    with its key, and is not left out. A field is lost only when not
//!    even its key, two quotes and a cut mark fit, or when its value is
//!    of a kind that is never cut (a number, a boolean, `null`,
//!    `[redacted]`). A `Display` or `Debug` value of such a field is
//!    asked for its text a second time.
//!    A line is never cut inside an escape, and no quote is left open.
//! 6. **`fields_dropped`:** when any field was left out, by rule 4 or
//!    rule 5, the line ends with `fields_dropped=N`, where N counts both.
//!    The last 64 bytes of a line are kept free for it, so it always
//!    fits. A field of the record with that name is renamed like one
//!    named `level`.
//!
//! What this gives against data chosen by an attacker: with the default
//! value cap one field takes at most about 2 700 bytes of a line and
//! the head at most 10 384, so the first 20 fields of a record always
//! fit whole, whatever is in them and in the message. Past that a line
//! can fill up. A field that is too long for what is left never pushes
//! out a later field that fits; it is written last, cut. Fields that
//! find no room at all are counted. Put the fields that matter first.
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
    MAX_CODE_BYTES,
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

/// Bytes kept free behind a text so that a mark always fits after it.
const MARK_RESERVE: usize = max_len(CUT_MARK, FORMAT_ERROR_MARK);

/// The most bytes that follow the texts of an error in a JSON line:
/// the quote after the message, `,"code":"…"` with the longest code,
/// `,"kind":"…"` with the longest kind (32 bytes are plenty),
/// `,"causes":[`, three bytes of punctuation for each of the 32 causes,
/// and `]}`.
const ERROR_JSON_TAIL: usize = 1usize
    .saturating_add(10usize.saturating_add(MAX_CODE_BYTES))
    .saturating_add(10usize.saturating_add(32))
    .saturating_add(11)
    .saturating_add(MAX_CAUSE_CHAIN.saturating_mul(3))
    .saturating_add(2);

/// The length of the longer of two texts.
const fn max_len(a: &str, b: &str) -> usize {
    if a.len() > b.len() { a.len() } else { b.len() }
}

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

/// For a text that has the whole line to itself as far as the caps go
/// (the target and the message): no limit from the line.
const NO_LINE_LIMIT: usize = usize::MAX;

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

    /// Adds words to the redaction list, folded as keys are.
    pub(crate) fn add_redacted_words(&mut self, words: &[&str]) {
        for word in words {
            self.redact.add_word(word);
        }
    }
}

/// A `String` that grows only through `try_reserve`. When memory is
/// refused it remembers that and takes nothing more.
struct Buf {
    text: String,
    failed: bool,
    /// The text written last was cut because the line had no more room
    /// for it (not because of its own cap). The line builder reads and
    /// clears this for each field.
    room_cut: bool,
}

impl Buf {
    fn new() -> Buf {
        Buf {
            text: String::new(),
            failed: false,
            room_cut: false,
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
/// It escapes what it is given and counts the bytes after escaping. It
/// stops for good at the cap of the text, or where the line has no more
/// room for the text (`cut`). After that every call returns an error
/// and stores nothing, so a value that never stops writing costs time
/// but no memory.
///
/// # The room in the line
///
/// `hard` is the length the line may have when the text ends and its
/// closing quote is still to come. A text that ends at or before `hard`
/// is whole. A text that would pass it is **cut to fit**: the writer
/// goes back to the last place where a mark still has room
/// (`safe_end`, at or before `hard` less [`MARK_RESERVE`]) and the cut
/// mark is put there. So a long value is shown cut, with its key, and
/// is not left out (defect D2 of the edge-case audit). A text line
/// shows a value of safe bytes without quotes; such a value may be two
/// bytes longer, the two quotes it does not need.
struct Capped<'a> {
    out: &'a mut Buf,
    form: Form,
    /// Bytes still taken, counted as the line holds them: escaped.
    left: usize,
    /// The longest the line may be when the text ends, with its closing
    /// quote still to come.
    hard: usize,
    /// The length of the line at the last character border where a mark
    /// and the closing quote still fit.
    safe_end: usize,
    /// The text may stand without quotes when all its bytes are bare.
    bare_allowed: bool,
    /// The cap or the end of the room was reached and text was refused.
    cut: bool,
    /// Every byte so far may stand outside quotes in a text line.
    bare: bool,
    /// At least one byte was taken.
    wrote: bool,
}

impl<'a> Capped<'a> {
    fn new(
        out: &'a mut Buf,
        form: Form,
        cap: usize,
        hard: usize,
        bare_allowed: bool,
    ) -> Capped<'a> {
        let safe_end = out.len();
        Capped {
            out,
            form,
            left: cap,
            hard,
            safe_end,
            bare_allowed,
            cut: false,
            bare: true,
            wrote: false,
        }
    }

    /// The longest the line may be for a mark to fit after it.
    fn safe(&self) -> usize {
        self.hard.saturating_sub(MARK_RESERVE)
    }

    /// Escapes `part` into the line and notes what kind of text it was.
    fn put(&mut self, part: &str) -> fmt::Result {
        if part.is_empty() {
            return Ok(());
        }
        self.wrote = true;
        self.bare = self.bare && part.bytes().all(is_bare_byte);
        write_escaped(self.out, part, self.form)
    }

    /// Takes the text back to the last place where a mark fits, and
    /// notes that the room of the line decided the cut.
    fn back_to_safe(&mut self) {
        if self.out.len() > self.safe() {
            self.out.room_cut = true;
            if self.safe_end <= self.out.len() {
                // `safe_end` was the length of the line after a whole
                // character, so the cut is on a character border.
                self.out.text.truncate(self.safe_end);
            }
        }
    }

    /// Ends one text: puts the cut mark or the format-error mark after
    /// it when one is due. `result` is what the formatting returned.
    /// Gives `true` when a mark was written.
    fn close(&mut self, result: fmt::Result) -> core::result::Result<bool, fmt::Error> {
        if self.out.failed {
            return Err(fmt::Error);
        }
        let stays_bare =
            self.bare_allowed && self.bare && self.wrote && !self.cut && result.is_ok();
        let too_long = !stays_bare && self.out.len() > self.hard;
        if too_long {
            self.out.room_cut = true;
        }
        if self.cut || too_long {
            self.cut = true;
            self.back_to_safe();
            self.out.write_str(CUT_MARK)?;
            return Ok(true);
        }
        if result.is_err() {
            self.back_to_safe();
            self.out.write_str(FORMAT_ERROR_MARK)?;
            return Ok(true);
        }
        Ok(false)
    }
}

impl fmt::Write for Capped<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if self.cut {
            return Err(fmt::Error);
        }
        let (taken, refused, used) = split_escaped_floor(s, self.left, self.form);
        self.left = self.left.saturating_sub(used);
        // First what fits with room for a mark behind it.
        let room = self.safe().saturating_sub(self.out.len());
        let (safe_part, rest, _) = split_escaped_floor(taken, room, self.form);
        self.put(safe_part)?;
        if self.out.len() <= self.safe() {
            self.safe_end = self.out.len();
        }
        // Then what fits at all. Whether it stays is decided when the
        // text is complete: a text that ends here, before the room does,
        // needs no mark and is whole.
        let stop = if self.bare_allowed && self.bare {
            self.hard.saturating_add(2)
        } else {
            self.hard
        };
        let room = stop.saturating_sub(self.out.len());
        let (more, over, _) = split_escaped_floor(rest, room, self.form);
        self.put(more)?;
        if !over.is_empty() {
            self.out.room_cut = true;
        }
        if !over.is_empty() || !refused.is_empty() {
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
    line_limit: usize,
    quotes: Quotes,
    fill: impl FnOnce(&mut Capped<'_>) -> fmt::Result,
) -> fmt::Result {
    let start = out.len();
    out.write_str("\"")?;
    let bare_allowed = format == LineFormat::Text && quotes == Quotes::WhenNeeded;
    // One byte of the line is for the closing quote.
    let hard = line_limit.saturating_sub(1);
    let mut capped = Capped::new(out, format.form(), cap, hard, bare_allowed);
    let result = fill(&mut capped);
    let marked = capped.close(result)?;
    let bare = capped.bare && capped.wrote && !marked;
    if bare && bare_allowed {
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
    line_limit: usize,
    error: &(dyn std::error::Error + 'static),
) -> fmt::Result {
    write_string(
        out,
        LineFormat::Text,
        cap,
        line_limit,
        Quotes::WhenNeeded,
        |capped| {
            write_error_piece(capped, error)?;
            for cause in causes(error) {
                capped.write_str(": ")?;
                write_error_piece(capped, cause)?;
            }
            Ok(())
        },
    )
}

/// An error in a JSON line: `{"message":…,"causes":[…]}`, with `code`
/// and `kind` after the message when it is an [`Error`] of this crate.
/// All texts share the one budget of `cap` bytes, and all end where the
/// line still has room for the rest of the object.
fn write_error_json(
    out: &mut Buf,
    cap: usize,
    line_limit: usize,
    error: &(dyn std::error::Error + 'static),
) -> fmt::Result {
    let hard = line_limit.saturating_sub(ERROR_JSON_TAIL);
    out.write_str("{\"message\":\"")?;
    let mut capped = Capped::new(out, Form::Json, cap, hard, false);
    let result = write_error_piece(&mut capped, error);
    capped.close(result)?;
    let mut stopped = capped.cut;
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
        let mut capped = Capped::new(out, Form::Json, left, hard, false);
        let result = write_error_piece(&mut capped, cause);
        capped.close(result)?;
        stopped = capped.cut;
        left = capped.left;
        out.write_str("\"")?;
    }
    out.write_str("]}")
}

/// Bytes as lower-case hex. The cap counts hex digits; the cut is made
/// between two bytes. Bytes that are too many for the room the line
/// has are cut to fit, like a text.
fn write_bytes(
    out: &mut Buf,
    format: LineFormat,
    cap: usize,
    line_limit: usize,
    bytes: &[u8],
) -> fmt::Result {
    let room = line_limit.saturating_sub(out.len());
    let around_cut = CUT_MARK.len().saturating_add(2);
    // What the cap alone would show, and the room that needs.
    let by_cap = bytes.get(..cap / 2).unwrap_or(bytes);
    let around = if by_cap.len() < bytes.len() {
        around_cut
    } else if format == LineFormat::Json || bytes.is_empty() {
        2
    } else {
        0
    };
    let needed = by_cap.len().saturating_mul(2).saturating_add(around);
    let shown = if needed <= room {
        by_cap
    } else {
        // Cut to the room: two quotes and the mark go around what is
        // shown.
        out.room_cut = true;
        let digits = room.saturating_sub(around_cut);
        by_cap.get(..digits / 2).unwrap_or(by_cap)
    };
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
fn write_value(
    out: &mut Buf,
    format: LineFormat,
    cap: usize,
    line_limit: usize,
    value: &Value<'_>,
) -> fmt::Result {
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
        Value::Str(text) => {
            write_string(out, format, cap, line_limit, Quotes::WhenNeeded, |capped| {
                capped.write_str(text)
            })
        }
        Value::Bytes(bytes) => write_bytes(out, format, cap, line_limit, bytes),
        Value::Display(shown) => {
            write_string(out, format, cap, line_limit, Quotes::WhenNeeded, |capped| {
                write!(capped, "{shown}")
            })
        }
        Value::Debug(shown) => {
            write_string(out, format, cap, line_limit, Quotes::WhenNeeded, |capped| {
                write!(capped, "{shown:?}")
            })
        }
        Value::Error(error) => match format {
            LineFormat::Text => write_error_text(out, cap, line_limit, *error),
            LineFormat::Json => write_error_json(out, cap, line_limit, *error),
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
    // Up to 1 024 bytes of the key decide, not only the part that is
    // shown; see `redact`.
    let hidden = matches!(field.value(), Value::Redacted) || options.redact.hides(field.key());
    if hidden {
        write_token(out, format, REDACTED)
    } else {
        // A value is cut to its cap, and also to the room the line
        // still has for it, so that a long value is shown cut and not
        // left out with its key (defect D2 of the edge-case audit).
        write_value(
            out,
            format,
            options.max_value_bytes,
            FIELD_LIMIT,
            field.value(),
        )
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
        NO_LINE_LIMIT,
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
        NO_LINE_LIMIT,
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
    // First every field that fits as it is: whole, or cut at its own
    // cap. A field that the line has no room for is set aside, and its
    // key is free again. The fields after it are still tried: a later,
    // smaller one may fit, and whoever filled this one must not be the
    // one who decides that the rest is lost.
    let mut set_aside = [false; LOG_MAX_FIELDS];
    let mut any_set_aside = false;
    for (field, aside) in fields.iter().zip(set_aside.iter_mut()) {
        let start = out.len();
        let keys_before = keys.spans.len();
        out.room_cut = false;
        write_field(out, format, options, &mut keys, field)?;
        if out.len() > FIELD_LIMIT || out.room_cut {
            out.text.truncate(start);
            keys.forget_after(keys_before);
            *aside = true;
            any_set_aside = true;
            continue;
        }
        written = written.saturating_add(1);
    }
    // Then the fields that were set aside, in their order, each cut to
    // the room that is left (defect D2 of the edge-case audit: a long
    // value is shown cut, with its key, and is not left out). A field
    // is lost only when not even its key and a cut mark fit, or when
    // its value is of a kind that is never cut.
    if any_set_aside {
        for (field, _) in fields
            .iter()
            .zip(set_aside.iter())
            .filter(|(_, aside)| **aside)
        {
            let start = out.len();
            let keys_before = keys.spans.len();
            write_field(out, format, options, &mut keys, field)?;
            if out.len() > FIELD_LIMIT {
                out.text.truncate(start);
                keys.forget_after(keys_before);
                continue;
            }
            written = written.saturating_add(1);
        }
    }
    out.room_cut = false;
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

/// The writer of a sink, and what is known about where its output
/// stands.
struct Output {
    writer: Box<dyn Write + Send>,
    /// The last write may have ended inside a line: the writer took a
    /// part of a line and then failed, or it panicked while it held a
    /// line. The next write then begins with a line break, so that the
    /// next record starts at the start of a line.
    in_line: bool,
}

/// The writer of a sink: any `Write`, behind a lock, with the note of
/// whether its output stands inside a line.
pub(crate) struct SharedWriter(Mutex<Output>);

impl SharedWriter {
    /// Wraps a writer whose output stands at the start of a line.
    pub(crate) fn new(writer: Box<dyn Write + Send>) -> SharedWriter {
        SharedWriter(Mutex::new(Output {
            writer,
            in_line: false,
        }))
    }
}

/// How a bounded write ended when it did not hand over everything.
#[derive(Debug)]
struct WriteFailure {
    /// The writer took at least one byte before it failed.
    wrote_some: bool,
    error: std::io::Error,
}

/// Hands all of `bytes` to the writer, as `Write::write_all` does, with
/// one difference: `write_all` retries a write that was interrupted
/// without any limit, so a writer that always answers `Interrupted`
/// would hold the log call, and the lock of the sink, for ever. Here an
/// interrupted write is tried again 1 024 times in a row at most; the
/// 1 025th interrupted write in a row is the error. This is the count of
/// the random source too (`RANDOM_MAX_INTERRUPTS`): one number, one
/// meaning.
fn write_all_bounded(
    writer: &mut dyn Write,
    bytes: &[u8],
) -> core::result::Result<(), WriteFailure> {
    let mut rest = bytes;
    let mut interrupts = 0usize;
    let failure = |rest: &[u8], error| WriteFailure {
        wrote_some: rest.len() < bytes.len(),
        error,
    };
    while !rest.is_empty() {
        match writer.write(rest) {
            Ok(0) => return Err(failure(rest, std::io::ErrorKind::WriteZero.into())),
            Ok(count) => {
                // A writer that claims more than it was given is done.
                rest = rest.get(count..).unwrap_or(&[]);
                interrupts = 0;
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                if interrupts >= LOG_MAX_WRITE_INTERRUPTS {
                    return Err(failure(rest, error));
                }
                interrupts = interrupts.saturating_add(1);
            }
            Err(error) => return Err(failure(rest, error)),
        }
    }
    Ok(())
}

/// Hands one whole line to the output, and keeps the rule "one record
/// never shares a line with another" also when the writer fails part of
/// the way (finding S3 of the security review).
///
/// When the write before this one may have ended inside a line, a line
/// break goes out first. The half line then stands alone, as one broken
/// line, and this record starts at the start of a line. If even the
/// line break is not taken, nothing of this record is written.
///
/// While the writer has the line, the note says "inside a line". It is
/// set back only when the writer has returned: with the whole line
/// taken, or with nothing of it taken. A writer that panics leaves the
/// note set, because nobody can say how much it wrote. The cost of that
/// care is at most one empty line.
fn write_line_to(output: &mut Output, line: &[u8]) -> std::io::Result<()> {
    if output.in_line {
        write_all_bounded(&mut *output.writer, b"\n").map_err(|failure| failure.error)?;
    }
    output.in_line = true;
    match write_all_bounded(&mut *output.writer, line) {
        Ok(()) => {
            output.in_line = false;
            Ok(())
        }
        Err(failure) => {
            output.in_line = failure.wrote_some;
            Err(failure.error)
        }
    }
}

/// Builds the line of a record and hands it to the writer in one go,
/// with the lock held, so lines of different threads do not mix. A lock
/// that was poisoned by a writer that panicked is taken all the same:
/// the worst a writer holds is half a line, and [`write_line_to`] ends
/// that half line before the next record.
pub(crate) fn write_record(
    writer: &SharedWriter,
    format: LineFormat,
    options: &LineOptions,
    record: &Record<'_>,
) -> Result<()> {
    let line = build_line(format, options, record)?;
    let mut output = writer.0.lock().unwrap_or_else(PoisonError::into_inner);
    write_line_to(&mut output, line.as_bytes()).map_err(Error::from)
}

/// Passes a flush on to the writer.
pub(crate) fn flush_writer(writer: &SharedWriter) -> Result<()> {
    let mut output = writer.0.lock().unwrap_or_else(PoisonError::into_inner);
    output.writer.flush().map_err(Error::from)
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
        // Finding B9: a field that is set aside leaves no trace where it
        // stood, and the next field with the same name gets the plain
        // key. The field that was set aside comes last, cut, under the
        // next free name.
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
        assert!(text.contains("\"login failed\" k=true k_2=false k_3=\"xxx"));
        assert!(text.ends_with(&format!("xxx{CUT_MARK}\"\n")));
        assert!(!text.contains("fields_dropped"));
        let json = line(LineFormat::Json, &options, &fields);
        assert!(json.contains("\"msg\":\"login failed\",\"k\":true,\"k_2\":false,\"k_3\":\"xxx"));
        assert!(json.ends_with(&format!("xxx{CUT_MARK}\"}}\n")));
        assert!(!json.contains("fields_dropped"));

        // A number is never cut, so one that finds no room is left out
        // whole, in both rounds, and its key is free for the next field.
        for (format, gap, end) in [
            (
                LineFormat::Text,
                20usize,
                "x k=true k_2=false fields_dropped=1\n",
            ),
            (
                LineFormat::Json,
                22,
                "x\",\"k\":true,\"k_2\":false,\"fields_dropped\":1}\n",
            ),
        ] {
            let empty = line(format, &options, &[Field::new("fill", Value::Str("x"))]);
            let closing = if format == LineFormat::Json { 2 } else { 1 };
            let fill = "x".repeat(FIELD_LIMIT - (empty.len() - closing) - gap + 1);
            let fields = [
                Field::new("fill", Value::Str(&fill)),
                Field::new("k", Value::U64(u64::MAX)),
                Field::new("k", Value::Bool(true)),
                Field::new("k", Value::Bool(false)),
            ];
            let text = line(format, &options, &fields);
            assert!(text.ends_with(end), "{}", &text[text.len() - 80..]);
            assert!(!text.contains(CUT_MARK));
        }
    }

    #[test]
    fn a_value_too_long_for_the_room_is_cut_to_fit() {
        // G76. Defect D2 of the edge-case audit: with the largest value
        // cap, a value of 65 450 bytes was left out with its key. It is
        // now cut to the room the line has, with the cut mark.
        let mut options = LineOptions::new();
        options.timestamps = false;
        options.set_max_value_bytes(65_536);
        for format in [LineFormat::Text, LineFormat::Json] {
            let closing = if format == LineFormat::Json { 2 } else { 1 };
            let head = line(format, &options, &[]).len() - closing;
            let key = match format {
                LineFormat::Text => " k=".len(),
                LineFormat::Json => ",\"k\":".len(),
            };
            // A value that fits is whole, to the byte. A text line
            // shows this one without quotes.
            let quotes = if format == LineFormat::Json { 2 } else { 0 };
            let whole = FIELD_LIMIT - head - key - quotes;
            // A value that is cut ends where two quotes and the longest
            // mark still fit after it.
            let cut_to = FIELD_LIMIT - head - key - 2 - MARK_RESERVE;
            assert!(whole > 65_300 && whole < 65_470, "{whole}");
            for length in [
                65_300usize,
                65_400,
                whole - 1,
                whole,
                whole + 1,
                65_470,
                65_536,
                70_000,
                1_000_000,
            ] {
                let value = "Q".repeat(length);
                let fields = [Field::new("k", Value::Str(&value))];
                let text = line(format, &options, &fields);
                assert!(text.len() <= LOG_MAX_LINE_BYTES, "{format:?} {length}");
                assert!(text.len() <= FIELD_LIMIT + closing, "{format:?} {length}");
                assert!(!text.contains("fields_dropped"), "{format:?} {length}");
                let kept = text.matches('Q').count();
                if length <= whole {
                    assert_eq!(kept, length, "{format:?} {length}");
                    assert!(!text.contains(CUT_MARK), "{format:?} {length}");
                } else {
                    assert_eq!(kept, cut_to, "{format:?} {length}");
                    let end = match format {
                        LineFormat::Text => format!("Q{CUT_MARK}\"\n"),
                        LineFormat::Json => format!("Q{CUT_MARK}\"}}\n"),
                    };
                    assert!(text.ends_with(&end), "{format:?} {length}");
                }
            }
            // The same with text that grows when it is escaped: the cut
            // is on a character border and no escape is torn.
            for piece in ["\u{1}", "\"", "\u{1f600}", "a\u{2028}"] {
                let value = piece.repeat(70_000);
                let fields = [Field::new("k", Value::Str(&value))];
                let text = line(format, &options, &fields);
                assert!(text.len() <= FIELD_LIMIT + closing, "{format:?} {piece:?}");
                assert!(text.len() > FIELD_LIMIT - 40, "{format:?} {piece:?}");
                assert!(text.contains(CUT_MARK));
                assert!(!text.contains("fields_dropped"));
                let escaped_piece = {
                    let mut one = String::new();
                    write_escaped(&mut one, piece, format.form()).unwrap();
                    one
                };
                let body = text
                    .split_once("k=\"")
                    .or_else(|| text.split_once("\"k\":\""))
                    .unwrap()
                    .1;
                let body = body.split_once(CUT_MARK).unwrap().0;
                // Whole pieces, and then at most the one character of
                // a piece that needs no escape.
                let whole = body.len() / escaped_piece.len();
                let rest = &body[whole * escaped_piece.len()..];
                assert_eq!(
                    &body[..body.len() - rest.len()],
                    escaped_piece.repeat(whole)
                );
                assert!(rest.is_empty() || (rest == "a" && piece.starts_with('a')));
            }
        }
        // Bytes, a `Display` value and an error are cut in the same way.
        let bytes = vec![0xABu8; 40_000];
        let text = "d".repeat(70_000);
        let error = Error::internal("a.b", "e".repeat(70_000));
        for format in [LineFormat::Text, LineFormat::Json] {
            for value in [
                Value::Bytes(&bytes),
                Value::Display(&text),
                Value::Debug(&text),
                Value::Error(&error),
            ] {
                let fields = [Field::new("k", value)];
                let text = line(format, &options, &fields);
                assert!(text.len() <= LOG_MAX_LINE_BYTES);
                assert!(text.len() > 64_000, "{format:?} {}", text.len());
                assert!(text.contains(CUT_MARK), "{format:?}");
                assert!(!text.contains("fields_dropped"), "{format:?}");
            }
        }
        // When not even the key and the mark fit, the field is left out
        // and counted.
        // And a value that has room only for its mark is the mark alone.
        for format in [LineFormat::Text, LineFormat::Json] {
            let closing = if format == LineFormat::Json { 2 } else { 1 };
            let empty = line(format, &options, &[Field::new("fill", Value::Str("x"))]);
            let key = match format {
                LineFormat::Text => " k=".len(),
                LineFormat::Json => ",\"k\":".len(),
            };
            let least = key + 2 + MARK_RESERVE;
            for (gap, shown, kept) in [
                (least, "", true),
                (least + 3, "som", true),
                (least - 7, "", false),
            ] {
                let fill = "x".repeat(FIELD_LIMIT - (empty.len() - closing) - gap + 1);
                let fields = [
                    Field::new("fill", Value::Str(&fill)),
                    Field::new("k", Value::Str("some text that is longer than the room")),
                ];
                let text = line(format, &options, &fields);
                let expected = match format {
                    LineFormat::Text => format!(" k=\"{shown}{CUT_MARK}\"\n"),
                    LineFormat::Json => format!(",\"k\":\"{shown}{CUT_MARK}\"}}\n"),
                };
                assert_eq!(text.ends_with(&expected), kept, "{format:?} {gap}");
                assert_eq!(text.contains("fields_dropped"), !kept, "{format:?} {gap}");
            }
        }
    }

    #[test]
    fn the_tail_of_an_error_object_is_never_longer_than_its_constant() {
        // The number behind `ERROR_JSON_TAIL`: the worst error there
        // is, with no room for any of its texts, still closes inside
        // the line.
        #[derive(Debug)]
        struct Deep;
        impl fmt::Display for Deep {
            fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
                Err(fmt::Error)
            }
        }
        impl std::error::Error for Deep {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                // A chain that never ends: the walk stops at 32 causes.
                Some(self)
            }
        }
        // A code of the longest kind there is, 64 bytes.
        let code: &'static str = "a.bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let code = &code[..64];
        assert!(crate::error::is_valid_code(code));
        let own = Error::new(ErrorKind::PermissionDenied, code, "m").with_source(Deep);
        assert_eq!(own.code(), code);
        assert!(ErrorKind::PermissionDenied.as_str().len() <= 32);
        let foreign: &(dyn std::error::Error + 'static) = &Deep;
        for error in [&own as &(dyn std::error::Error + 'static), foreign] {
            for cap in [0usize, 5, 65_536] {
                let mut out = Buf::new();
                out.write_str(&"x".repeat(FIELD_LIMIT - 400)).unwrap();
                let start = out.len();
                write_error_json(&mut out, cap, FIELD_LIMIT, error).unwrap();
                assert!(
                    out.len() <= FIELD_LIMIT,
                    "{} past the limit",
                    out.len() - FIELD_LIMIT
                );
                // With room, the punctuation alone is within the tail.
                let mut out = Buf::new();
                write_error_json(&mut out, 0, FIELD_LIMIT, error).unwrap();
                let texts = out.text.matches(FORMAT_ERROR_MARK).count() * FORMAT_ERROR_MARK.len()
                    + out.text.matches(CUT_MARK).count() * CUT_MARK.len();
                assert!(
                    out.len() - texts - "{\"message\":\"".len() <= ERROR_JSON_TAIL,
                    "{}",
                    out.len() - texts
                );
                let _ = start;
            }
        }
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
        let failure = write_all_bounded(&mut never, b"line\n").err().unwrap();
        assert_eq!(failure.error.kind(), std::io::ErrorKind::Interrupted);
        assert!(!failure.wrote_some);
        // Defect D6 of the edge-case audit: 1 024 retries, so the
        // 1 025th interrupted write in a row is the error. The random
        // source counts in the same way.
        assert_eq!(never.0, LOG_MAX_WRITE_INTERRUPTS + 1);
        assert_eq!(never.0, 1_025);
    }

    /// Answers `Interrupted` a set number of times, then takes
    /// everything.
    struct InterruptedFirst {
        left: usize,
        taken: Vec<u8>,
    }

    impl Write for InterruptedFirst {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if self.left > 0 {
                self.left -= 1;
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            self.taken.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_exact_number_of_interrupted_writes_that_is_borne() {
        // G80, defect D6: 1 024 interrupted writes in a row and then a
        // good one: the line is written. 1 025: an error.
        for (interrupts, ok) in [(0, true), (1_023, true), (1_024, true), (1_025, false)] {
            let mut writer = InterruptedFirst {
                left: interrupts,
                taken: Vec::new(),
            };
            let result = write_all_bounded(&mut writer, b"line\n");
            assert_eq!(result.is_ok(), ok, "{interrupts}");
            assert_eq!(
                writer.taken.as_slice(),
                if ok { &b"line\n"[..] } else { &b""[..] }
            );
        }
        assert_eq!(
            crate::limits::LOG_MAX_WRITE_INTERRUPTS,
            crate::limits::RANDOM_MAX_INTERRUPTS
        );
    }

    /// Takes `take` bytes of the first line it is given, then fails
    /// once with `kind`; after that it takes everything.
    struct Torn {
        take: usize,
        kind: Option<std::io::ErrorKind>,
        out: Vec<u8>,
    }

    impl Write for Torn {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if self.take > 0 {
                let count = self.take.min(bytes.len());
                self.out.extend_from_slice(&bytes[..count]);
                self.take -= count;
                return Ok(count);
            }
            if let Some(kind) = self.kind.take() {
                return Err(kind.into());
            }
            self.out.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn output(writer: impl Write + Send + 'static) -> Output {
        Output {
            writer: Box::new(writer),
            in_line: false,
        }
    }

    #[test]
    fn a_half_written_line_is_ended_before_the_next_record() {
        // Finding S3 of the security review, at the seam.
        for take in [1usize, 3, 5] {
            let torn = Torn {
                take,
                kind: Some(std::io::ErrorKind::WouldBlock),
                out: Vec::new(),
            };
            let mut output = output(torn);
            assert!(write_line_to(&mut output, b"first\n").is_err());
            assert!(output.in_line);
            write_line_to(&mut output, b"second\n").unwrap();
            assert!(!output.in_line);
            write_line_to(&mut output, b"third\n").unwrap();
        }
        // The bytes, read back through a writer the test can see.
        use std::sync::Arc;
        #[derive(Clone)]
        struct Seen(Arc<Mutex<Torn>>);
        impl Write for Seen {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().write(bytes)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        for take in 0..=6usize {
            let seen = Seen(Arc::new(Mutex::new(Torn {
                take,
                kind: Some(std::io::ErrorKind::WouldBlock),
                out: Vec::new(),
            })));
            let mut output = output(seen.clone());
            let first = write_line_to(&mut output, b"first\n");
            let second = write_line_to(&mut output, b"second\n");
            assert_eq!(second.is_ok(), take != 6);
            write_line_to(&mut output, b"third\n").unwrap();
            let out = String::from_utf8(seen.0.lock().unwrap().out.clone()).unwrap();
            let expected = match take {
                // Nothing was taken: no half line, no empty line.
                0 => {
                    assert!(first.is_err());
                    "second\nthird\n".to_string()
                }
                // The whole line was taken (6 bytes): no error at all;
                // the error then hits the second line with nothing taken.
                6 => {
                    assert!(first.is_ok());
                    "first\nthird\n".to_string()
                }
                _ => {
                    assert!(first.is_err());
                    format!("{}\nsecond\nthird\n", &"first\n"[..take])
                }
            };
            assert_eq!(out, expected, "take {take}");
        }
    }

    #[test]
    fn a_line_break_that_is_refused_keeps_the_next_record_out() {
        // The writer takes half a line and then refuses everything: no
        // record is glued to the half line, and the note stays.
        struct HalfThenNothing(usize, Vec<u8>);
        impl Write for HalfThenNothing {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                if self.0 > 0 {
                    self.0 -= 1;
                    self.1.push(bytes[0]);
                    return Ok(1);
                }
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut output = output(HalfThenNothing(2, Vec::new()));
        assert!(write_line_to(&mut output, b"first\n").is_err());
        for _ in 0..5 {
            assert!(write_line_to(&mut output, b"next\n").is_err());
            assert!(output.in_line);
        }
    }

    #[test]
    fn a_writer_that_panics_leaves_the_note_set() {
        struct Bomb(bool);
        impl Write for Bomb {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                if core::mem::take(&mut self.0) {
                    panic!("writer");
                }
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let shared = SharedWriter::new(Box::new(Bomb(true)));
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut output = shared.0.lock().unwrap();
            let _ = write_line_to(&mut output, b"first\n");
        }));
        assert!(caught.is_err());
        let mut output = shared.0.lock().unwrap_or_else(PoisonError::into_inner);
        assert!(output.in_line);
        write_line_to(&mut output, b"second\n").unwrap();
        assert!(!output.in_line);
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
        let failure = write_all_bounded(&mut Zero, b"x").err().unwrap();
        assert_eq!(failure.error.kind(), std::io::ErrorKind::WriteZero);
        assert!(!failure.wrote_some);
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
        let mut capped = Capped::new(&mut out, Form::Text, 5, NO_LINE_LIMIT, true);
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
    fn the_capped_writer_stops_where_the_line_has_no_more_room() {
        // Nothing is stored past the room, however much is written.
        for bare_allowed in [true, false] {
            let mut out = Buf::new();
            out.write_str("head \"").unwrap();
            let hard = 100usize;
            let mut capped = Capped::new(&mut out, Form::Json, usize::MAX, hard, bare_allowed);
            let piece = "\u{1}".repeat(LOG_MAX_LINE_BYTES);
            assert!(capped.write_str(&piece).is_err());
            assert!(capped.cut);
            assert!(capped.write_str("x").is_err());
            assert!(capped.out.len() <= hard);
            assert_eq!(capped.close(Err(fmt::Error)), Ok(true));
            // Whole escapes, then the mark, and room for the quote.
            let body = out.text.strip_prefix("head \"").unwrap();
            let escapes = body.strip_suffix(CUT_MARK).unwrap();
            assert_eq!(escapes, "\\u0001".repeat(escapes.len() / 6));
            assert!(out.len() <= hard);
            assert!(out.len() > hard - MARK_RESERVE - 6);
        }
        // A text that ends exactly where the room ends is whole.
        let mut out = Buf::new();
        let mut capped = Capped::new(&mut out, Form::Text, usize::MAX, 10, false);
        assert!(capped.write_str("12345").is_ok());
        assert!(capped.write_str("67890").is_ok());
        assert_eq!(capped.close(Ok(())), Ok(false));
        assert_eq!(out.text, "1234567890");
        // One byte more and it is cut back to where the mark fits. The
        // room is too small for the mark here, so nothing of it stays.
        let mut out = Buf::new();
        let mut capped = Capped::new(&mut out, Form::Text, usize::MAX, 10, false);
        assert!(capped.write_str("12345").is_ok());
        assert!(capped.write_str("678901").is_err());
        assert_eq!(capped.close(Ok(())), Ok(true));
        assert_eq!(out.text, CUT_MARK);
        // A value of bare bytes may use the two bytes of its quotes.
        let mut out = Buf::new();
        let mut capped = Capped::new(&mut out, Form::Text, usize::MAX, 10, true);
        assert!(capped.write_str("123456789012").is_ok());
        assert_eq!(capped.close(Ok(())), Ok(false));
        assert_eq!(out.text, "123456789012");
        // Not when it turns out to need quotes.
        let mut out = Buf::new();
        let mut capped = Capped::new(&mut out, Form::Text, usize::MAX, 30, true);
        assert!(capped.write_str("1234567890123456789012345678901").is_ok());
        // The space is taken (the value was bare so far and had room);
        // when the text ends it is seen to need quotes, and is cut.
        assert!(capped.write_str(" ").is_ok());
        assert_eq!(capped.close(Ok(())), Ok(true));
        assert_eq!(out.text, format!("1234567890123456{CUT_MARK}"));
        // A value that fails after it passed the safe place gets its
        // mark all the same, inside the room.
        let mut out = Buf::new();
        let mut capped = Capped::new(&mut out, Form::Text, usize::MAX, 30, false);
        assert!(capped.write_str("12345678901234567890").is_ok());
        assert_eq!(capped.close(Err(fmt::Error)), Ok(true));
        assert_eq!(out.text, format!("1234567890123456{FORMAT_ERROR_MARK}"));
        assert_eq!(out.len(), 30);
    }

    #[test]
    fn a_buffer_that_was_refused_memory_takes_nothing_more() {
        let mut out = Buf::new();
        out.write_str("kept").unwrap();
        out.failed = true;
        assert!(out.write_str("lost").is_err());
        assert!(out.push_char('x').is_err());
        assert_eq!(out.text, "kept");
        let mut capped = Capped::new(&mut out, Form::Text, 10, NO_LINE_LIMIT, true);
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
