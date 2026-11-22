// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The sink that writes JSON lines to any writer.

use std::io::Write;
use std::time::SystemTime;

use super::line::{LineFormat, LineOptions, SharedWriter, flush_writer, write_record};
use super::logger::Sink;
use super::record::Record;
use crate::error::Result;

/// A sink that writes one JSON line per record to a writer.
///
/// # The line
///
/// ```text
/// {"ts":"2026-11-21T15:36:02.123Z","level":"warn","target":"audit","msg":"login failed","user":"alice","tries":3,"note":"two words"}
/// ```
///
/// One JSON object per line: `ts` (UTC, milliseconds, always 24
/// characters), `level` in lower case, `target`, `msg`, then one member
/// per field, in the order given.
///
/// - Every line is valid JSON (RFC 8259) for every input, and no key is
///   in it twice.
/// - In strings and keys, the quote, the backslash, every control
///   character, every character that changes the direction of text,
///   every invisible character and every space that is not the plain
///   space is escaped (`\n`, `\"`, `\u202e`, a surrogate pair above
///   U+FFFF; the list is in the docs of
///   [`xbase::error`](mod@crate::error)). So one record is one line, and
///   nothing in the data can drive a terminal. Other text is written
///   as it is, in UTF-8. An emoji is too; the variation selector or
///   the joiner that some emoji carry is escaped, and a JSON reader
///   gets it back.
/// - Whole numbers are JSON numbers. A float is a JSON number in the
///   shortest form that reads back the same; NaN and the infinities are
///   the strings `"NaN"`, `"inf"` and `"-inf"`, because JSON has no such
///   numbers. `None` is `null`. Bytes are a string of lower-case hex.
/// - An error is an object: `{"message":…,"causes":[…]}`, with at most
///   32 causes. When it is an [`Error`](crate::Error) of this crate,
///   `"code"` and `"kind"` come after the message. The message is the
///   text the error prints with `{}`, escaped once, as JSON: a reader
///   gets back the context frames and the message as they were given.
///   A cause that only repeats the message above it (the std error
///   inside an error made by `?`) is left out of `causes`.
/// - An `f32` is printed as an `f32`: `0.1`, not `0.10000000149011612`.
///
/// # Keys
///
/// A key is cut at 64 bytes and an empty key is `_`. A field cannot
/// take the place of a part of the line itself: a key equal to `ts`,
/// `level`, `target`, `msg` or `fields_dropped`, or to the key of an
/// earlier field of the same record, gets `_2`, `_3`, ... until it is
/// free.
///
/// # What is hidden
///
/// - A [`Secret`](crate::Secret) and a [`redacted`](super::redacted)
///   value are always written as `[redacted]`. No option changes that.
/// - A field is also written as `[redacted]`, whatever its value, when
///   its key, in lower case and with everything but the letters `a` to
///   `z` and the digits taken out, **contains** one of these words,
///   folded the same way: `password`, `passwd`, `secret`, `token`,
///   `authorization`, `api_key`, `apikey`, `cookie`, `credential`,
///   `private_key`, `session`. So `user_password`, `X-Api-Key`,
///   `apiKey`, `privateKey` and `private.key` are all hidden, and so
///   are `pass word`, `pass/word` and a key with a tab or an invisible
///   character inside the word: what would read as a hidden word in a
///   line is hidden. This hides too much now and then (`token_count`);
///   that is the safe side. See
///   [`redact_keys`](JsonSink::redact_keys) and
///   [`default_redaction`](JsonSink::default_redaction).
/// - **A key longer than 1 024 bytes is always hidden, without being
///   read.** So the time spent on a key has a fixed bound, also when
///   the key came from outside.
/// - Not hidden by these words: `pwd`, `pass`, `auth`, `bearer`, `key`,
///   `access_key`, `jwt`, `signature`, `otp`, `pin`, `cvv`,
///   `card_number`, `dsn`, `database_url`, and a key spelled with
///   look-alike letters (a Cyrillic `а` in `pаssword`). Add the words
///   your program needs.
/// - **The message is not looked at.** A password inside the message
///   text is written. Put data into fields, not into the message.
/// - **The text of a value is not looked at either.** What a
///   [`display`](super::display) or [`debug`](super::debug) value
///   prints is written as it is; only the key of the field and the
///   `Secret` type hide.
///
/// # Size limits
///
/// Sizes are counted in bytes **as the line holds them, after
/// escaping**: a line feed counts 2, U+0001 counts 5 in a text line and
/// 6 in a JSON line. A text that is too long is cut on a character
/// border so that what is kept fits, and `…[cut]` is put after it. The
/// mark and the quotes are not counted. Data cannot make a text longer
/// than its limit by being made of characters that grow when escaped.
///
/// | What | Limit |
/// |---|---|
/// | message | 8 192 bytes |
/// | target | 2 048 bytes |
/// | key | 64 bytes before escaping (cut without a mark) |
/// | value | 2 048 bytes; see [`max_value_bytes`](JsonSink::max_value_bytes) |
/// | fields | 64 |
/// | line | 65 536 bytes, the line break counted |
///
/// The value limit holds for text, bytes (counted as hex digits),
/// `Display` and `Debug` values and errors (the message and all causes
/// together; in a JSON line the member names of the error object, under
/// 300 bytes, come on top). Numbers, booleans, `null` and `[redacted]`
/// are never cut. A `Display` value is stopped at the limit: what it
/// writes after that is not kept anywhere, so it cannot use up memory.
/// A `Display` value that fails has `[format error]` after what it
/// wrote.
///
/// The time, level, target and message always fit in a line. The
/// fields are written in two rounds:
///
/// 1. They are tried one by one, in the order given. A field that fits
///    is written, whole or cut at the value limit. A field that would
///    make the line too long is **set aside, and only that field**: the
///    fields after it are still tried, each by itself. So a long field
///    never takes the room of a later one.
/// 2. The fields that were set aside are then written after the
///    others, in their order, each **cut to the room that is left**,
///    with `…[cut]` after it. A long value is shown cut, with its key;
///    it is not left out. A `Display` or `Debug` value of such a field
///    is asked for its text a second time.
///
/// A field is lost only when the line has no room even for its key,
/// two quotes and the mark, or when its value is of a kind that is
/// never cut (a number, a boolean, `null`, `[redacted]`). When fields
/// were lost, for this reason or because there were more than 64, the
/// line ends with `fields_dropped` and their number. The last 64 bytes
/// of a line are kept free for that, so it always fits, and fields
/// fill a line up to 65 472 bytes. A line is never cut inside an
/// escape, and no quote is left open.
///
/// With the default value limit the first 20 fields of a record always
/// fit whole, whatever data is in them and in the message. A record
/// with more and larger fields can fill the line; fields that find no
/// room are then lost and counted. **Put the fields that matter
/// first.**
///
/// # Writing
///
/// The sink does not buffer. Each record is built in memory of its own
/// and handed to the writer in one go while a lock is held, so
/// lines of different threads never mix and nothing is lost when the
/// program ends.
///
/// **One record never shares a line with another, also when the writer
/// fails.** When memory for the line is refused, or the writer fails
/// before it took a byte, the record is dropped and nothing of it is
/// written. When the writer takes a part of the line and then fails (a
/// full pipe in non-blocking mode, a full disk), that half line stays
/// in the output; the sink remembers it, and the next record begins
/// with a line break. The half line is then one broken line by itself,
/// and every later record starts at the start of a line. The same is
/// done after a writer that panicked: nobody can say how much it
/// wrote, so the next record begins with a line break, which gives an
/// empty line when the writer had written nothing. Every such record
/// is counted in [`stats`](super::stats).
///
/// A write that the writer reports as interrupted is tried again,
/// 1 024 times in a row at most; the 1 025th interrupted write in a
/// row drops the record, which is counted, so a writer that is
/// interrupted for ever cannot hold a log call. A writer that waits
/// holds the log call for as long as it waits. On a pipe, lines longer
/// than the system's `PIPE_BUF` (4 096 bytes on Linux) can still mix
/// with the output of *another program* that writes to the same pipe.
///
/// # Examples
///
/// ```
/// use std::time::{Duration, SystemTime, UNIX_EPOCH};
/// use xbase::log::{Field, Level, Logger, JsonSink, ToValue};
/// # use std::sync::{Arc, Mutex};
/// # #[derive(Clone, Default)]
/// # struct Shared(Arc<Mutex<Vec<u8>>>);
/// # impl std::io::Write for Shared {
/// #     fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
/// #         self.0.lock().unwrap().extend_from_slice(bytes);
/// #         Ok(bytes.len())
/// #     }
/// #     fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
/// # }
/// # impl Shared {
/// #     fn text(&self) -> String { String::from_utf8(self.0.lock().unwrap().clone()).unwrap() }
/// # }
///
/// fn fixed() -> SystemTime {
///     UNIX_EPOCH + Duration::from_millis(1_795_275_362_123)
/// }
///
/// let out = Shared::default(); // any `Write + Send` will do
/// let logger = Logger::new(JsonSink::new(out.clone()).clock(fixed));
/// logger.log(
///     Level::Warn,
///     "audit",
///     &"login failed",
///     &[
///         Field::new("user", "alice".to_value()),
///         Field::new("tries", 3.to_value()),
///         Field::new("note", "two words".to_value()),
///     ],
/// );
/// assert_eq!(
///     out.text(),
///     "{\"ts\":\"2026-11-21T15:36:02.123Z\",\"level\":\"warn\",\"target\":\"audit\",\
///      \"msg\":\"login failed\",\"user\":\"alice\",\"tries\":3,\"note\":\"two words\"}\n"
/// );
/// ```
pub struct JsonSink {
    writer: SharedWriter,
    options: LineOptions,
}

