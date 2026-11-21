// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The logger of the whole program, its fast level, and the counters.
//!
//! Two statics: the logger behind a lock, and one atomic number, the
//! fast level, that [`enabled`] reads. The fast level is the level of
//! the program's logger, `Off` when there is none, and `Trace` while any
//! scoped logger is alive anywhere in the program.
//!
//! The lock is held only to copy or swap the handle and to store the
//! fast level. It is never held while a sink, a value of the caller or
//! a destructor of the caller runs.

use core::fmt;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use super::guard::Outcome;
use super::json::JsonSink;
use super::level::{Level, LevelFilter};
use super::logger::Logger;
use super::scope::{self, Top};
use super::text::TextSink;
use super::value::Field;

/// The logger of the program.
static GLOBAL: RwLock<Option<Logger>> = RwLock::new(None);

/// What `enabled` compares with. Written only while `GLOBAL` is locked
/// for writing, so two changes cannot leave the older value behind.
static FAST_LEVEL: AtomicU8 = AtomicU8::new(LevelFilter::Off.number());

static REENTRANT_DROPPED: AtomicUsize = AtomicUsize::new(0);
static WRITE_ERRORS: AtomicUsize = AtomicUsize::new(0);
static SINK_PANICS: AtomicUsize = AtomicUsize::new(0);

/// The lock for reading. A poisoned lock is taken all the same: the
/// data is an `Option<Logger>`, which is valid whatever happened.
fn read() -> RwLockReadGuard<'static, Option<Logger>> {
    GLOBAL.read().unwrap_or_else(PoisonError::into_inner)
}

/// The lock for writing, taken also when poisoned.
fn write() -> RwLockWriteGuard<'static, Option<Logger>> {
    GLOBAL.write().unwrap_or_else(PoisonError::into_inner)
}

/// Stores the fast level that fits the given state. The caller holds
/// the write lock.
fn store_fast_level(global: &Option<Logger>) {
    let level = if scope::live() > 0 {
        LevelFilter::Trace
    } else {
        global.as_ref().map_or(LevelFilter::Off, Logger::level)
    };
    FAST_LEVEL.store(level.number(), Ordering::Relaxed);
}

/// Works out the fast level again. Called after anything it depends on
/// has changed: the level of a logger, the number of live scopes.
///
/// Every change is followed by a call, and the calls run one at a time,
/// so the last call to run sees every change made before it.
pub(super) fn refresh() {
    let global = write();
    store_fast_level(&global);
}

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
/// The counters are for all loggers of the program together. They only
/// go up, and they wrap around at the largest `usize`.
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
    /// Calls dropped because the thread was already inside a log call
    /// (a sink or a `Display` value that logs), or was ending and its
    /// scoped logger was already gone.
    pub reentrant_dropped: u64,
    /// Calls where the sink returned an error.
    pub write_errors: u64,
    /// Calls where the sink, or a value being formatted, panicked.
    pub sink_panics: u64,
}

/// The counters of [`Stats`], for all loggers of the program together.
///
/// # Examples
///
/// ```
/// use xbase::log::{Level, Logger, Record, Sink};
///
/// struct Fragile;
/// impl Sink for Fragile {
///     fn write(&self, _: &Record<'_>) -> xbase::Result<()> {
///         panic!("the sink broke");
///     }
/// }
///
/// let before = xbase::log::stats();
/// Logger::new(Fragile).log(Level::Error, "app", &"lost", &[]);
/// let after = xbase::log::stats();
/// assert_eq!(after.sink_panics, before.sink_panics + 1);
/// assert_eq!(after.write_errors, before.write_errors);
/// ```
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
///
/// # Examples
///
/// ```
/// use xbase::log::{Level, LevelFilter};
///
/// assert!(!xbase::log::enabled(Level::Error)); // off until turned on
/// xbase::log::init(LevelFilter::Warn);
/// assert_eq!(xbase::log::level(), LevelFilter::Warn);
/// assert!(xbase::log::enabled(Level::Error));
/// assert!(!xbase::log::enabled(Level::Info));
/// ```
pub fn init(level: LevelFilter) {
    install(Logger::new(TextSink::stderr()).with_level(level));
}

/// Turns logging on: JSON lines to stderr at the given level. Replaces
/// any logger set before.
///
/// # Examples
///
/// ```
/// use xbase::log::{Level, LevelFilter};
///
/// xbase::log::init_json(LevelFilter::Info);
/// assert_eq!(xbase::log::level(), LevelFilter::Info);
/// assert!(xbase::log::enabled(Level::Info));
/// ```
pub fn init_json(level: LevelFilter) {
    install(Logger::new(JsonSink::stderr()).with_level(level));
}

