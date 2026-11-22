// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The logger of the whole program.
//!
//! Every test here changes state that the whole test program shares:
//! the logger, its level, the count of live scopes and the counters of
//! `stats()`. So every test takes `serial()` first and runs alone, and
//! may compare the counters exactly. Work that could hang if the design
//! were wrong runs under `within`, so that a deadlock fails the test
//! and does not stop the run.

use std::cell::Cell;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use xbase::log::{self, Field, Level, LevelFilter, Logger, Record, Sink, Stats, Value};

static SERIAL: Mutex<()> = Mutex::new(());

const LEVELS: [Level; 5] = [
    Level::Trace,
    Level::Debug,
    Level::Info,
    Level::Warn,
    Level::Error,
];

/// Takes the lock of this file and puts the program back to "no logger".
fn serial() -> MutexGuard<'static, ()> {
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    drop(log::clear_logger());
    guard
}

/// Runs `work` on a thread of its own and fails when it takes too long.
fn within<T: Send + 'static>(seconds: u64, work: impl FnOnce() -> T + Send + 'static) -> T {
    let (sender, receiver) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let _ = sender.send(work());
    });
    match receiver.recv_timeout(Duration::from_secs(seconds)) {
        Ok(value) => {
            thread.join().unwrap();
            value
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("no answer after {seconds} s: a deadlock?")
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => match thread.join() {
            Err(payload) => std::panic::resume_unwind(payload),
            Ok(()) => panic!("the worker ended without an answer"),
        },
    }
}

fn show(value: &Value<'_>) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::I64(n) => n.to_string(),
        Value::U64(n) => n.to_string(),
        Value::Str(s) => (*s).to_string(),
        Value::Display(shown) => shown.to_string(),
        Value::Redacted => "[redacted]".to_string(),
        _ => "?".to_string(),
    }
}

/// The small sink of this file: it keeps each record as one text.
#[derive(Clone, Default)]
struct Keep(Arc<Mutex<Vec<String>>>);

impl Keep {
    fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Sink for Keep {
    fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
        let mut line = format!(
            "{} {} {}",
            record.level(),
            record.target(),
            record.message()
        );
        for field in record.fields() {
            line.push_str(&format!(" {}={}", field.key(), show(field.value())));
        }
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push(line);
        Ok(())
    }
}

fn keep_logger() -> (Keep, Logger) {
    let keep = Keep::default();
    let logger = Logger::new(keep.clone());
    (keep, logger)
}

/// How far the counters moved since `before`.
fn moved(before: Stats) -> (u64, u64, u64) {
    let now = log::stats();
    (
        now.reentrant_dropped - before.reentrant_dropped,
        now.write_errors - before.write_errors,
        now.sink_panics - before.sink_panics,
    )
}

/// Returns its argument and counts the call: proof of evaluation.
fn counted(counter: &Cell<u32>, value: u32) -> u32 {
    counter.set(counter.get() + 1);
    value
}

// ------------------------------------------------------------ off by default

#[test]
fn logging_is_off_until_it_is_turned_on() {
    // G1
    let _serial = serial();
    assert_eq!(log::level(), LevelFilter::Off);
    assert!(log::logger().is_none());
    for level in LEVELS {
        assert!(!log::enabled(level));
    }

    // The macros write nothing and do not look at their arguments.
    let calls = Cell::new(0);
    struct Message<'a>(&'a Cell<u32>);
    impl fmt::Display for Message<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.0.set(self.0.get() + 1);
            f.write_str("formatted")
        }
    }
    let before = log::stats();
    xbase::error!("m", value = counted(&calls, 1));
    xbase::warn!(target: "t", "m", value = counted(&calls, 1), other = counted(&calls, 2));
    xbase::info!(Message(&calls));
    xbase::debug!(Message(&calls), value = counted(&calls, 1));
    xbase::trace!(target: { calls.set(calls.get() + 1); "t" }, "m");
    xbase::log!(Level::Error, Message(&calls), value = counted(&calls, 1));
    xbase::log!(target: "t", Level::Error, format_args!("{}", counted(&calls, 1)));
    assert_eq!(calls.get(), 0);
    assert_eq!(moved(before), (0, 0, 0));

    // The level expression of `log!` is evaluated, once.
    xbase::log!(
        {
            calls.set(calls.get() + 1);
            Level::Error
        },
        "m",
        value = counted(&calls, 100)
    );
    assert_eq!(calls.get(), 1);

    // With no logger, changing the level changes nothing.
    log::set_level(LevelFilter::Trace);
    assert_eq!(log::level(), LevelFilter::Off);
    assert!(!log::enabled(Level::Error));
    assert!(log::clear_logger().is_none());
    log::flush();
    drop(log::flush_guard());
    assert_eq!(moved(before), (0, 0, 0));
}

#[test]
fn a_disabled_level_does_not_evaluate_its_arguments() {
    // G1: the same proof with a logger set, level by level.
    let _serial = serial();
    let (keep, logger) = keep_logger();
    assert!(log::set_logger(logger.with_level(LevelFilter::Warn)).is_none());
    let calls = Cell::new(0);
    xbase::trace!(target: "t", "m", v = counted(&calls, 1));
    xbase::debug!(target: "t", "m", v = counted(&calls, 1));
    xbase::info!(target: "t", "m", v = counted(&calls, 1));
    assert_eq!(calls.get(), 0);
    xbase::warn!(target: "t", "m", v = counted(&calls, 7));
    xbase::error!(target: "t", "m", v = counted(&calls, 8), w = counted(&calls, 9));
    // Each value is evaluated exactly once.
    assert_eq!(calls.get(), 3);
    assert_eq!(keep.lines(), ["WARN t m v=7", "ERROR t m v=8 w=9"]);

    log::set_level(LevelFilter::Off);
    xbase::error!(target: "t", "m", v = counted(&calls, 1));
    assert_eq!(calls.get(), 3);
    drop(log::clear_logger());
}

