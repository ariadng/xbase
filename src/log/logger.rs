// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The `Sink` trait and the `Logger` that hands records to a sink.
//!
//! `Logger::log` is the one place where a record is made and handed to a
//! sink. It runs behind the guard of `guard.rs`, and no lock is held
//! while the sink or a value of the caller runs.

use core::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::SystemTime;

use super::global;
use super::guard::{self, Outcome};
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
/// The same holds for what a sink hands back and for the sink itself:
/// the error that `write` or `flush` returns is dropped inside the
/// caught region (its cause may be of a type whose `Drop` panics), and
/// so is the sink when xbase lets go of the last handle to a logger
/// (after [`init`](super::init) replaced it, at the end of a
/// [`scoped`](super::scoped) logger). A panic there is counted in
/// `sink_panics`. A [`Logger`] that *you* hold or get back (from
/// [`set_logger`](super::set_logger) or
/// [`clear_logger`](super::clear_logger)) is yours: when you drop the
/// last handle, the sink is dropped in your code.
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
    /// Writes one record. An error is counted in
    /// [`stats`](super::stats) and otherwise ignored.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Level, Logger, Record, Sink};
    ///
    /// struct Full;
    /// impl Sink for Full {
    ///     fn write(&self, _: &Record<'_>) -> xbase::Result<()> {
    ///         Err(xbase::Error::internal("app.sink.full", "the disk is full"))
    ///     }
    /// }
    ///
    /// let before = xbase::log::stats().write_errors;
    /// Logger::new(Full).log(Level::Info, "app", &"lost", &[]);
    /// assert_eq!(xbase::log::stats().write_errors, before + 1);
    /// ```
    fn write(&self, record: &Record<'_>) -> crate::Result<()>;

    /// Writes out anything the sink still holds. The default does
    /// nothing, which is right for a sink that does not buffer.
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
    /// Logger::new(Buffered).flush();
    /// assert_eq!(FLUSHES.load(Ordering::Relaxed), 1);
    /// ```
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
    /// assert_eq!(Logger::new(Nowhere).level(), LevelFilter::Info);
    /// ```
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
    /// let logger = Logger::new(Nowhere).with_level(LevelFilter::Debug);
    /// assert!(logger.enabled(Level::Debug));
    /// assert!(!logger.enabled(Level::Trace));
    /// ```
    #[must_use]
    pub fn with_level(self, level: LevelFilter) -> Logger {
        self.set_level(level);
        self
    }

    /// The lowest level this logger lets through.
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
    /// let logger = Logger::new(Nowhere).with_level(LevelFilter::Off);
    /// assert_eq!(logger.level(), LevelFilter::Off);
    /// ```
    pub fn level(&self) -> LevelFilter {
        LevelFilter::from_number(self.inner.level.load(Ordering::Relaxed))
    }

    /// Changes the level, for this logger and all its clones. When this
    /// logger is the logger of the program, this is the same as
    /// [`log::set_level`](super::set_level).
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
    /// let clone = logger.clone();
    /// logger.set_level(LevelFilter::Error);
    /// assert_eq!(clone.level(), LevelFilter::Error);
    /// assert!(!clone.enabled(Level::Warn));
    /// ```
    pub fn set_level(&self, level: LevelFilter) {
        self.store_level(level);
        // This logger may be the logger of the program: the fast level
        // that `log::enabled` reads must follow.
        global::refresh();
    }

    /// Stores the level and nothing more. For `global`, which holds its
    /// lock while it calls this.
    pub(super) fn store_level(&self, level: LevelFilter) {
        self.inner.level.store(level.number(), Ordering::Relaxed);
    }

    /// True when a record of `level` would be written.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Level, Logger, Record, Sink};
    ///
    /// struct Nowhere;
    /// impl Sink for Nowhere {
    ///     fn write(&self, _: &Record<'_>) -> xbase::Result<()> {
    ///         Ok(())
    ///     }
    /// }
    ///
    /// let logger = Logger::new(Nowhere);
    /// assert!(logger.enabled(Level::Info));
    /// assert!(logger.enabled(Level::Error));
    /// assert!(!logger.enabled(Level::Debug));
    /// ```
    pub fn enabled(&self, level: Level) -> bool {
        self.level().passes(level)
    }

    /// Hands one record to the sink, when the level lets it through.
    /// When it does not, the message is not formatted and the sink is
    /// not called.
    ///
    /// This never panics and never returns an error. A sink that fails,
    /// a sink or a message that panics, and a log call made while this
    /// thread is already inside one, are each counted in
    /// [`stats`](super::stats).
    ///
    /// The macros are the usual way to log. This method is for code
    /// that holds a logger of its own.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::sync::Mutex;
    /// use xbase::log::{Field, Level, Logger, Record, Sink, ToValue};
    ///
    /// static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
    ///
    /// struct Keys;
    /// impl Sink for Keys {
    ///     fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
    ///         let keys: Vec<&str> = record.fields().iter().map(|f| f.key()).collect();
    ///         let line = format!("{} [{}]", record.message(), keys.join(","));
    ///         SEEN.lock().unwrap_or_else(|e| e.into_inner()).push(line);
    ///         Ok(())
    ///     }
    /// }
    ///
    /// let logger = Logger::new(Keys);
    /// let fields = [Field::new("user", "alice".to_value()), Field::new("tries", 3.to_value())];
    /// logger.log(Level::Warn, "audit", &"login failed", &fields);
    /// logger.log(Level::Trace, "audit", &"below the level", &[]);
    /// assert_eq!(*SEEN.lock().unwrap(), ["login failed [user,tries]"]);
    /// ```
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
            let record = Record::new(level, target, message, fields, record_time());
            self.inner.sink.write(&record)
        });
        global::count(outcome);
    }

    /// Asks the sink to write out anything it still holds. Failures are
    /// counted, as in [`log`](Logger::log). A flush asked for from
    /// inside a sink is skipped and counted as a dropped call.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Logger, Record, Sink};
    ///
    /// struct Stuck;
    /// impl Sink for Stuck {
    ///     fn write(&self, _: &Record<'_>) -> xbase::Result<()> {
    ///         Ok(())
    ///     }
    ///     fn flush(&self) -> xbase::Result<()> {
    ///         Err(xbase::Error::internal("app.sink.stuck", "cannot flush"))
    ///     }
    /// }
    ///
    /// let before = xbase::log::stats().write_errors;
    /// Logger::new(Stuck).flush(); // returns nothing; the failure is counted
    /// assert_eq!(xbase::log::stats().write_errors, before + 1);
    /// ```
    pub fn flush(&self) {
        let outcome = guard::run(|| self.inner.sink.flush());
        global::count(outcome);
    }

    /// Drops this handle behind the guard. When it is the last handle,
    /// the sink is dropped here, and a sink of the caller may do
    /// anything when it is dropped, also fail. That must not reach the
    /// code that logged.
    pub(super) fn discard(self) {
        let outcome = guard::run(move || {
            drop(self);
            Ok(())
        });
        // When this thread is already inside a guarded call, the work
        // is not run; the guard then drops it, and the handle with it,
        // behind a catch of its own, and says `SinkPanic` when that
        // drop panicked.
        if outcome == Outcome::SinkPanic {
            global::count(outcome);
        }
    }
}

