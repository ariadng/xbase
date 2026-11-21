// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The sink that keeps lines in memory, for tests.
//!
//! Not implemented yet (package G2).
#![allow(dead_code, unused_variables)] // SKELETON: remove when the file is written

use std::sync::{Arc, Mutex};

use super::line::{LineFormat, LineOptions};
use super::logger::Sink;
use super::record::Record;
use crate::error::Result;
use crate::util::stub;

/// A sink that keeps its lines in memory, so a test can read them back.
///
/// Lines carry no time, so the output is the same on every run. A clone
/// shares the same lines. At most 10 000 lines are kept; the oldest are
/// dropped first.
#[derive(Clone)]
pub struct MemorySink {
    lines: Arc<Mutex<Vec<String>>>,
    format: LineFormat,
    options: LineOptions,
}

impl MemorySink {
    /// A sink that keeps text lines.
    pub fn text() -> MemorySink {
        MemorySink::with_format(LineFormat::Text)
    }

    /// A sink that keeps JSON lines.
    pub fn json() -> MemorySink {
        MemorySink::with_format(LineFormat::Json)
    }

    fn with_format(format: LineFormat) -> MemorySink {
        let mut options = LineOptions::new();
        options.timestamps = false;
        MemorySink {
            lines: Arc::new(Mutex::new(Vec::new())),
            format,
            options,
        }
    }

    /// A copy of the lines so far, oldest first, without their line
    /// breaks.
    pub fn lines(&self) -> Vec<String> {
        // STUB
        Vec::new()
    }

    /// Forgets all lines.
    pub fn clear(&self) {
        // STUB
    }
}

impl Sink for MemorySink {
    fn write(&self, record: &Record<'_>) -> Result<()> {
        stub()
    }
}