#[test]
fn a_scoped_level_decides_what_the_macros_evaluate() {
    // G58
    // While a scope is alive the fast level is open for everyone, and
    // the macros still do not evaluate what the logger would not write.
    let _serial = serial();
    let (global_keep, global_logger) = keep_logger();
    drop(log::set_logger(
        global_logger.with_level(LevelFilter::Error),
    ));
    let (keep, logger) = keep_logger();
    let calls = Cell::new(0);
    {
        let _scope = log::scoped(logger.with_level(LevelFilter::Warn));
        assert!(log::enabled(Level::Trace));
        xbase::info!(target: "t", "m", v = counted(&calls, 1));
        assert_eq!(calls.get(), 0);
        xbase::warn!(target: "t", "m", v = counted(&calls, 2));
        assert_eq!(calls.get(), 1);

        // A thread without a scope is measured by the program's level.
        let evaluated = within(30, || {
            let calls = Cell::new(0);
            xbase::warn!(target: "t", "other thread", v = counted(&calls, 3));
            let below = calls.get();
            xbase::error!(target: "t", "other thread", v = counted(&calls, 4));
            (below, calls.get())
        });
        assert_eq!(evaluated, (0, 1));
    }
    assert_eq!(keep.lines(), ["WARN t m v=2"]);
    assert_eq!(global_keep.lines(), ["ERROR t other thread v=4"]);
    drop(log::clear_logger());
}

// ------------------------------------------------------ setting the logger

#[test]
fn set_logger_replaces_and_returns_the_old_one() {
    // G4
    let _serial = serial();
    let (first_keep, first) = keep_logger();
    let (second_keep, second) = keep_logger();
    assert!(log::set_logger(first.with_level(LevelFilter::Debug)).is_none());
    assert_eq!(log::level(), LevelFilter::Debug);
    assert!(log::enabled(Level::Debug));
    assert!(!log::enabled(Level::Trace));
    xbase::debug!(target: "t", "to the first");

    let replaced = log::set_logger(second).expect("the first logger comes back");
    assert_eq!(replaced.level(), LevelFilter::Debug);
    // The level is the level of the new logger.
    assert_eq!(log::level(), LevelFilter::Info);
    assert!(!log::enabled(Level::Debug));
    xbase::debug!(target: "t", "below the level now");
    xbase::info!(target: "t", "to the second");
    // The one that came back is the first one, and it still works.
    replaced.log(Level::Debug, "t", &"by hand", &[]);
    assert_eq!(
        first_keep.lines(),
        ["DEBUG t to the first", "DEBUG t by hand"]
    );
    assert_eq!(second_keep.lines(), ["INFO t to the second"]);

    // `logger()` is a handle to the same logger.
    let handle = log::logger().expect("a logger is set");
    handle.log(Level::Warn, "t", &"through the handle", &[]);
    assert_eq!(second_keep.lines().len(), 2);

    // Cleared: off again, and the second comes back.
    let cleared = log::clear_logger().expect("the second logger comes back");
    cleared.log(Level::Info, "t", &"by hand", &[]);
    assert_eq!(second_keep.lines().len(), 3);
    assert_eq!(log::level(), LevelFilter::Off);
    assert!(log::logger().is_none());
    for level in LEVELS {
        assert!(!log::enabled(level));
    }
    let calls = Cell::new(0);
    xbase::error!(target: "t", "nobody", v = counted(&calls, 1));
    assert_eq!(calls.get(), 0);
    assert_eq!(second_keep.lines().len(), 3);
    assert!(log::clear_logger().is_none());
}

#[test]
fn the_level_of_the_program_is_the_level_of_its_logger() {
    // G62
    let _serial = serial();
    let (keep, logger) = keep_logger();
    drop(log::set_logger(logger.clone()));
    assert_eq!(log::level(), LevelFilter::Info);

    for filter in [
        LevelFilter::Trace,
        LevelFilter::Debug,
        LevelFilter::Info,
        LevelFilter::Warn,
        LevelFilter::Error,
        LevelFilter::Off,
    ] {
        log::set_level(filter);
        assert_eq!(log::level(), filter);
        assert_eq!(logger.level(), filter);
        for level in LEVELS {
            assert_eq!(log::enabled(level), (level as u8) >= (filter as u8));
        }
    }

    // Changing the level through a handle is seen by `enabled` too.
    logger.set_level(LevelFilter::Trace);
    assert_eq!(log::level(), LevelFilter::Trace);
    assert!(log::enabled(Level::Trace));
    xbase::trace!(target: "t", "1");
    let handle = log::logger().unwrap().with_level(LevelFilter::Error);
    assert!(!log::enabled(Level::Warn));
    xbase::warn!(target: "t", "2");
    xbase::error!(target: "t", "3");
    drop(handle);
    assert_eq!(keep.lines(), ["TRACE t 1", "ERROR t 3"]);

    // A logger that is not the program's does not move the fast level.
    let (_, other) = keep_logger();
    other.set_level(LevelFilter::Trace);
    assert!(!log::enabled(Level::Warn));
    drop(log::clear_logger());
    // And a logger that was the program's no longer does.
    logger.set_level(LevelFilter::Trace);
    assert!(!log::enabled(Level::Error));
}