/// Sets the logger and lets go of the one it replaces, behind the guard.
fn install(logger: Logger) {
    if let Some(old) = set_logger(logger) {
        old.discard();
    }
}

/// Sets the logger of the program and returns the one it replaced.
///
/// The level of the program is the level of this logger: `Info` unless
/// it was made [`with_level`](Logger::with_level).
///
/// # Examples
///
/// ```
/// use xbase::log::{LevelFilter, Logger, Record, Sink};
///
/// struct Nowhere;
/// impl Sink for Nowhere {
///     fn write(&self, _: &Record<'_>) -> xbase::Result<()> {
///         Ok(())
///     }
/// }
///
/// let first = Logger::new(Nowhere).with_level(LevelFilter::Debug);
/// assert!(xbase::log::set_logger(first).is_none());
/// assert_eq!(xbase::log::level(), LevelFilter::Debug);
///
/// let replaced = xbase::log::set_logger(Logger::new(Nowhere));
/// assert_eq!(replaced.map(|logger| logger.level()), Some(LevelFilter::Debug));
/// assert_eq!(xbase::log::level(), LevelFilter::Info);
/// ```
pub fn set_logger(logger: Logger) -> Option<Logger> {
    let mut global = write();
    let old = global.replace(logger);
    store_fast_level(&global);
    old
}

/// Removes the logger of the program and returns it. Logging is off
/// again afterwards.
///
/// # Examples
///
/// ```
/// use xbase::log::{Level, LevelFilter};
///
/// xbase::log::init(LevelFilter::Trace);
/// assert!(xbase::log::clear_logger().is_some());
/// assert!(xbase::log::clear_logger().is_none());
/// assert_eq!(xbase::log::level(), LevelFilter::Off);
/// assert!(!xbase::log::enabled(Level::Error));
/// ```
pub fn clear_logger() -> Option<Logger> {
    let mut global = write();
    let old = global.take();
    store_fast_level(&global);
    old
}

/// The logger of the program, if one is set. The result is a handle to
/// the same logger, not a copy.
///
/// # Examples
///
/// ```
/// use xbase::log::LevelFilter;
///
/// assert!(xbase::log::logger().is_none());
/// xbase::log::init(LevelFilter::Info);
/// let logger = xbase::log::logger().ok_or("no logger")?;
/// assert_eq!(logger.level(), LevelFilter::Info);
/// # Ok::<(), &str>(())
/// ```
pub fn logger() -> Option<Logger> {
    read().clone()
}

/// Changes the level of the logger of the program. When no logger is
/// set, nothing happens: the level stays `Off`.
///
/// # Examples
///
/// ```
/// use xbase::log::{Level, LevelFilter};
///
/// xbase::log::set_level(LevelFilter::Trace); // no logger yet
/// assert_eq!(xbase::log::level(), LevelFilter::Off);
///
/// xbase::log::init(LevelFilter::Info);
/// xbase::log::set_level(LevelFilter::Debug);
/// assert_eq!(xbase::log::level(), LevelFilter::Debug);
/// assert!(xbase::log::enabled(Level::Debug));
/// ```
pub fn set_level(level: LevelFilter) {
    let global = write();
    if let Some(logger) = global.as_ref() {
        logger.store_level(level);
    }
    store_fast_level(&global);
}

/// The level of the logger of the program. `Off` when none is set.
///
/// # Examples
///
/// ```
/// use xbase::log::LevelFilter;
///
/// assert_eq!(xbase::log::level(), LevelFilter::Off);
/// xbase::log::init(LevelFilter::Error);
/// assert_eq!(xbase::log::level(), LevelFilter::Error);
/// ```
pub fn level() -> LevelFilter {
    read().as_ref().map_or(LevelFilter::Off, Logger::level)
}

/// A fast first answer to "would a record of `level` be written?". This
/// is one atomic load and one compare.
///
/// `false` is exact: nothing would be written. `true` can be said too
/// often in one case: while a [`scoped`](super::scoped) logger is alive
/// on any thread, every level passes here, and the logger that gets the
/// record decides. The macros ask that second question too before they
/// look at their arguments.
///
/// # Examples
///
/// ```
/// use xbase::log::{Level, LevelFilter};
///
/// assert!(!xbase::log::enabled(Level::Error));
/// xbase::log::init(LevelFilter::Warn);
/// assert!(xbase::log::enabled(Level::Warn));
/// assert!(!xbase::log::enabled(Level::Info));
/// ```
pub fn enabled(level: Level) -> bool {
    level.number() >= FAST_LEVEL.load(Ordering::Relaxed)
}

