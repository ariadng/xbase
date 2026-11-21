// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Building one output line from a record: caps, key cleaning, the
//! duplicate-key rule.
//!
//! Not implemented yet (package G2). `LineOptions` is the settled set of
//! options that the text, JSON and memory sinks share.
#![allow(dead_code, unused_variables)] // SKELETON: remove when the file is written

use std::time::SystemTime;

use super::record::Record;
use super::redact::Redact;
use crate::error::Result;
use crate::limits::{LOG_DEFAULT_VALUE_BYTES, LOG_MAX_VALUE_BYTES};
use crate::util::stub;

/// The two line formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineFormat {
    /// `2026-11-21T15:36:02.123Z WARN  audit "login failed" user=alice`
    Text,
    /// `{"ts":"...","level":"warn","target":"audit","msg":"login failed","user":"alice"}`
    Json,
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

    /// Sets the value cap, held to 65 536 bytes at most.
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

/// Builds the whole line for one record, with its line break at the end.
pub(crate) fn build_line(
    format: LineFormat,
    options: &LineOptions,
    record: &Record<'_>,
) -> Result<String> {
    stub()
}