#[test]
fn init_and_init_json_install_a_logger() {
    let _serial = serial();
    // `Off`, so that nothing is written to the stderr of the test run.
    log::init(LevelFilter::Off);
    let text = log::logger().expect("init sets a logger");
    assert_eq!(log::level(), LevelFilter::Off);
    assert!(!log::enabled(Level::Error));

    // A second call replaces the first.
    log::init_json(LevelFilter::Off);
    let json = log::logger().expect("init_json sets a logger");
    json.set_level(LevelFilter::Error);
    assert_eq!(log::level(), LevelFilter::Error);
    assert_eq!(
        text.level(),
        LevelFilter::Off,
        "the two are different loggers"
    );
    assert!(log::enabled(Level::Error));
    assert!(!log::enabled(Level::Warn));

    log::init(LevelFilter::Off);
    assert_eq!(log::level(), LevelFilter::Off);
    assert_eq!(json.level(), LevelFilter::Error);
    drop(log::clear_logger());
}

// ------------------------------------------------------------- many threads

#[test]
fn the_level_changes_while_eight_threads_log() {
    // G5
    let _serial = serial();
    let (keep, logger) = keep_logger();
    drop(log::set_logger(logger));
    let lines = within(120, move || {
        let stop = Arc::new(AtomicBool::new(false));
        let threads: Vec<_> = (0..8u32)
            .map(|n| {
                std::thread::spawn(move || {
                    for i in 0..2_000u32 {
                        xbase::info!(target: "t", "from a thread", thread = n, i = i);
                        xbase::debug!(target: "t", "from a thread", thread = n, i = i);
                    }
                })
            })
            .collect();
        let switcher = {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                let filters = [
                    LevelFilter::Off,
                    LevelFilter::Trace,
                    LevelFilter::Info,
                    LevelFilter::Error,
                    LevelFilter::Debug,
                ];
                let mut changes = 0usize;
                while !stop.load(Ordering::SeqCst) || changes < 500 {
                    log::set_level(filters[changes % filters.len()]);
                    let _ = log::level();
                    changes += 1;
                }
                changes
            })
        };
        for thread in threads {
            thread.join().expect("a logging thread panicked");
        }
        stop.store(true, Ordering::SeqCst);
        assert!(switcher.join().expect("the switching thread panicked") > 0);
        keep.lines()
    });

    // No torn lines: every line is one whole record of one thread.
    assert!(lines.len() <= 32_000);
    let mut seen = std::collections::HashSet::new();
    for line in &lines {
        let rest = line
            .strip_prefix("INFO t from a thread thread=")
            .or_else(|| line.strip_prefix("DEBUG t from a thread thread="))
            .unwrap_or_else(|| panic!("a torn line: {line:?}"));
        let (thread, i) = rest.split_once(" i=").expect("both fields");
        assert!(thread.parse::<u32>().unwrap() < 8);
        assert!(i.parse::<u32>().unwrap() < 2_000);
        assert!(seen.insert(line.clone()), "a record was written twice");
    }

    // Afterwards the level is whatever is set, and logging works.
    log::set_level(LevelFilter::Info);
    let (keep, logger) = keep_logger();
    drop(log::set_logger(logger));
    xbase::info!(target: "t", "after");
    assert_eq!(keep.lines(), ["INFO t after"]);
    drop(log::clear_logger());
}

#[test]
fn threads_log_while_logger_level_and_scopes_change() {
    let _serial = serial();
    let (a, logger_a) = keep_logger();
    let (b, logger_b) = keep_logger();
    let before = log::stats();
    let (a_lines, b_lines) = within(120, move || {
        let stop = Arc::new(AtomicBool::new(false));
        let loggers: Vec<_> = (0..6u32)
            .map(|n| {
                std::thread::spawn(move || {
                    for i in 0..2_000u32 {
                        xbase::warn!("m", thread = n, i = i);
                        xbase::log!(target: "t", Level::Error, format_args!("{n}/{i}"));
                        if i % 97 == 0 {
                            log::flush();
                            let _ = log::logger();
                            let _ = log::enabled(Level::Info);
                        }
                    }
                })
            })
            .collect();
        // Two threads that log under scopes of their own all the while.
        let scoped: Vec<_> = (0..2u32)
            .map(|n| {
                std::thread::spawn(move || {
                    for round in 0..200u32 {
                        let (keep, logger) = keep_logger();
                        let _scope = log::scoped(logger);
                        for i in 0..10u32 {
                            xbase::info!(target: "s", "scoped", thread = n, round = round, i = i);
                        }
                        // A scope gets all records of its thread and no others.
                        let lines = keep.lines();
                        assert_eq!(lines.len(), 10);
                        let mine = format!("INFO s scoped thread={n} round={round} i=");
                        assert!(lines.iter().all(|line| line.starts_with(&mine)));
                    }
                })
            })
            .collect();
        let swapper = {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                let mut round = 0usize;
                while !stop.load(Ordering::SeqCst) || round < 500 {
                    match round % 5 {
                        0 => drop(log::set_logger(logger_a.clone())),
                        1 => log::set_level(LevelFilter::Error),
                        2 => drop(log::set_logger(logger_b.clone())),
                        3 => log::set_level(LevelFilter::Trace),
                        _ => drop(log::clear_logger()),
                    }
                    round += 1;
                }
                round
            })
        };
        for thread in loggers.into_iter().chain(scoped) {
            thread.join().expect("a logging thread panicked");
        }
        stop.store(true, Ordering::SeqCst);
        assert!(swapper.join().expect("the swapping thread panicked") > 0);
        (a.lines(), b.lines())
    });

    let total = a_lines.len() + b_lines.len();
    assert!(total <= 24_000);
    for line in a_lines.iter().chain(&b_lines) {
        let whole = line.starts_with("WARN log_global m thread=") || line.starts_with("ERROR t ");
        assert!(whole, "a torn or foreign line: {line:?}");
        assert!(!line.contains("scoped"), "a scoped record leaked: {line:?}");
    }
    // Nothing failed, nothing was dropped: only the level decided.
    assert_eq!(moved(before), (0, 0, 0));
    // All scopes are gone: the fast level is the program's again.
    drop(log::clear_logger());
    assert!(!log::enabled(Level::Error));
}