/// The time a new record carries: now.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn record_time() -> SystemTime {
    SystemTime::now()
}

/// The time a new record carries. This target has no clock, and asking
/// for the time would panic inside std; every record gets 1970-01-01.
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
fn record_time() -> SystemTime {
    SystemTime::UNIX_EPOCH
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use crate::log::value::{ToValue, Value};
    use std::sync::Mutex;

    /// Keeps what it was given, as text.
    #[derive(Clone, Default)]
    struct Keep(Arc<Mutex<Vec<String>>>);

    impl Keep {
        fn lines(&self) -> Vec<String> {
            self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
        }
    }

    impl Sink for Keep {
        fn write(&self, record: &Record<'_>) -> crate::Result<()> {
            let mut line = format!(
                "{} {} {}",
                record.level(),
                record.target(),
                record.message()
            );
            for field in record.fields() {
                let value = match field.value() {
                    Value::U64(n) => n.to_string(),
                    Value::Str(s) => (*s).to_string(),
                    Value::Redacted => "[redacted]".to_string(),
                    _ => "?".to_string(),
                };
                line.push_str(&format!(" {}={}", field.key(), value));
            }
            self.0.lock().unwrap_or_else(|e| e.into_inner()).push(line);
            Ok(())
        }
    }

    #[test]
    fn a_record_reaches_the_sink_with_its_parts() {
        let keep = Keep::default();
        let logger = Logger::new(keep.clone());
        let secret = crate::Secret::new(String::from("hunter2"));
        logger.log(
            Level::Warn,
            "audit",
            &format_args!("login {}", "failed"),
            &[
                Field::new("user", "alice".to_value()),
                Field::new("tries", 3u8.to_value()),
                Field::new("token", secret.to_value()),
            ],
        );
        assert_eq!(
            keep.lines(),
            ["WARN audit login failed user=alice tries=3 token=[redacted]"]
        );
    }

    #[test]
    fn empty_parts_are_fine() {
        // G44: the logger's side; the sinks pin the line.
        let keep = Keep::default();
        Logger::new(keep.clone()).log(Level::Info, "", &"", &[]);
        assert_eq!(keep.lines(), ["INFO  "]);
    }

    #[test]
    fn the_level_filters() {
        let keep = Keep::default();
        let logger = Logger::new(keep.clone());
        assert_eq!(logger.level(), LevelFilter::Info);
        logger.log(Level::Debug, "t", &"no", &[]);
        logger.log(Level::Info, "t", &"yes", &[]);
        logger.set_level(LevelFilter::Error);
        logger.log(Level::Warn, "t", &"no", &[]);
        logger.log(Level::Error, "t", &"yes", &[]);
        let logger = logger.with_level(LevelFilter::Off);
        logger.log(Level::Error, "t", &"no", &[]);
        assert!(!logger.enabled(Level::Error));
        let logger = logger.with_level(LevelFilter::Trace);
        logger.log(Level::Trace, "t", &"yes", &[]);
        assert_eq!(keep.lines(), ["INFO t yes", "ERROR t yes", "TRACE t yes"]);
    }

    #[test]
    fn a_message_is_not_formatted_when_the_level_is_off() {
        struct Loud;
        impl fmt::Display for Loud {
            fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
                panic!("formatted a message that is filtered out");
            }
        }
        let keep = Keep::default();
        let logger = Logger::new(keep.clone()).with_level(LevelFilter::Warn);
        // If the message were formatted, the panic would be caught and
        // counted, and nothing would show here. So also check that the
        // sink saw nothing, and that a record that passes still arrives.
        logger.log(Level::Info, "t", &Loud, &[]);
        assert!(keep.lines().is_empty());
        logger.log(Level::Warn, "t", &"shown", &[]);
        assert_eq!(keep.lines(), ["WARN t shown"]);
    }

    #[test]
    fn a_failing_sink_is_counted_and_the_caller_goes_on() {
        struct Broken;
        impl Sink for Broken {
            fn write(&self, _: &Record<'_>) -> crate::Result<()> {
                Err(Error::internal("test.sink.broken", "closed"))
            }
            fn flush(&self) -> crate::Result<()> {
                Err(Error::internal("test.sink.broken", "closed"))
            }
        }
        let logger = Logger::new(Broken);
        let before = global::stats().write_errors;
        logger.log(Level::Error, "t", &"lost", &[]);
        logger.flush();
        assert!(global::stats().write_errors >= before + 2);
    }

    #[test]
    fn a_panicking_sink_is_caught_and_the_next_record_is_written() {
        struct Fragile(Keep);
        impl Sink for Fragile {
            fn write(&self, record: &Record<'_>) -> crate::Result<()> {
                if record.target() == "boom" {
                    panic!("the sink broke");
                }
                self.0.write(record)
            }
        }
        let keep = Keep::default();
        let logger = Logger::new(Fragile(keep.clone()));
        let before = global::stats().sink_panics;
        logger.log(Level::Info, "boom", &"lost", &[]);
        assert!(global::stats().sink_panics > before);
        logger.log(Level::Info, "fine", &"kept", &[]);
        assert_eq!(keep.lines(), ["INFO fine kept"]);
    }

    #[test]
    fn a_panicking_message_is_caught() {
        struct Bad;
        impl fmt::Display for Bad {
            fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
                panic!("the message broke");
            }
        }
        let keep = Keep::default();
        let logger = Logger::new(keep.clone());
        let before = global::stats().sink_panics;
        logger.log(Level::Info, "t", &Bad, &[]);
        assert!(global::stats().sink_panics > before);
        logger.log(Level::Info, "t", &"after", &[]);
        assert_eq!(keep.lines(), ["INFO t after"]);
    }

    #[test]
    fn a_sink_that_logs_does_not_loop() {
        struct Echo {
            keep: Keep,
            inner: Mutex<Option<Logger>>,
        }
        impl Sink for Echo {
            fn write(&self, record: &Record<'_>) -> crate::Result<()> {
                let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(logger) = inner {
                    // This call is dropped: the thread is inside a log call.
                    logger.log(Level::Error, "inner", &"again", &[]);
                }
                self.keep.write(record)
            }
        }
        let keep = Keep::default();
        // The sink logs to a second logger that shares the same lines.
        let second = Logger::new(keep.clone());
        let echo = Echo {
            keep: keep.clone(),
            inner: Mutex::new(Some(second)),
        };
        let logger = Logger::new(echo);
        let before = global::stats().reentrant_dropped;
        logger.log(Level::Info, "outer", &"once", &[]);
        assert!(global::stats().reentrant_dropped > before);
        assert_eq!(keep.lines(), ["INFO outer once"]);
    }

    #[test]
    fn flush_reaches_the_sink() {
        use std::sync::atomic::AtomicUsize;
        struct Flushed(Arc<AtomicUsize>);
        impl Sink for Flushed {
            fn write(&self, _: &Record<'_>) -> crate::Result<()> {
                Ok(())
            }
            fn flush(&self) -> crate::Result<()> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
        }
        let count = Arc::new(AtomicUsize::new(0));
        let logger = Logger::new(Flushed(Arc::clone(&count)));
        logger.flush();
        logger.clone().flush();
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn loggers_can_be_shared_between_threads() {
        fn send_sync<T: Send + Sync + Clone>() {}
        send_sync::<Logger>();
        let keep = Keep::default();
        let logger = Logger::new(keep.clone());
        let threads: Vec<_> = (0..8)
            .map(|n| {
                let logger = logger.clone();
                std::thread::spawn(move || {
                    for _ in 0..200 {
                        logger.log(Level::Info, "t", &n, &[]);
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(keep.lines().len(), 1_600);
    }

    #[test]
    fn a_sink_that_fails_when_dropped_is_caught() {
        struct Bomb;
        impl Drop for Bomb {
            fn drop(&mut self) {
                panic!("the sink broke when dropped");
            }
        }
        impl Sink for Bomb {
            fn write(&self, _: &Record<'_>) -> crate::Result<()> {
                Ok(())
            }
        }
        let logger = Logger::new(Bomb);
        let clone = logger.clone();
        let before = global::stats().sink_panics;
        clone.discard();
        assert_eq!(logger.level(), LevelFilter::Info);
        logger.discard();
        assert!(global::stats().sink_panics > before);
    }
}