/// Asks the logger that this thread logs to (its scoped logger, or else
/// the logger of the program) to write out anything its sink still
/// holds. Does nothing when there is no logger.
///
/// The built-in sinks do not buffer, so for them there is nothing to
/// flush.
///
/// # Examples
///
/// ```
/// use std::sync::atomic::{AtomicUsize, Ordering};
/// use xbase::log::{Logger, Record, Sink};
///
/// static FLUSHES: AtomicUsize = AtomicUsize::new(0);
///
/// struct Buffered;
/// impl Sink for Buffered {
///     fn write(&self, _: &Record<'_>) -> xbase::Result<()> {
///         Ok(())
///     }
///     fn flush(&self) -> xbase::Result<()> {
///         FLUSHES.fetch_add(1, Ordering::Relaxed);
///         Ok(())
///     }
/// }
///
/// xbase::log::flush(); // no logger: nothing happens
/// xbase::log::set_logger(Logger::new(Buffered));
/// xbase::log::flush();
/// assert_eq!(FLUSHES.load(Ordering::Relaxed), 1);
/// ```
pub fn flush() {
    if let Current::Logger(logger) = current() {
        logger.flush();
        logger.discard();
    }
}

/// A guard that calls [`flush`] when it is dropped. Hold it in `main`,
/// so that a sink that buffers is flushed when `main` returns.
///
/// # Examples
///
/// ```
/// use xbase::log::LevelFilter;
///
/// xbase::log::init(LevelFilter::Info);
/// let _flush = xbase::log::flush_guard();
/// xbase::info!("started");
/// // ... the rest of `main`; the flush happens when `_flush` goes away
/// ```
pub fn flush_guard() -> FlushGuard {
    FlushGuard { _private: () }
}

/// Calls [`flush`] when dropped. Made by [`flush_guard`].
///
/// # Examples
///
/// ```
/// use std::sync::atomic::{AtomicUsize, Ordering};
/// use xbase::log::{FlushGuard, Logger, Record, Sink};
///
/// static FLUSHES: AtomicUsize = AtomicUsize::new(0);
///
/// struct Buffered;
/// impl Sink for Buffered {
///     fn write(&self, _: &Record<'_>) -> xbase::Result<()> {
///         Ok(())
///     }
///     fn flush(&self) -> xbase::Result<()> {
///         FLUSHES.fetch_add(1, Ordering::Relaxed);
///         Ok(())
///     }
/// }
///
/// xbase::log::set_logger(Logger::new(Buffered));
/// let guard: FlushGuard = xbase::log::flush_guard();
/// assert_eq!(FLUSHES.load(Ordering::Relaxed), 0);
/// drop(guard);
/// assert_eq!(FLUSHES.load(Ordering::Relaxed), 1);
/// ```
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

/// The logger a call on this thread goes to.
enum Current {
    /// The scoped logger of this thread, or else the logger of the
    /// program.
    Logger(Logger),
    /// There is none.
    None,
    /// Scopes are alive in the program, and this thread is ending: its
    /// own list of scopes is already gone.
    Gone,
}

/// Finds the logger for this thread and returns a handle to it. No lock
/// is held when this returns.
fn current() -> Current {
    if scope::live() > 0 {
        match scope::top() {
            Top::Logger(logger) => return Current::Logger(logger),
            Top::Gone => return Current::Gone,
            Top::None => {}
        }
    }
    match read().clone() {
        Some(logger) => Current::Logger(logger),
        None => Current::None,
    }
}

/// The second question of the macros, asked once [`enabled`] said yes:
/// does the logger of this thread let the level through? Not for direct
/// use.
#[doc(hidden)]
pub fn __enabled(level: Level) -> bool {
    if !enabled(level) {
        return false;
    }
    // The fast level can be open for a moment longer than it should
    // be, while a scope ends on another thread. So it is not trusted
    // for a yes: the logger of this thread is asked.
    let scoped = if scope::live() > 0 {
        scope::top_level()
    } else {
        Some(None)
    };
    match scoped {
        Some(Some(filter)) => filter.passes(level),
        Some(None) => self::level().passes(level),
        // The thread is ending. `__log` counts the record as dropped.
        None => true,
    }
}

/// The key of a field as the macros write it: the name, without the
/// `r#` of a raw name. Not for direct use.
#[doc(hidden)]
pub fn __key(name: &'static str) -> &'static str {
    name.strip_prefix("r#").unwrap_or(name)
}

/// What the macros call once the level passed. Not for direct use.
#[doc(hidden)]
pub fn __log(level: Level, target: &str, message: &dyn fmt::Display, fields: &[Field<'_>]) {
    match current() {
        Current::Logger(logger) => {
            logger.log(level, target, message, fields);
            logger.discard();
        }
        Current::None => {}
        Current::Gone => count(Outcome::Reentrant),
    }
}