// ------------------------------------------- a sink that changes the logger

#[test]
fn a_sink_may_replace_the_logger_from_inside_write() {
    // G6
    let _serial = serial();
    struct Swapping {
        keep: Keep,
        next: Mutex<Option<Logger>>,
    }
    impl Sink for Swapping {
        fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
            let next = self.next.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(next) = next {
                // The logger that is replaced is the one this sink
                // belongs to. It comes back here and is dropped here.
                let replaced = log::set_logger(next);
                assert!(replaced.is_some());
            }
            self.keep.write(record)
        }
    }
    let (second_keep, second) = keep_logger();
    let first_keep = Keep::default();
    let first = Logger::new(Swapping {
        keep: first_keep.clone(),
        next: Mutex::new(Some(second.with_level(LevelFilter::Debug))),
    });
    drop(log::set_logger(first));
    let before = log::stats();

    within(30, || {
        xbase::info!(target: "t", "one");
        xbase::debug!(target: "t", "two");
    });

    assert_eq!(first_keep.lines(), ["INFO t one"]);
    assert_eq!(second_keep.lines(), ["DEBUG t two"]);
    assert_eq!(log::level(), LevelFilter::Debug);
    assert_eq!(moved(before), (0, 0, 0));
    drop(log::clear_logger());
}

#[test]
fn a_sink_may_call_every_function_of_the_module_from_inside_write() {
    // G6, G61: the rest of the module, called from inside a sink.
    let _serial = serial();
    struct Busy {
        keep: Keep,
        flushes: Arc<AtomicUsize>,
    }
    impl Sink for Busy {
        fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
            match record.target() {
                "level" => log::set_level(LevelFilter::Trace),
                "clear" => {
                    let me = log::clear_logger();
                    assert!(me.is_some());
                    assert_eq!(log::level(), LevelFilter::Off);
                    assert!(!log::enabled(Level::Error));
                }
                "read" => {
                    let me = log::logger().expect("a logger is set");
                    assert_eq!(me.level(), log::level());
                    me.set_level(LevelFilter::Warn);
                    let _ = log::stats();
                    let _ = log::enabled(Level::Info);
                }
                "flush" => {
                    // Skipped and counted: the thread is inside a log call.
                    log::flush();
                    drop(log::flush_guard());
                }
                "scope" => {
                    let (_, other) = keep_logger();
                    let _scope = log::scoped(other);
                    xbase::error!("dropped: the thread is inside a log call");
                }
                "init" => {
                    log::init(LevelFilter::Off);
                    log::init_json(LevelFilter::Off);
                }
                _ => {}
            }
            self.keep.write(record)
        }
        fn flush(&self) -> xbase::Result<()> {
            self.flushes.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }
    let keep = Keep::default();
    let flushes = Arc::new(AtomicUsize::new(0));
    let logger = Logger::new(Busy {
        keep: keep.clone(),
        flushes: Arc::clone(&flushes),
    });
    drop(log::set_logger(logger.clone()));
    let before = log::stats();

    let logger = within(30, move || {
        xbase::info!(target: "level", "1");
        assert_eq!(log::level(), LevelFilter::Trace);
        xbase::trace!(target: "read", "2");
        assert_eq!(log::level(), LevelFilter::Warn);
        xbase::warn!(target: "flush", "3");
        xbase::warn!(target: "scope", "4");
        xbase::warn!(target: "clear", "5");
        assert!(log::logger().is_none());
        xbase::error!(target: "t", "nobody");
        // Set again, then let the sink replace itself by `init`.
        drop(log::set_logger(logger.clone()));
        xbase::warn!(target: "init", "6");
        logger
    });

    assert_eq!(
        keep.lines(),
        [
            "INFO level 1",
            "TRACE read 2",
            "WARN flush 3",
            "WARN scope 4",
            "WARN clear 5",
            "WARN init 6"
        ]
    );
    // Two skipped flushes and one dropped record; nothing else.
    assert_eq!(moved(before), (3, 0, 0));
    assert_eq!(flushes.load(Ordering::SeqCst), 0);
    // `init` from inside the sink took its place.
    assert_eq!(log::level(), LevelFilter::Off);
    assert!(log::logger().is_some());
    drop(logger);
    drop(log::clear_logger());
}

// -------------------------------------------------- scopes and the program

