// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The `Sink` trait and the `Logger` that hands records to a sink.
//!
//! This is the simplest working form (package G1 completes it).

use core::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::SystemTime;

use super::global;
use super::guard;
use super::level::{Level, LevelFilter};
use super::record::Record;
use super::value::Field;

/// Where log records go. Implement it to send records somewhere of your
/// own.
///
/// A sink is shared by all threads, so it takes `&self`; keep a writer
/// in a `Mutex`. It may fail and it may even panic: the logger counts
/// both (see [`stats`](super::stats)) and the code that logged never
/// sees either. A log call made from inside `write` is dropped, so a
/// sink cannot call itself for ever.
///
/// # Examples
///
/// ```
/// use std::sync::atomic::{AtomicUsize, Ordering};
/// use xbase::log::{Level, Logger, Record, Sink};
///
/// static WARNINGS: AtomicUsize = AtomicUsize::new(0);
///
/// struct CountWarnings;
/// impl Sink for CountWarnings {
///     fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
///         if record.level() >= Level::Warn {
///             WARNINGS.fetch_add(1, Ordering::Relaxed);
///         }
///         Ok(())
///     }
/// }
///
/// let logger = Logger::new(CountWarnings);
/// logger.log(Level::Info, "app", &"fine", &[]);
/// logger.log(Level::Error, "app", &"broken", &[]);
/// assert_eq!(WARNINGS.load(Ordering::Relaxed), 1);
/// ```
pub trait Sink: Send + Sync {
    /// Writes one record. An error is counted and otherwise ignored.
    fn write(&self, record: &Record<'_>) -> crate::Result<()>;

    /// Writes out anything the sink still holds. The default does
    /// nothing, which is right for a sink that does not buffer.
    fn flush(&self) -> crate::Result<()> {
        Ok(())
    }
}

/// A sink together with the lowest level it lets through.
///
/// A clone is the same logger: both share the sink and the level.
///
/// # Examples
///
/// ```
/// use xbase::log::{Level, LevelFilter, Logger, Record, Sink};
///
/// struct Nowhere;
/// impl Sink for Nowhere {
///     fn write(&self, _: &Record<'_>) -> xbase::Result<()> {
///         Ok(())
///     }
/// }
///
/// let logger = Logger::new(Nowhere);
/// assert_eq!(logger.level(), LevelFilter::Info);
/// assert!(logger.enabled(Level::Warn));
/// assert!(!logger.enabled(Level::Debug));
///
/// let quiet = logger.clone().with_level(LevelFilter::Off);
/// assert!(!logger.enabled(Level::Error)); // the clone shares the level
/// quiet.set_level(LevelFilter::Trace);
/// assert!(logger.enabled(Level::Trace));
/// ```
#[derive(Clone)]
pub struct Logger {
    inner: Arc<Inner>,
}

struct Inner {
    sink: Box<dyn Sink>,
    level: AtomicU8,
}

impl Logger {
    /// A logger that writes to `sink`. The level starts at `Info`.
    pub fn new(sink: impl Sink + 'static) -> Logger {
        Logger {
            inner: Arc::new(Inner {
                sink: Box::new(sink),
                level: AtomicU8::new(LevelFilter::Info.number()),
            }),
        }
    }

    /// Sets the level and returns the logger, for use right after
    /// [`new`](Logger::new).
    #[must_use]
    pub fn with_level(self, level: LevelFilter) -> Logger {
        self.set_level(level);
        self
    }

    /// The lowest level this logger lets through.
    pub fn level(&self) -> LevelFilter {
        LevelFilter::from_number(self.inner.level.load(Ordering::Relaxed))
    }

    /// Changes the level, for this logger and all its clones.
    pub fn set_level(&self, level: LevelFilter) {
        self.inner.level.store(level.number(), Ordering::Relaxed);
    }

    /// True when a record of `level` would be written.
    pub fn enabled(&self, level: Level) -> bool {
        self.level().passes(level)
    }

    /// Hands one record to the sink, when the level lets it through.
    ///
    /// This never panics and never returns an error. A sink that fails,
    /// a sink or a message that panics, and a log call made while this
    /// thread is already inside one, are each counted in
    /// [`stats`](super::stats).
    pub fn log(
        &self,
        level: Level,
        target: &str,
        message: &dyn fmt::Display,
        fields: &[Field<'_>],
    ) {
        if !self.enabled(level) {
            return;
        }
        let outcome = guard::run(|| {
            let record = Record::new(level, target, message, fields, SystemTime::now());
            self.inner.sink.write(&record)
        });
        global::count(outcome);
    }

    /// Asks the sink to write out anything it still holds. Failures are
    /// counted, as in [`log`](Logger::log).
    pub fn flush(&self) {
        let outcome = guard::run(|| self.inner.sink.flush());
        global::count(outcome);
    }
}
