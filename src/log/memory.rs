// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The sink that keeps lines in memory, for tests.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use super::line::{LineFormat, LineOptions, build_line};
use super::logger::Sink;
use super::record::Record;
use crate::error::{Error, ErrorKind, Result, codes};
use crate::limits::MEMORY_SINK_MAX_LINES;

/// A sink that keeps its lines in memory, so a test can read them back.
///
/// The lines are the ones a [`TextSink`](super::TextSink) or a
/// [`JsonSink`](super::JsonSink) would write, with the same escaping,
/// redaction and size limits, but without the time, so the output is
/// the same on every run. A clone shares the same lines. At most 10 000
/// lines are kept; the oldest are dropped first.
///
/// # Examples
///
/// ```
/// use xbase::log::{Field, Level, Logger, MemorySink, ToValue};
///
/// let sink = MemorySink::json();
/// let logger = Logger::new(sink.clone());
/// logger.log(Level::Info, "mylib", &"done", &[Field::new("count", 2.to_value())]);
///
/// assert_eq!(
///     sink.lines(),
///     [r#"{"level":"info","target":"mylib","msg":"done","count":2}"#]
/// );
/// ```
#[derive(Clone)]
pub struct MemorySink {
    lines: Arc<Mutex<VecDeque<String>>>,
    format: LineFormat,
    options: LineOptions,
}

impl MemorySink {
    /// A sink that keeps text lines.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Field, Level, Logger, MemorySink, ToValue};
    ///
    /// let sink = MemorySink::text();
    /// let logger = Logger::new(sink.clone());
    /// logger.log(
    ///     Level::Warn,
    ///     "audit",
    ///     &"login failed",
    ///     &[
    ///         Field::new("user", "alice".to_value()),
    ///         Field::new("note", "two words".to_value()),
    ///     ],
    /// );
    ///
    /// assert_eq!(
    ///     sink.lines(),
    ///     [r#"WARN  audit "login failed" user=alice note="two words""#]
    /// );
    /// ```
    pub fn text() -> MemorySink {
        MemorySink::with_format(LineFormat::Text)
    }

    /// A sink that keeps JSON lines.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Field, Level, Logger, MemorySink, ToValue};
    ///
    /// let sink = MemorySink::json();
    /// let logger = Logger::new(sink.clone());
    /// logger.log(
    ///     Level::Warn,
    ///     "audit",
    ///     &"login failed",
    ///     &[Field::new("password", "hunter2".to_value())],
    /// );
    ///
    /// assert_eq!(
    ///     sink.lines(),
    ///     [r#"{"level":"warn","target":"audit","msg":"login failed","password":"[redacted]"}"#]
    /// );
    /// ```
    pub fn json() -> MemorySink {
        MemorySink::with_format(LineFormat::Json)
    }

    fn with_format(format: LineFormat) -> MemorySink {
        let mut options = LineOptions::new();
        options.timestamps = false;
        MemorySink {
            lines: Arc::new(Mutex::new(VecDeque::new())),
            format,
            options,
        }
    }

    /// A copy of the lines so far, oldest first, without their line
    /// breaks.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Level, Logger, MemorySink};
    ///
    /// let sink = MemorySink::text();
    /// let logger = Logger::new(sink.clone());
    /// assert!(sink.lines().is_empty());
    ///
    /// logger.log(Level::Info, "app", &"one", &[]);
    /// logger.log(Level::Error, "app", &"two", &[]);
    /// assert_eq!(sink.lines(), [r#"INFO  app "one""#, r#"ERROR app "two""#]);
    /// ```
    pub fn lines(&self) -> Vec<String> {
        let lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        lines.iter().cloned().collect()
    }

    /// Forgets all lines.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Level, Logger, MemorySink};
    ///
    /// let sink = MemorySink::text();
    /// let logger = Logger::new(sink.clone());
    /// logger.log(Level::Info, "app", &"one", &[]);
    /// sink.clear();
    /// assert!(sink.lines().is_empty());
    ///
    /// logger.log(Level::Info, "app", &"two", &[]);
    /// assert_eq!(sink.lines().len(), 1);
    /// ```
    pub fn clear(&self) {
        let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        lines.clear();
    }
}

impl Sink for MemorySink {
    fn write(&self, record: &Record<'_>) -> Result<()> {
        let mut line = build_line(self.format, &self.options, record)?;
        if line.ends_with('\n') {
            line.pop();
        }
        let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        while lines.len() >= MEMORY_SINK_MAX_LINES {
            lines.pop_front();
        }
        if lines.try_reserve(1).is_err() {
            return Err(Error::new(
                ErrorKind::OutOfMemory,
                codes::ALLOC_FAILED,
                "the memory for a log line could not be allocated",
            ));
        }
        lines.push_back(line);
        Ok(())
    }
}