#[test]
fn scoped_records_stay_on_their_thread() {
    // G7
    let _serial = serial();
    let (global_keep, global_logger) = keep_logger();
    drop(log::set_logger(global_logger.with_level(LevelFilter::Warn)));
    assert!(!log::enabled(Level::Info));

    let (scope_keep, scope_logger) = keep_logger();
    {
        let _scope = log::scoped(scope_logger.with_level(LevelFilter::Trace));
        // While a scope is alive, the fast level is open.
        for level in LEVELS {
            assert!(log::enabled(level));
        }
        // The level of the program is still its own.
        assert_eq!(log::level(), LevelFilter::Warn);

        xbase::trace!(target: "t", "this thread");
        xbase::error!(target: "t", "this thread");
        within(30, || {
            xbase::error!(target: "t", "another thread");
            xbase::info!(target: "t", "another thread, below the program's level");
        });
        // `flush` goes to the logger this thread logs to.
        log::flush();
    }
    assert_eq!(
        scope_keep.lines(),
        ["TRACE t this thread", "ERROR t this thread"]
    );
    assert_eq!(global_keep.lines(), ["ERROR t another thread"]);

    // After the last guard the fast level is the program's level again.
    assert!(log::enabled(Level::Warn));
    assert!(!log::enabled(Level::Info));
    xbase::warn!(target: "t", "to the program again");
    assert_eq!(global_keep.lines().len(), 2);
    drop(log::clear_logger());
    assert!(!log::enabled(Level::Error));
}

#[test]
fn the_fast_level_follows_the_number_of_live_scopes() {
    // G7
    let _serial = serial();
    assert!(!log::enabled(Level::Error));
    let (_, logger) = keep_logger();
    let quiet = logger.with_level(LevelFilter::Off);

    // Nested, restored in order.
    let outer = log::scoped(quiet.clone());
    assert!(log::enabled(Level::Trace));
    let inner = log::scoped(quiet.clone());
    drop(inner);
    assert!(log::enabled(Level::Trace), "one scope is still alive");
    drop(outer);
    assert!(!log::enabled(Level::Error));

    // Dropped out of order.
    let first = log::scoped(quiet.clone());
    let second = log::scoped(quiet.clone());
    let third = log::scoped(quiet.clone());
    drop(first);
    assert!(log::enabled(Level::Trace));
    drop(third);
    assert!(log::enabled(Level::Trace));
    drop(second);
    assert!(!log::enabled(Level::Error));

    // Scopes on two threads: the level is restored when both are gone.
    let (ready_tx, ready_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let other = {
        let quiet = quiet.clone();
        std::thread::spawn(move || {
            let _scope = log::scoped(quiet);
            ready_tx.send(()).unwrap();
            let _ = done_rx.recv_timeout(Duration::from_secs(60));
        })
    };
    ready_rx.recv_timeout(Duration::from_secs(60)).unwrap();
    assert!(log::enabled(Level::Trace));
    let mine = log::scoped(quiet.clone());
    drop(mine);
    assert!(
        log::enabled(Level::Trace),
        "the other thread's scope is alive"
    );
    done_tx.send(()).unwrap();
    other.join().unwrap();
    assert!(!log::enabled(Level::Error));

    // With a program-wide logger the level goes back to that one.
    drop(log::set_logger(quiet.clone().with_level(LevelFilter::Warn)));
    {
        let _scope = log::scoped(quiet.clone());
        assert!(log::enabled(Level::Trace));
        // A change of the program's level waits for the scope to end.
        log::set_level(LevelFilter::Error);
        assert!(log::enabled(Level::Trace));
    }
    assert!(log::enabled(Level::Error));
    assert!(!log::enabled(Level::Warn));

    // A guard that is leaked on a thread that ends is cleaned up.
    drop(log::clear_logger());
    let leaking = quiet.clone();
    std::thread::spawn(move || std::mem::forget(log::scoped(leaking)))
        .join()
        .unwrap();
    assert!(!log::enabled(Level::Error));

    // A scope that unwinds is ended too.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _scope = log::scoped(quiet);
        panic!("unwinding through a scope (this panic is part of a test)");
    }));
    assert!(result.is_err());
    assert!(!log::enabled(Level::Error));
}

// ------------------------------------------------------- failures, counted

#[test]
fn a_display_that_panics_is_counted_once() {
    // G24
    let _serial = serial();
    struct Bad;
    impl fmt::Display for Bad {
        fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
            panic!("the value broke (this panic is part of a test)");
        }
    }
    let (keep, logger) = keep_logger();
    drop(log::set_logger(logger));

    let before = log::stats();
    xbase::info!(target: "t", Bad);
    assert_eq!(moved(before), (0, 0, 1));
    assert!(keep.lines().is_empty());

    let before = log::stats();
    xbase::info!(target: "t", "m", v = log::display(&Bad));
    assert_eq!(moved(before), (0, 0, 1));
    assert!(keep.lines().is_empty());

    // The caller continues and the next record is written normally.
    let before = log::stats();
    xbase::info!(target: "t", "after", n = 1);
    assert_eq!(moved(before), (0, 0, 0));
    assert_eq!(keep.lines(), ["INFO t after n=1"]);
    drop(log::clear_logger());
}