impl JsonSink {
    /// Writes to the standard error stream.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Level, LevelFilter, Logger, JsonSink};
    ///
    /// let logger = Logger::new(JsonSink::stderr()).with_level(LevelFilter::Warn);
    /// logger.log(Level::Info, "app", &"below the level: not written", &[]);
    /// ```
    pub fn stderr() -> Self {
        Self::new(std::io::stderr())
    }

    /// Writes to the standard output stream.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Level, LevelFilter, Logger, JsonSink};
    ///
    /// let logger = Logger::new(JsonSink::stdout()).with_level(LevelFilter::Warn);
    /// logger.log(Level::Info, "app", &"below the level: not written", &[]);
    /// ```
    pub fn stdout() -> Self {
        Self::new(std::io::stdout())
    }

    /// Writes to any writer: a file, a pipe, a buffer.
    ///
    /// The sink does not buffer, and each line is written in one go. If
    /// the writer buffers (a `BufWriter`), call
    /// [`Logger::flush`](super::Logger::flush) before the program ends.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Field, Level, Logger, JsonSink, ToValue};
    /// # use std::sync::{Arc, Mutex};
    /// # #[derive(Clone, Default)]
    /// # struct Shared(Arc<Mutex<Vec<u8>>>);
    /// # impl std::io::Write for Shared {
    /// #     fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
    /// #         self.0.lock().unwrap().extend_from_slice(bytes);
    /// #         Ok(bytes.len())
    /// #     }
    /// #     fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    /// # }
    /// # impl Shared {
    /// #     fn text(&self) -> String { String::from_utf8(self.0.lock().unwrap().clone()).unwrap() }
    /// # }
    ///
    /// let out = Shared::default();
    /// let logger = Logger::new(JsonSink::new(out.clone()).timestamps(false));
    /// logger.log(Level::Info, "app", &"listening", &[Field::new("port", 8080.to_value())]);
    /// assert_eq!(out.text(), "{\"level\":\"info\",\"target\":\"app\",\"msg\":\"listening\",\"port\":8080}\n");
    /// ```
    pub fn new(writer: impl Write + Send + 'static) -> Self {
        JsonSink {
            writer: SharedWriter::new(Box::new(writer)),
            options: LineOptions::new(),
        }
    }

