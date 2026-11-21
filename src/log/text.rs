// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The sink that writes text lines to any writer.
//!
//! Not implemented yet: `write` is a stub (package G2). The option
//! methods are final.
#![allow(dead_code, unused_imports, unused_variables)] // SKELETON: remove when the file is written

use std::io::Write;
use std::sync::Mutex;
use std::time::SystemTime;

use super::line::{LineFormat, LineOptions};
use super::logger::Sink;
use super::record::Record;
use crate::error::Result;
use crate::util::stub;

/// A sink that writes one text line per record to a writer.
///
/// It does not buffer: each record is one `write_all`, so nothing is
/// lost when the program ends.
pub struct TextSink {
    writer: Mutex<Box<dyn Write + Send>>,
    options: LineOptions,
}

impl TextSink {
    /// Writes to the standard error stream.
    pub fn stderr() -> Self {
        Self::new(std::io::stderr())
    }

    /// Writes to the standard output stream.
    pub fn stdout() -> Self {
        Self::new(std::io::stdout())
    }

    /// Writes to any writer: a file, a pipe, a buffer.
    pub fn new(writer: impl Write + Send + 'static) -> Self {
        TextSink {
            writer: Mutex::new(Box::new(writer)),
            options: LineOptions::new(),
        }
    }

    /// Whether each line carries the time. Default `true`.
    #[must_use]
    pub fn timestamps(mut self, yes: bool) -> Self {
        self.options.timestamps = yes;
        self
    }

    /// Sets the clock that gives the time of each line, so that tests
    /// get fixed times. Without it, a line shows the time its record was
    /// made.
    #[must_use]
    pub fn clock(mut self, now: fn() -> SystemTime) -> Self {
        self.options.clock = Some(now);
        self
    }

    /// Adds words to the redaction list: a field whose key contains one
    /// of them, in any case, is written as `[redacted]`.
    #[must_use]
    pub fn redact_keys(mut self, keys: &[&str]) -> Self {
        self.options.add_redacted_words(keys);
        self
    }

    /// Whether the built-in redaction list is used. Default `true`. A
    /// `Secret` is redacted either way.
    #[must_use]
    pub fn default_redaction(mut self, yes: bool) -> Self {
        self.options.redact.use_defaults = yes;
        self
    }

    /// The longest value in bytes before it is cut. Default 2 048, at
    /// most 65 536.
    #[must_use]
    pub fn max_value_bytes(mut self, max: usize) -> Self {
        self.options.set_max_value_bytes(max);
        self
    }
}

impl Sink for TextSink {
    fn write(&self, record: &Record<'_>) -> Result<()> {
        stub()
    }
}