#[test]
fn a_display_that_logs_is_counted_once() {
    // G25
    let _serial = serial();
    struct Chatty;
    impl fmt::Display for Chatty {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            xbase::error!(target: "inner", "from inside Display");
            f.write_str("outer text")
        }
    }
    let (keep, logger) = keep_logger();
    drop(log::set_logger(logger));

    let before = log::stats();
    xbase::info!(target: "t", Chatty);
    assert_eq!(moved(before), (1, 0, 0));
    assert_eq!(keep.lines(), ["INFO t outer text"]);

    let before = log::stats();
    xbase::info!(target: "t", "m", v = log::display(&Chatty));
    assert_eq!(moved(before), (1, 0, 0));
    assert_eq!(keep.lines(), ["INFO t outer text", "INFO t m v=outer text"]);

    // An inner call below the level is not a dropped record.
    struct Quiet;
    impl fmt::Display for Quiet {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            xbase::debug!(target: "inner", "below the level");
            f.write_str("quiet")
        }
    }
    let before = log::stats();
    xbase::info!(target: "t", Quiet);
    assert_eq!(moved(before), (0, 0, 0));
    drop(log::clear_logger());
}

#[test]
fn a_sink_that_fails_or_logs_is_counted_once() {
    // G38, G39
    let _serial = serial();
    struct Odd(Keep);
    impl Sink for Odd {
        fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
            match record.target() {
                "error" => Err(xbase::Error::internal("test.sink.broken", "closed")),
                "log" => {
                    xbase::error!(target: "log", "again and again");
                    self.0.write(record)
                }
                "panic" => panic!("the sink broke (this panic is part of a test)"),
                _ => self.0.write(record),
            }
        }
    }
    let keep = Keep::default();
    drop(log::set_logger(Logger::new(Odd(keep.clone()))));

    let before = log::stats();
    xbase::error!(target: "error", "lost");
    assert_eq!(moved(before), (0, 1, 0));

    let before = log::stats();
    within(30, || xbase::error!(target: "log", "once"));
    assert_eq!(moved(before), (1, 0, 0));

    let before = log::stats();
    xbase::error!(target: "panic", "lost");
    assert_eq!(moved(before), (0, 0, 1));

    let before = log::stats();
    xbase::error!(target: "fine", "kept");
    assert_eq!(moved(before), (0, 0, 0));
    assert_eq!(keep.lines(), ["ERROR log once", "ERROR fine kept"]);
    drop(log::clear_logger());
}

// ------------------------------------------------------------------- flush

#[test]
fn flush_and_the_flush_guard() {
    // G41, G61
    let _serial = serial();
    struct Flushy {
        flushes: Arc<AtomicUsize>,
        mode: &'static str,
    }
    impl Sink for Flushy {
        fn write(&self, _: &Record<'_>) -> xbase::Result<()> {
            Ok(())
        }
        fn flush(&self) -> xbase::Result<()> {
            self.flushes.fetch_add(1, Ordering::SeqCst);
            match self.mode {
                "error" => Err(xbase::Error::internal("test.sink.flush", "cannot flush")),
                "panic" => panic!("the flush broke (this panic is part of a test)"),
                _ => Ok(()),
            }
        }
    }
    let flushes = Arc::new(AtomicUsize::new(0));
    let make = |mode| {
        Logger::new(Flushy {
            flushes: Arc::clone(&flushes),
            mode,
        })
    };

    // No logger: nothing happens.
    let before = log::stats();
    log::flush();
    drop(log::flush_guard());
    assert_eq!(flushes.load(Ordering::SeqCst), 0);
    assert_eq!(moved(before), (0, 0, 0));

    // A guard flushes once, when it is dropped, not before.
    drop(log::set_logger(make("fine").with_level(LevelFilter::Off)));
    let guard = log::flush_guard();
    assert_eq!(flushes.load(Ordering::SeqCst), 0);
    assert!(format!("{guard:?}").contains("FlushGuard"));
    drop(guard);
    assert_eq!(flushes.load(Ordering::SeqCst), 1);
    log::flush();
    assert_eq!(flushes.load(Ordering::SeqCst), 2);
    assert_eq!(moved(before), (0, 0, 0));

    // A guard made before the logger was set flushes the logger that is
    // there when it is dropped.
    drop(log::clear_logger());
    let early = log::flush_guard();
    drop(log::set_logger(make("fine")));
    drop(early);
    assert_eq!(flushes.load(Ordering::SeqCst), 3);

    // A flush that returns an error: swallowed and counted.
    drop(log::set_logger(make("error")));
    let before = log::stats();
    log::flush();
    assert_eq!(moved(before), (0, 1, 0));
    drop(log::flush_guard());
    assert_eq!(moved(before), (0, 2, 0));

    // A flush that panics: swallowed and counted, also inside a guard
    // that is dropped while the thread is already unwinding.
    drop(log::set_logger(make("panic")));
    let before = log::stats();
    log::flush();
    assert_eq!(moved(before), (0, 0, 1));
    drop(log::flush_guard());
    assert_eq!(moved(before), (0, 0, 2));
    let result = std::panic::catch_unwind(|| {
        let _guard = log::flush_guard();
        panic!("unwinding through a flush guard (this panic is part of a test)");
    });
    assert!(result.is_err());
    assert_eq!(moved(before), (0, 0, 3));
    assert_eq!(flushes.load(Ordering::SeqCst), 8);

    // With a scope, `flush` goes to the scoped logger of the thread.
    let scoped_flushes = Arc::new(AtomicUsize::new(0));
    {
        let _scope = log::scoped(Logger::new(Flushy {
            flushes: Arc::clone(&scoped_flushes),
            mode: "fine",
        }));
        log::flush();
    }
    assert_eq!(scoped_flushes.load(Ordering::SeqCst), 1);
    assert_eq!(flushes.load(Ordering::SeqCst), 8);
    drop(log::clear_logger());
}