    /// Whether each line carries the time. Default `true`.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Level, Logger, JsonSink};
    /// # use std::sync::{Arc, Mutex};
    /// # #[derive(Clone, Default)]
    /// # struct Shared(Arc<Mutex<Vec<u8>>>);
    /// # impl std::io::Write for Shared {
    /// #     fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
    /// #         self.0.lock().unwrap().extend_from_slice(bytes);
    /// #         Ok(bytes.len())
    /// #     }
    /// #     fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    /// # }
    /// # impl Shared {
    /// #     fn text(&self) -> String { String::from_utf8(self.0.lock().unwrap().clone()).unwrap() }
    /// # }
    ///
    /// let out = Shared::default();
    /// let logger = Logger::new(JsonSink::new(out.clone()).timestamps(false));
    /// logger.log(Level::Info, "app", &"started", &[]);
    /// assert_eq!(out.text(), "{\"level\":\"info\",\"target\":\"app\",\"msg\":\"started\"}\n");
    /// ```
    #[must_use]
    pub fn timestamps(mut self, yes: bool) -> Self {
        self.options.timestamps = yes;
        self
    }

    /// Sets the clock that gives the time of each line, so that tests
    /// get fixed times. Without it, a line shows the time its record was
    /// made.
    ///
    /// The time is written in UTC with milliseconds, always 24
    /// characters. A time before the year 0 is written as
    /// `0000-01-01T00:00:00.000Z` and one after the year 9999 as
    /// `9999-12-31T23:59:59.999Z`.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::time::{Duration, SystemTime, UNIX_EPOCH};
    /// use xbase::log::{Level, Logger, JsonSink};
    /// # use std::sync::{Arc, Mutex};
    /// # #[derive(Clone, Default)]
    /// # struct Shared(Arc<Mutex<Vec<u8>>>);
    /// # impl std::io::Write for Shared {
    /// #     fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
    /// #         self.0.lock().unwrap().extend_from_slice(bytes);
    /// #         Ok(bytes.len())
    /// #     }
    /// #     fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    /// # }
    /// # impl Shared {
    /// #     fn text(&self) -> String { String::from_utf8(self.0.lock().unwrap().clone()).unwrap() }
    /// # }
    ///
    /// fn fixed() -> SystemTime {
    ///     UNIX_EPOCH + Duration::from_millis(1_795_275_362_123)
    /// }
    ///
    /// let out = Shared::default();
    /// let logger = Logger::new(JsonSink::new(out.clone()).clock(fixed));
    /// logger.log(Level::Info, "app", &"started", &[]);
    /// assert_eq!(out.text(), "{\"ts\":\"2026-11-21T15:36:02.123Z\",\"level\":\"info\",\"target\":\"app\",\"msg\":\"started\"}\n");
    /// ```
    #[must_use]
    pub fn clock(mut self, now: fn() -> SystemTime) -> Self {
        self.options.clock = Some(now);
        self
    }

