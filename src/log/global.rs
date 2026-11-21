// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The logger of the whole program, its level, and the counters.
//!
//! Only the counters are written (package G1 writes the rest).
#![allow(dead_code, unused_variables)] // SKELETON: remove when the file is written

use core::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::guard::Outcome;
use super::level::{Level, LevelFilter};
use super::logger::Logger;
use super::value::Field;

static REENTRANT_DROPPED: AtomicUsize = AtomicUsize::new(0);
static WRITE_ERRORS: AtomicUsize = AtomicUsize::new(0);
static SINK_PANICS: AtomicUsize = AtomicUsize::new(0);

/// Counts how one guarded call into a sink ended.
pub(crate) fn count(outcome: Outcome) {
    let counter = match outcome {
        Outcome::Done => return,
        Outcome::Reentrant => &REENTRANT_DROPPED,
        Outcome::WriteError => &WRITE_ERRORS,
        Outcome::SinkPanic => &SINK_PANICS,
    };
    counter.fetch_add(1, Ordering::Relaxed);
}

/// What went wrong with logging since the program started. A log call
/// never fails; this is where its failures show.
///
/// # Examples
///
/// ```
/// use xbase::log::{Level, Logger, Record, Sink};
///
/// struct Broken;
/// impl Sink for Broken {
///     fn write(&self, _: &Record<'_>) -> xbase::Result<()> {
///         Err(xbase::Error::internal("app.sink.broken", "the pipe is closed"))
///     }
/// }
///
/// let before = xbase::log::stats().write_errors;
/// Logger::new(Broken).log(Level::Error, "app", &"lost", &[]);
/// assert!(xbase::log::stats().write_errors > before);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stats {
    /// Records dropped because the thread was already inside a log call
    /// (a sink or a `Display` value that logs), or was ending.
    pub reentrant_dropped: u64,
    /// Calls where the sink returned an error.
    pub write_errors: u64,
    /// Calls where the sink, or a value being formatted, panicked.
    pub sink_panics: u64,
}

/// The counters of [`Stats`], for all loggers of the program together.
pub fn stats() -> Stats {
    let read =
        |counter: &AtomicUsize| u64::try_from(counter.load(Ordering::Relaxed)).unwrap_or(u64::MAX);
    Stats {
        reentrant_dropped: read(&REENTRANT_DROPPED),
        write_errors: read(&WRITE_ERRORS),
        sink_panics: read(&SINK_PANICS),
    }
}

/// Turns logging on: text lines to stderr at the given level. Replaces
/// any logger set before.
pub fn init(level: LevelFilter) {
    // STUB
}

/// Turns logging on: JSON lines to stderr at the given level. Replaces
/// any logger set before.
pub fn init_json(level: LevelFilter) {
    // STUB
}

/// Sets the logger of the program and returns the one it replaced.
pub fn set_logger(logger: Logger) -> Option<Logger> {
    // STUB
    None
}

/// Removes the logger of the program and returns it. Logging is off
/// again afterwards.
pub fn clear_logger() -> Option<Logger> {
    // STUB
    None
}

/// The logger of the program, if one is set.
pub fn logger() -> Option<Logger> {
    // STUB
    None
}

/// Changes the level of the logger of the program.
pub fn set_level(level: LevelFilter) {
    // STUB
}

/// The level of the logger of the program. `Off` when none is set.
pub fn level() -> LevelFilter {
    // STUB
    LevelFilter::Off
}

/// True when a record of `level` would be written. This is one atomic
/// load; the macros call it before they look at their arguments.
pub fn enabled(level: Level) -> bool {
    // STUB
    false
}

/// Asks the sink of the program's logger to write out anything it still
/// holds. Does nothing when no logger is set.
pub fn flush() {
    // STUB
}

/// A guard that calls [`flush`] when it is dropped. Hold it in `main`.
pub fn flush_guard() -> FlushGuard {
    FlushGuard { _private: () }
}

/// Calls [`flush`] when dropped. Made by [`flush_guard`].
#[must_use = "the flush happens when the guard is dropped"]
#[derive(Debug)]
pub struct FlushGuard {
    _private: (),
}

impl Drop for FlushGuard {
    fn drop(&mut self) {
        flush();
    }
}

/// What the macros call once `enabled` said yes. Not for direct use.
#[doc(hidden)]
pub fn __log(level: Level, target: &str, message: &dyn fmt::Display, fields: &[Field<'_>]) {
    // STUB: pick the scoped logger of this thread, or the global one.
    if let Some(logger) = logger() {
        logger.log(level, target, message, fields);
    }
}