// ------------------------------------------------------ the end of a thread

/// Logs when the thread that touched it ends.
struct LogsAtThreadEnd;

impl Drop for LogsAtThreadEnd {
    fn drop(&mut self) {
        xbase::info!(target: "tls", "the thread ends", n = 1);
        xbase::log::flush();
    }
}

thread_local! {
    static AT_END: LogsAtThreadEnd = const { LogsAtThreadEnd };
}

#[test]
fn logging_from_a_thread_local_destructor() {
    // G43, G60
    let _serial = serial();
    let (keep, logger) = keep_logger();
    drop(log::set_logger(logger));

    // No scope anywhere: the record goes to the program's logger.
    let before = log::stats();
    std::thread::spawn(|| AT_END.with(|_| ()))
        .join()
        .expect("the thread ended in a panic");
    assert_eq!(keep.lines(), ["INFO tls the thread ends n=1"]);
    assert_eq!(moved(before), (0, 0, 0));

    // A scope is alive on this thread while other threads end. The
    // order in which a thread's locals are destroyed is not ours to
    // choose, so both orders are tried. In each, the record is either
    // written or dropped and counted; never a panic.
    let (scope_keep, scope_logger) = keep_logger();
    let _scope = log::scoped(scope_logger.clone());
    for scope_first in [true, false] {
        let before = log::stats();
        let written = keep.lines().len();
        let (thread_keep, thread_logger) = keep_logger();
        std::thread::spawn(move || {
            if scope_first {
                drop(log::scoped(thread_logger));
                AT_END.with(|_| ());
            } else {
                AT_END.with(|_| ());
                drop(log::scoped(thread_logger));
            }
        })
        .join()
        .expect("the thread ended in a panic");
        let written = keep.lines().len() - written;
        let (dropped, errors, panics) = moved(before);
        assert_eq!((errors, panics), (0, 0));
        assert!(
            (written == 1 && dropped == 0) || (written == 0 && dropped == 1),
            "written {written}, dropped {dropped}"
        );
        assert!(thread_keep.lines().is_empty());
    }

    // The same with a scope that is still alive when the thread ends
    // (its guard was leaked): written to it, or dropped and counted.
    for scope_first in [true, false] {
        let before = log::stats();
        let written = keep.lines().len();
        let (thread_keep, thread_logger) = keep_logger();
        std::thread::spawn(move || {
            if scope_first {
                std::mem::forget(log::scoped(thread_logger));
                AT_END.with(|_| ());
            } else {
                AT_END.with(|_| ());
                std::mem::forget(log::scoped(thread_logger));
            }
        })
        .join()
        .expect("the thread ended in a panic");
        let to_program = keep.lines().len() - written;
        let to_scope = thread_keep.lines().len();
        let (dropped, errors, panics) = moved(before);
        assert_eq!((errors, panics), (0, 0));
        assert_eq!(to_program, 0);
        assert!(
            (to_scope == 1 && dropped == 0) || (to_scope == 0 && dropped == 1),
            "to the scope {to_scope}, dropped {dropped}"
        );
    }
    assert!(scope_keep.lines().is_empty());
    drop(_scope);
    drop(log::clear_logger());
    assert!(!log::enabled(Level::Error));
}

#[test]
fn fields_reach_the_program_logger_unchanged() {
    let _serial = serial();
    let (keep, logger) = keep_logger();
    drop(log::set_logger(logger.with_level(LevelFilter::Trace)));
    let fields = [Field::new("k", Value::U64(1))];
    log::__log(Level::Trace, "t", &"direct", &fields);
    xbase::trace!("by macro", k = 1u8);
    assert_eq!(
        keep.lines(),
        ["TRACE t direct k=1", "TRACE log_global by macro k=1"]
    );
    drop(log::clear_logger());
}

// ------------------------------------- finding B1 of the wave 1 review

/// A cause that panics when it is dropped.
#[derive(Debug)]
struct DropBomb;

impl fmt::Display for DropBomb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a cause that panics when dropped")
    }
}

impl std::error::Error for DropBomb {}

impl Drop for DropBomb {
    fn drop(&mut self) {
        panic!("dropped (this panic is part of a test)");
    }
}

/// A sink whose `write` and `flush` return an error that panics when it
/// is dropped: directly, or two causes down.
struct ReturnsBomb {
    deep: bool,
}

impl ReturnsBomb {
    fn error(&self) -> xbase::Error {
        let error = xbase::Error::internal("test.sink.bomb", "failed").with_source(DropBomb);
        if self.deep {
            xbase::Error::internal("test.sink.bomb", "outer")
                .with_source(xbase::Error::internal("test.sink.bomb", "middle").with_source(error))
        } else {
            error
        }
    }
}

impl Sink for ReturnsBomb {
    fn write(&self, _: &Record<'_>) -> xbase::Result<()> {
        Err(self.error())
    }
    fn flush(&self) -> xbase::Result<()> {
        Err(self.error())
    }
}