    /// Adds words to the redaction list: a field whose key contains one
    /// of them is written as `[redacted]`.
    ///
    /// Keys and words are compared in lower case, with `-`, `.` and the
    /// space read as `_`. The built-in list stays on. An empty word
    /// hides nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Field, Level, Logger, JsonSink, ToValue};
    /// # use std::sync::{Arc, Mutex};
    /// # #[derive(Clone, Default)]
    /// # struct Shared(Arc<Mutex<Vec<u8>>>);
    /// # impl std::io::Write for Shared {
    /// #     fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
    /// #         self.0.lock().unwrap().extend_from_slice(bytes);
    /// #         Ok(bytes.len())
    /// #     }
    /// #     fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    /// # }
    /// # impl Shared {
    /// #     fn text(&self) -> String { String::from_utf8(self.0.lock().unwrap().clone()).unwrap() }
    /// # }
    ///
    /// let out = Shared::default();
    /// let sink = JsonSink::new(out.clone()).timestamps(false).redact_keys(&["card"]);
    /// let logger = Logger::new(sink);
    /// logger.log(
    ///     Level::Info,
    ///     "app",
    ///     &"paid",
    ///     &[
    ///         Field::new("card_number", "4111111111111111".to_value()),
    ///         Field::new("amount", 12.to_value()),
    ///     ],
    /// );
    /// assert_eq!(out.text(), "{\"level\":\"info\",\"target\":\"app\",\"msg\":\"paid\",\"card_number\":\"[redacted]\",\"amount\":12}\n");
    /// ```
    #[must_use]
    pub fn redact_keys(mut self, keys: &[&str]) -> Self {
        self.options.add_redacted_words(keys);
        self
    }