#[test]
fn an_error_that_panics_when_dropped_does_not_get_out_of_a_log_call() {
    // G63 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Finding B1 of the wave 1 review: the error a sink returned was
    // dropped after the caught region, and the panic of its cause went
    // up into the code that logged. A panic that gets out here fails
    // the test; `within` runs the calls on a thread of their own.
    let _serial = serial();
    for deep in [false, true] {
        let moved_by = within(20, move || {
            let mut moves = Vec::new();
            let mut step = |work: &dyn Fn()| {
                let before = log::stats();
                work();
                moves.push(moved(before));
            };
            // A logger held by the caller.
            let logger = Logger::new(ReturnsBomb { deep });
            step(&|| logger.log(Level::Error, "t", &"m", &[]));
            step(&|| logger.flush());
            // The logger of the program, through the macros.
            drop(log::set_logger(logger.clone()));
            step(&|| xbase::error!(target: "t", "m", n = 1));
            step(&|| xbase::log!(Level::Info, "m"));
            step(&|| log::flush());
            step(&|| drop(log::flush_guard()));
            drop(log::clear_logger());
            // A scoped logger.
            {
                let _scope = log::scoped(logger.clone());
                step(&|| xbase::warn!("m"));
                step(&|| log::flush());
            }
            moves
        });
        // Every call: no re-entry, no write error, one caught panic.
        assert_eq!(moved_by, vec![(0, 0, 1); 8], "deep: {deep}");
    }
    // Logging still works afterwards.
    let (keep, logger) = keep_logger();
    logger.log(Level::Info, "t", &"after", &[]);
    assert_eq!(keep.lines().len(), 1);
}

/// A sink that panics when it is dropped.
struct BombSink(Arc<AtomicUsize>);

impl Sink for BombSink {
    fn write(&self, _: &Record<'_>) -> xbase::Result<()> {
        Ok(())
    }
}

impl Drop for BombSink {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
        panic!("the sink was dropped (this panic is part of a test)");
    }
}

#[test]
fn a_sink_that_panics_when_dropped_is_caught_wherever_xbase_drops_it() {
    // G63 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // The same class as B1: every place where xbase itself lets go of
    // the last handle to a logger does so behind the guard.
    let _serial = serial();
    let drops = Arc::new(AtomicUsize::new(0));
    let bomb = {
        let drops = Arc::clone(&drops);
        move || Logger::new(BombSink(Arc::clone(&drops)))
    };

    // `init` and `init_json` replace the logger of the program.
    drop(log::set_logger(bomb()));
    let before = log::stats();
    log::init(LevelFilter::Off);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(moved(before), (0, 0, 1));
    drop(log::set_logger(bomb()));
    log::init_json(LevelFilter::Off);
    assert_eq!(drops.load(Ordering::SeqCst), 2);
    assert_eq!(moved(before), (0, 0, 2));
    drop(log::clear_logger());

    // The end of a scope.
    let before = log::stats();
    let scope = log::scoped(bomb());
    xbase::info!("m");
    drop(scope);
    assert_eq!(drops.load(Ordering::SeqCst), 3);
    assert_eq!(moved(before), (0, 0, 1));

    // Scopes dropped out of order, each with such a sink.
    let before = log::stats();
    let first = log::scoped(bomb());
    let second = log::scoped(bomb());
    drop(first);
    drop(second);
    assert_eq!(drops.load(Ordering::SeqCst), 5);
    assert_eq!(moved(before), (0, 0, 2));

    // A thread that ends with a guard it forgot.
    let before = log::stats();
    let make = bomb.clone();
    std::thread::spawn(move || {
        std::mem::forget(log::scoped(make()));
        xbase::info!("m");
    })
    .join()
    .expect("the thread must end without a panic");
    assert_eq!(drops.load(Ordering::SeqCst), 6);
    assert_eq!(moved(before), (0, 0, 1));
    assert!(!log::enabled(Level::Error));

    // A sink that drops the last handle to another logger while it
    // writes: the drop happens inside the log call, and is caught there.
    struct Holder(Mutex<Option<Logger>>);
    impl Sink for Holder {
        fn write(&self, _: &Record<'_>) -> xbase::Result<()> {
            let held = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
            drop(held);
            Ok(())
        }
    }
    let before = log::stats();
    let logger = Logger::new(Holder(Mutex::new(Some(bomb()))));
    logger.log(Level::Info, "t", &"m", &[]);
    assert_eq!(drops.load(Ordering::SeqCst), 7);
    assert_eq!(moved(before), (0, 0, 1));
    logger.log(Level::Info, "t", &"m", &[]);
    assert_eq!(moved(before), (0, 0, 1));

    // A logger that the caller gets back is the caller's: its sink is
    // dropped where the caller drops it, and the panic is the caller's.
    drop(log::set_logger(bomb()));
    let mine = log::clear_logger().expect("a logger was set");
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || drop(mine)));
    assert!(result.is_err());
    assert_eq!(drops.load(Ordering::SeqCst), 8);
}

#[test]
fn a_panic_payload_that_panics_when_dropped_is_caught_in_every_path() {
    // G63 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    let _serial = serial();
    struct PayloadBomb;
    impl Drop for PayloadBomb {
        fn drop(&mut self) {
            panic!("the payload was dropped (this panic is part of a test)");
        }
    }
    struct Throws;
    impl Sink for Throws {
        fn write(&self, _: &Record<'_>) -> xbase::Result<()> {
            std::panic::panic_any(PayloadBomb)
        }
        fn flush(&self) -> xbase::Result<()> {
            std::panic::panic_any(PayloadBomb)
        }
    }
    let before = log::stats();
    let logger = Logger::new(Throws);
    logger.log(Level::Error, "t", &"m", &[]);
    logger.flush();
    drop(log::set_logger(logger));
    xbase::error!("m");
    log::flush();
    drop(log::flush_guard());
    drop(log::clear_logger());
    assert_eq!(moved(before), (0, 0, 5));
}