    /// Whether the built-in redaction list is used. Default `true`.
    ///
    /// With `false`, only words added with
    /// [`redact_keys`](JsonSink::redact_keys) hide a field by its key. A
    /// [`Secret`](crate::Secret) is redacted either way.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::Secret;
    /// use xbase::log::{Field, Level, Logger, JsonSink, ToValue};
    /// # use std::sync::{Arc, Mutex};
    /// # #[derive(Clone, Default)]
    /// # struct Shared(Arc<Mutex<Vec<u8>>>);
    /// # impl std::io::Write for Shared {
    /// #     fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
    /// #         self.0.lock().unwrap().extend_from_slice(bytes);
    /// #         Ok(bytes.len())
    /// #     }
    /// #     fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    /// # }
    /// # impl Shared {
    /// #     fn text(&self) -> String { String::from_utf8(self.0.lock().unwrap().clone()).unwrap() }
    /// # }
    ///
    /// let out = Shared::default();
    /// let sink = JsonSink::new(out.clone()).timestamps(false).default_redaction(false);
    /// let logger = Logger::new(sink);
    /// let key = Secret::new(String::from("hunter2"));
    /// logger.log(
    ///     Level::Info,
    ///     "app",
    ///     &"counted",
    ///     &[
    ///         Field::new("token_count", 3.to_value()),
    ///         Field::new("key", key.to_value()),
    ///     ],
    /// );
    /// assert_eq!(out.text(), "{\"level\":\"info\",\"target\":\"app\",\"msg\":\"counted\",\"token_count\":3,\"key\":\"[redacted]\"}\n");
    /// ```
    #[must_use]
    pub fn default_redaction(mut self, yes: bool) -> Self {
        self.options.redact.use_defaults = yes;
        self
    }

    /// The longest value in bytes before it is cut. Default 2 048.
    ///
    /// A number above 65 536 is taken as 65 536. There is no lower
    /// limit: with 0, every value that is not empty is only the cut
    /// mark. Numbers, booleans and `null` are never cut.
    ///
    /// A line is at most 65 536 bytes. A value that does not fit into
    /// what is left of its line is cut to fit, with the cut mark, and
    /// written after the fields that fit whole; see "Size limits" at
    /// the type. So with a limit close to 65 536 a large value is cut
    /// to the room the line has, which is less than the limit.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Field, Level, Logger, JsonSink, ToValue};
    /// # use std::sync::{Arc, Mutex};
    /// # #[derive(Clone, Default)]
    /// # struct Shared(Arc<Mutex<Vec<u8>>>);
    /// # impl std::io::Write for Shared {
    /// #     fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
    /// #         self.0.lock().unwrap().extend_from_slice(bytes);
    /// #         Ok(bytes.len())
    /// #     }
    /// #     fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    /// # }
    /// # impl Shared {
    /// #     fn text(&self) -> String { String::from_utf8(self.0.lock().unwrap().clone()).unwrap() }
    /// # }
    ///
    /// let out = Shared::default();
    /// let sink = JsonSink::new(out.clone()).timestamps(false).max_value_bytes(4);
    /// let logger = Logger::new(sink);
    /// logger.log(
    ///     Level::Info,
    ///     "app",
    ///     &"read",
    ///     &[
    ///         Field::new("body", "abcdefghij".to_value()),
    ///         Field::new("size", 10.to_value()),
    ///     ],
    /// );
    /// assert_eq!(out.text(), "{\"level\":\"info\",\"target\":\"app\",\"msg\":\"read\",\"body\":\"abcd…[cut]\",\"size\":10}\n");
    /// ```
    #[must_use]
    pub fn max_value_bytes(mut self, max: usize) -> Self {
        self.options.set_max_value_bytes(max);
        self
    }
}

impl Sink for JsonSink {
    fn write(&self, record: &Record<'_>) -> Result<()> {
        write_record(&self.writer, LineFormat::Json, &self.options, record)
    }

    fn flush(&self) -> Result<()> {
        flush_writer(&self.writer)
    }
}
