// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Levels, values, records, `Logger`, the guard and the scoped logger.
//!
//! Nothing here sets the logger of the program; those tests are in
//! `log_global.rs`. The counters of `stats()` are shared by every test
//! of this file, so a test compares "before" with "after" and allows
//! other tests to have counted too.

use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use xbase::log::{
    self, Field, Level, LevelFilter, Logger, Record, Sink, Stats, ToValue, Value, debug, display,
    redacted,
};
use xbase::{Error, ErrorKind, Secret};

const LEVELS: [Level; 5] = [
    Level::Trace,
    Level::Debug,
    Level::Info,
    Level::Warn,
    Level::Error,
];

const FILTERS: [LevelFilter; 6] = [
    LevelFilter::Trace,
    LevelFilter::Debug,
    LevelFilter::Info,
    LevelFilter::Warn,
    LevelFilter::Error,
    LevelFilter::Off,
];

/// One value as text, the way this file's sink writes it.
fn show(value: &Value<'_>) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::I64(n) => n.to_string(),
        Value::U64(n) => n.to_string(),
        Value::F64(x) => format!("{x:?}"),
        Value::Str(s) => (*s).to_string(),
        Value::Bytes(bytes) => format!("{bytes:02x?}"),
        Value::Display(shown) => shown.to_string(),
        Value::Debug(shown) => format!("{shown:?}"),
        Value::Error(error) => format!("error({error})"),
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

// ---------------------------------------------------------------- levels

#[test]
fn levels_are_ordered() {
    // G2
    assert!(Level::Trace < Level::Debug);
    assert!(Level::Debug < Level::Info);
    assert!(Level::Info < Level::Warn);
    assert!(Level::Warn < Level::Error);
    let mut sorted = [
        Level::Error,
        Level::Info,
        Level::Trace,
        Level::Warn,
        Level::Debug,
    ];
    sorted.sort();
    assert_eq!(sorted, LEVELS);

    // The filters have the same order, with `Off` above them all.
    let mut filters = FILTERS;
    filters.reverse();
    filters.sort();
    assert_eq!(filters, FILTERS);
    for (level, filter) in LEVELS.into_iter().zip(FILTERS) {
        assert_eq!(LevelFilter::from(level), filter);
        assert_eq!(level as u8, filter as u8);
        assert!(filter < LevelFilter::Off);
    }
    assert_eq!(Level::Trace as u8, 1);
    assert_eq!(Level::Error as u8, 5);
    assert_eq!(LevelFilter::Off as u8, 6);
}

#[test]
fn a_filter_passes_its_level_and_above() {
    // G2
    let (_, logger) = keep_logger();
    for filter in FILTERS {
        logger.set_level(filter);
        assert_eq!(logger.level(), filter);
        for level in LEVELS {
            let passes = (level as u8) >= (filter as u8);
            assert_eq!(logger.enabled(level), passes, "{filter:?} and {level:?}");
        }
    }

    let (keep, logger) = keep_logger();
    let logger = logger.with_level(LevelFilter::Warn);
    for level in LEVELS {
        logger.log(level, "t", &"m", &[]);
    }
    assert_eq!(keep.lines(), ["WARN t m", "ERROR t m"]);

    let (keep, logger) = keep_logger();
    let logger = logger.with_level(LevelFilter::Off);
    for level in LEVELS {
        assert!(!logger.enabled(level));
        logger.log(level, "t", &"m", &[]);
    }
    assert!(keep.lines().is_empty());
}

#[test]
fn level_names() {
    let names = ["TRACE", "DEBUG", "INFO", "WARN", "ERROR"];
    for (level, name) in LEVELS.into_iter().zip(names) {
        assert_eq!(level.as_str(), name);
        assert_eq!(level.to_string(), name);
        assert_eq!(format!("{level}"), name);
    }
    // A width is honoured, so a sink can line the levels up.
    // G79 (a new item; see docs/plan/catalogue-additions.md)
    assert_eq!(format!("{:5}|", Level::Warn), "WARN |");
    assert_eq!(format!("{:>7}|", Level::Info), "   INFO|");
    assert_eq!(format!("{:>7}", Level::Warn), "   WARN");
    assert_eq!(format!("{:<7}", Level::Warn), "WARN   ");
    assert_eq!(format!("{:^7}", Level::Error), " ERROR ");
    assert_eq!(format!("{:*<7}", Level::Trace), "TRACE**");
    assert_eq!(format!("{:.2}", Level::Error), "ER");
    assert_eq!(format!("{:?}", Level::Warn), "Warn");
    assert_eq!(format!("{:?}", LevelFilter::Off), "Off");
    // `as_str` works in a constant.
    const NAME: &str = Level::Info.as_str();
    assert_eq!(NAME, "INFO");
}

#[test]
fn levels_parse_in_any_ascii_case() {
    // G3
    for (level, filter) in LEVELS.into_iter().zip(FILTERS) {
        let upper = level.as_str();
        let lower = upper.to_ascii_lowercase();
        let mut mixed = lower.clone();
        mixed[..1].make_ascii_uppercase();
        let mut odd = String::new();
        for (i, c) in lower.chars().enumerate() {
            odd.push(if i % 2 == 0 {
                c
            } else {
                c.to_ascii_uppercase()
            });
        }
        for text in [upper, &lower, &mixed, &odd] {
            assert_eq!(text.parse::<Level>().unwrap(), level, "{text}");
            assert_eq!(text.parse::<LevelFilter>().unwrap(), filter, "{text}");
        }
    }
    assert_eq!("info".parse::<Level>().unwrap(), Level::Info);
    assert_eq!("INFO".parse::<Level>().unwrap(), Level::Info);
    assert_eq!("Info".parse::<Level>().unwrap(), Level::Info);
    for off in ["off", "OFF", "Off", "oFf"] {
        assert_eq!(off.parse::<LevelFilter>().unwrap(), LevelFilter::Off);
    }
}

#[test]
fn unknown_level_names_are_errors() {
    // G3
    let huge = "i".repeat(1024 * 1024);
    let huge_info = format!("info{}", "o".repeat(1024 * 1024));
    let bad = [
        "warning",
        "",
        " info",
        "info ",
        "info\n",
        "\tinfo",
        "inf",
        "infoo",
        "err",
        "fatal",
        "critical",
        "none",
        "all",
        "0",
        "3",
        "info\0",
        "ınfo",         // dotless i: only ASCII case is folded
        "İNFO",         // dotted capital I
        "ＩＮＦＯ",     // full-width letters
        "in\u{200b}fo", // a zero-width space inside
        "o\u{0303}ff",
        huge.as_str(),
        huge_info.as_str(),
    ];
    for text in bad {
        let error = text.parse::<Level>().unwrap_err();
        assert_eq!(error.code(), "xbase.log.invalid_level");
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
        let error = text.parse::<LevelFilter>().unwrap_err();
        assert_eq!(error.code(), "xbase.log.invalid_level");
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
    }
    // `off` is a filter, not a level.
    assert_eq!(
        "off".parse::<Level>().unwrap_err().code(),
        "xbase.log.invalid_level"
    );
    for text in ["of", "offf", " off", "off ", "0ff"] {
        assert!(text.parse::<LevelFilter>().is_err(), "{text:?}");
    }
}

#[test]
fn a_level_error_does_not_repeat_its_input() {
    // G3: the error text says nothing about what was given.
    let marker = "hunter2-MARKER-\u{1b}[31m";
    for error in [
        marker.parse::<Level>().unwrap_err(),
        marker.parse::<LevelFilter>().unwrap_err(),
    ] {
        let texts = [
            error.to_string(),
            format!("{error:?}"),
            format!("{:#?}", error),
            error.report().to_string(),
            error.message().to_string(),
        ];
        for text in texts {
            assert!(!text.contains("MARKER"), "{text}");
            assert!(!text.contains("hunter2"), "{text}");
            assert!(!text.contains('\u{1b}'), "{text}");
        }
        assert_eq!(error.attrs().count(), 0);
    }
}

#[test]
fn levels_work_as_keys() {
    let set: HashSet<Level> = LEVELS.into_iter().chain(LEVELS).collect();
    assert_eq!(set.len(), 5);
    let set: HashSet<LevelFilter> = FILTERS.into_iter().collect();
    assert_eq!(set.len(), 6);
    let copy = Level::Info;
    let same = copy;
    assert_eq!(copy, same);
}

// ---------------------------------------------------------------- values

#[test]
fn every_listed_type_is_a_value() {
    assert!(matches!(true.to_value(), Value::Bool(true)));
    assert!(matches!((-1i8).to_value(), Value::I64(-1)));
    assert!(matches!(i16::MIN.to_value(), Value::I64(-32_768)));
    assert!(matches!(i32::MAX.to_value(), Value::I64(2_147_483_647)));
    assert!(matches!(i64::MIN.to_value(), Value::I64(i64::MIN)));
    assert!(matches!(isize::MIN.to_value(), Value::I64(n) if n == isize::MIN as i64));
    assert!(matches!(isize::MAX.to_value(), Value::I64(n) if n == isize::MAX as i64));
    assert!(matches!(u8::MAX.to_value(), Value::U64(255)));
    assert!(matches!(u16::MAX.to_value(), Value::U64(65_535)));
    assert!(matches!(u32::MAX.to_value(), Value::U64(4_294_967_295)));
    assert!(matches!(u64::MAX.to_value(), Value::U64(u64::MAX)));
    assert!(matches!(usize::MAX.to_value(), Value::U64(n) if n == usize::MAX as u64));
    // An `f32` stays an `f32` (finding B7 of the wave 1 review).
    assert!(matches!(1.5f32.to_value(), Value::F32(x) if x == 1.5));
    assert!(matches!(f64::MAX.to_value(), Value::F64(x) if x == f64::MAX));
    assert!(matches!(f32::NAN.to_value(), Value::F32(x) if x.is_nan()));
    assert!(matches!(f32::NEG_INFINITY.to_value(), Value::F32(x) if x == f32::NEG_INFINITY));
    assert!(matches!((-0.0f64).to_value(), Value::F64(x) if x == 0.0 && x.is_sign_negative()));
    assert!(matches!('é'.to_value(), Value::Display(c) if c.to_string() == "é"));
    assert!(matches!("text".to_value(), Value::Str("text")));
    assert!(matches!(
        String::from("owned").to_value(),
        Value::Str("owned")
    ));
    assert!(matches!(Cow::Borrowed("cow").to_value(), Value::Str("cow")));
    let owned: Cow<'_, str> = Cow::Owned(String::from("cow"));
    assert!(matches!(owned.to_value(), Value::Str("cow")));
    assert!(matches!(None::<u8>.to_value(), Value::Null));
    assert!(matches!(Some(7u8).to_value(), Value::U64(7)));
    assert!(matches!(Some("x").to_value(), Value::Str("x")));
    assert!(matches!(Some(None::<bool>).to_value(), Value::Null));
    assert!(matches!(Some(Some(true)).to_value(), Value::Bool(true)));
    // References, also nested ones.
    assert!(matches!(<&i32 as ToValue>::to_value(&&7), Value::I64(7)));
    assert!(matches!((&&&"deep").to_value(), Value::Str("deep")));
    let text = String::from("borrowed");
    assert!(matches!(
        <&String as ToValue>::to_value(&&text),
        Value::Str("borrowed")
    ));
    assert!(matches!(Some(&text).to_value(), Value::Str("borrowed")));
    // A value is a value.
    assert!(matches!(Value::U64(3).to_value(), Value::U64(3)));
    assert!(matches!(
        Value::Bytes(&[1, 2]).to_value(),
        Value::Bytes(&[1, 2])
    ));
    assert!(matches!(redacted().to_value(), Value::Redacted));
    assert!(matches!(Value::Null.clone(), Value::Null));
}

#[test]
fn errors_and_secrets_as_values() {
    let error = Error::new(ErrorKind::NotFound, "app.user.missing", "no such user");
    match error.to_value() {
        Value::Error(inner) => {
            assert_eq!(inner.to_string(), "no such user");
            let same = inner.downcast_ref::<Error>().unwrap();
            assert_eq!(same.code(), "app.user.missing");
        }
        _ => panic!("an error must be Value::Error"),
    }
    assert!(matches!(Some(&error).to_value(), Value::Error(_)));

    // A secret is redacted whatever it holds, and through every wrapper.
    assert!(matches!(
        Secret::new(String::from("hunter2")).to_value(),
        Value::Redacted
    ));
    assert!(matches!(
        Secret::new(vec![1u8, 2, 3]).to_value(),
        Value::Redacted
    ));
    assert!(matches!(Secret::new([7u8; 32]).to_value(), Value::Redacted));
    let secret = Secret::new(String::from("hunter2"));
    assert!(matches!(
        <&Secret<String> as ToValue>::to_value(&&secret),
        Value::Redacted
    ));
    assert!(matches!((&&secret).to_value(), Value::Redacted));
    assert!(matches!(Some(&secret).to_value(), Value::Redacted));
    assert!(matches!(Some(secret).to_value(), Value::Redacted));
    assert_eq!(
        show(&Secret::new(String::from("hunter2")).to_value()),
        "[redacted]"
    );
}

#[test]
fn display_and_debug_wrappers() {
    let addr = std::net::Ipv4Addr::new(10, 0, 0, 1);
    let shown = display(&addr);
    assert!(matches!(shown.to_value(), Value::Display(d) if d.to_string() == "10.0.0.1"));
    let copy = shown;
    assert_eq!(show(&copy.to_value()), "10.0.0.1");
    assert_eq!(show(&shown.to_value()), "10.0.0.1");

    let list = vec![Some(1), None];
    let shown = debug(&list);
    assert!(matches!(shown.to_value(), Value::Debug(d) if format!("{d:?}") == "[Some(1), None]"));
    let copy = shown;
    assert_eq!(show(&copy.to_value()), "[Some(1), None]");
    assert_eq!(show(&Some(shown).to_value()), "[Some(1), None]");

    // Unsized things work too.
    let text: &str = "plain";
    assert_eq!(show(&display(&text).to_value()), "plain");
    assert_eq!(show(&debug(&text).to_value()), "\"plain\"");
}

#[test]
fn fields_keep_key_and_value_as_given() {
    let field = Field::new("user id", Value::Str("a b"));
    assert_eq!(field.key(), "user id");
    assert!(matches!(field.value(), Value::Str("a b")));
    let copy = field.clone();
    assert_eq!(copy.key(), "user id");
    // Nothing is cleaned here; that is the work of the sinks.
    let odd = Field::new("", Value::Null);
    assert_eq!(odd.key(), "");
    let hostile = Field::new("a\nb=\"c\"", Value::Str("\u{1b}[2J"));
    assert_eq!(hostile.key(), "a\nb=\"c\"");
    assert!(matches!(hostile.value(), Value::Str("\u{1b}[2J")));
}

// ------------------------------------------------------- record and logger

#[test]
fn a_record_carries_what_was_logged() {
    struct Check(Arc<AtomicUsize>);
    impl Sink for Check {
        fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
            let now = SystemTime::now();
            assert_eq!(record.level(), Level::Error);
            assert_eq!(record.target(), "a::b");
            assert_eq!(record.message().to_string(), "took 12 ms");
            assert_eq!(record.fields().len(), 3);
            let keys: Vec<&str> = record.fields().iter().map(Field::key).collect();
            assert_eq!(keys, ["first", "second", "first"]);
            assert!(matches!(record.fields()[0].value(), Value::U64(1)));
            assert!(matches!(record.fields()[2].value(), Value::Redacted));
            let age = now.duration_since(record.time()).unwrap_or(Duration::ZERO);
            assert!(
                age < Duration::from_secs(60),
                "the time is the time of the call"
            );
            assert!(record.time() <= now + Duration::from_secs(60));
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }
    let seen = Arc::new(AtomicUsize::new(0));
    let before = log::stats();
    Logger::new(Check(Arc::clone(&seen))).log(
        Level::Error,
        "a::b",
        &format_args!("took {} ms", 12),
        &[
            Field::new("first", 1u8.to_value()),
            Field::new("second", "x".to_value()),
            Field::new("first", redacted()),
        ],
    );
    // An assertion that failed inside the sink would have been caught
    // and counted, so check that the sink ran to its end.
    assert_eq!(seen.load(Ordering::SeqCst), 1);
    let _ = before;
}

#[test]
fn empty_parts_reach_the_sink() {
    // G44
    let (keep, logger) = keep_logger();
    let before = log::stats();
    logger.log(Level::Info, "", &"", &[]);
    logger.log(Level::Info, "", &String::new(), &[]);
    logger.log(
        Level::Info,
        "",
        &format_args!(""),
        &[Field::new("", Value::Str(""))],
    );
    assert_eq!(keep.lines(), ["INFO  ", "INFO  ", "INFO   ="]);

    struct Exact(Arc<AtomicUsize>);
    impl Sink for Exact {
        fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
            if record.target().is_empty()
                && record.message().to_string().is_empty()
                && record.fields().is_empty()
            {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
            Ok(())
        }
    }
    let seen = Arc::new(AtomicUsize::new(0));
    Logger::new(Exact(Arc::clone(&seen))).log(Level::Error, "", &"", &[]);
    assert_eq!(seen.load(Ordering::SeqCst), 1);
    let _ = before;
}

#[test]
fn a_logger_and_its_clones_share_sink_and_level() {
    let (keep, logger) = keep_logger();
    assert_eq!(logger.level(), LevelFilter::Info);
    let clone = logger.clone();
    clone.set_level(LevelFilter::Trace);
    assert_eq!(logger.level(), LevelFilter::Trace);
    logger.log(Level::Trace, "t", &"one", &[]);
    clone.log(Level::Trace, "t", &"two", &[]);
    let quiet = clone.with_level(LevelFilter::Off);
    assert_eq!(logger.level(), LevelFilter::Off);
    quiet.log(Level::Error, "t", &"three", &[]);
    assert_eq!(keep.lines(), ["TRACE t one", "TRACE t two"]);
}

#[test]
fn a_filtered_record_costs_nothing() {
    struct Loud(Arc<AtomicUsize>);
    impl fmt::Display for Loud {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.0.fetch_add(1, Ordering::SeqCst);
            f.write_str("loud")
        }
    }
    let formatted = Arc::new(AtomicUsize::new(0));
    let (keep, logger) = keep_logger();
    let logger = logger.with_level(LevelFilter::Warn);
    let loud = Loud(Arc::clone(&formatted));
    logger.log(
        Level::Info,
        "t",
        &loud,
        &[Field::new("v", display(&loud).to_value())],
    );
    assert_eq!(formatted.load(Ordering::SeqCst), 0);
    assert!(keep.lines().is_empty());
    logger.log(
        Level::Warn,
        "t",
        &loud,
        &[Field::new("v", display(&loud).to_value())],
    );
    assert_eq!(formatted.load(Ordering::SeqCst), 2);
    assert_eq!(keep.lines(), ["WARN t loud v=loud"]);
}

#[test]
fn logger_and_stats_have_the_promised_traits() {
    fn send_sync_clone<T: Send + Sync + Clone + 'static>() {}
    fn send_sync<T: Send + Sync>() {}
    send_sync_clone::<Logger>();
    send_sync_clone::<Level>();
    send_sync_clone::<LevelFilter>();
    send_sync_clone::<Stats>();
    send_sync::<log::FlushGuard>();
    send_sync::<Box<dyn Sink>>();

    let zero = Stats::default();
    assert_eq!(
        zero,
        Stats {
            reentrant_dropped: 0,
            write_errors: 0,
            sink_panics: 0
        }
    );
    let now = log::stats();
    let copy = now;
    assert_eq!(format!("{copy:?}"), format!("{now:?}"));
    assert!(format!("{zero:?}").contains("reentrant_dropped: 0"));
}

// ---------------------------------------------------- failures of a sink

#[test]
fn a_sink_that_returns_an_error_is_counted() {
    // G38
    struct Broken(Keep);
    impl Sink for Broken {
        fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
            if record.target() == "bad" {
                return Err(Error::new(
                    ErrorKind::Unavailable,
                    "test.sink.closed",
                    "the pipe is closed",
                ));
            }
            self.0.write(record)
        }
    }
    let keep = Keep::default();
    let logger = Logger::new(Broken(keep.clone()));
    let before = log::stats();
    for _ in 0..5 {
        logger.log(Level::Error, "bad", &"lost", &[]);
    }
    let after = log::stats();
    assert!(after.write_errors >= before.write_errors + 5);
    // The caller goes on and the next record is written.
    logger.log(Level::Error, "good", &"kept", &[]);
    assert_eq!(keep.lines(), ["ERROR good kept"]);
}

#[test]
fn a_sink_that_logs_is_stopped() {
    // G39
    struct Echo {
        keep: Keep,
        me: Mutex<Option<Logger>>,
        calls: AtomicUsize,
    }
    impl Sink for Echo {
        fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let me = self.me.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(me) = me {
                // Logging to itself: without the guard this would never end.
                me.log(Level::Error, "inner", &"again", &[]);
                me.flush();
            }
            // The macros are held back the same way.
            xbase::error!("from inside the sink");
            self.keep.write(record)
        }
    }
    let keep = Keep::default();
    let echo = Arc::new(Echo {
        keep: keep.clone(),
        me: Mutex::new(None),
        calls: AtomicUsize::new(0),
    });
    struct Shared(Arc<Echo>);
    impl Sink for Shared {
        fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
            self.0.write(record)
        }
    }
    let logger = Logger::new(Shared(Arc::clone(&echo)));
    *echo.me.lock().unwrap() = Some(logger.clone());
    let _scope = log::scoped(logger.clone());

    let before = log::stats();
    logger.log(Level::Info, "outer", &"once", &[]);
    let after = log::stats();
    // The inner log call, the inner flush and the macro: three drops.
    assert!(after.reentrant_dropped >= before.reentrant_dropped + 3);
    assert_eq!(echo.calls.load(Ordering::SeqCst), 1);
    assert_eq!(keep.lines(), ["INFO outer once"]);

    // The flag is cleared: the next record goes through as usual.
    logger.log(Level::Info, "outer", &"twice", &[]);
    assert_eq!(echo.calls.load(Ordering::SeqCst), 2);
    assert_eq!(keep.lines(), ["INFO outer once", "INFO outer twice"]);

    // Take the logger out of its own sink, so that nothing is leaked.
    *echo.me.lock().unwrap() = None;
}

#[test]
fn a_sink_that_panics_is_caught_and_the_next_record_arrives() {
    struct Fragile(Keep);
    impl Sink for Fragile {
        fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
            if record.target() == "boom" {
                panic!("the sink broke (this panic is part of a test)");
            }
            self.0.write(record)
        }
    }
    let keep = Keep::default();
    let logger = Logger::new(Fragile(keep.clone()));
    let before = log::stats();
    for _ in 0..3 {
        logger.log(Level::Info, "boom", &"lost", &[]);
    }
    assert!(log::stats().sink_panics >= before.sink_panics + 3);
    // The flag was cleared: this record is not counted as re-entrant.
    logger.log(Level::Info, "fine", &"kept", &[]);
    assert_eq!(keep.lines(), ["INFO fine kept"]);
}

#[test]
fn a_panic_with_an_odd_payload_is_caught() {
    struct LogsWhenDropped(Logger);
    impl Drop for LogsWhenDropped {
        fn drop(&mut self) {
            // Still inside the guard: dropped, not written.
            self.0.log(Level::Error, "payload", &"dropped", &[]);
        }
    }
    struct Odd {
        keep: Keep,
        other: Logger,
    }
    impl Sink for Odd {
        fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
            match record.target() {
                "number" => std::panic::panic_any(42u64),
                "payload" => std::panic::panic_any(LogsWhenDropped(self.other.clone())),
                _ => self.keep.write(record),
            }
        }
    }
    let keep = Keep::default();
    let (other_keep, other) = keep_logger();
    let logger = Logger::new(Odd {
        keep: keep.clone(),
        other,
    });
    let before = log::stats();
    logger.log(Level::Info, "number", &"lost", &[]);
    logger.log(Level::Info, "payload", &"lost", &[]);
    let after = log::stats();
    assert!(after.sink_panics >= before.sink_panics + 2);
    assert!(after.reentrant_dropped > before.reentrant_dropped);
    assert!(other_keep.lines().is_empty());
    logger.log(Level::Info, "fine", &"kept", &[]);
    assert_eq!(keep.lines(), ["INFO fine kept"]);
}

#[test]
fn a_message_that_panics_drops_only_its_record() {
    // G24
    struct Bad;
    impl fmt::Display for Bad {
        fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
            panic!("the message broke (this panic is part of a test)");
        }
    }
    let (keep, logger) = keep_logger();
    let before = log::stats();
    // As the message.
    logger.log(Level::Info, "t", &Bad, &[]);
    // As a field value.
    logger.log(
        Level::Info,
        "t",
        &"m",
        &[Field::new("v", display(&Bad).to_value())],
    );
    assert!(log::stats().sink_panics >= before.sink_panics + 2);
    assert!(keep.lines().is_empty());
    // The caller goes on; the next record is written normally.
    logger.log(Level::Info, "t", &"after", &[Field::new("n", 1.to_value())]);
    assert_eq!(keep.lines(), ["INFO t after n=1"]);
}

#[test]
fn a_message_that_logs_loses_only_the_inner_record() {
    // G25
    struct Chatty(Logger);
    impl fmt::Display for Chatty {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.0.log(Level::Error, "inner", &"from Display", &[]);
            xbase::error!("from Display, by macro");
            f.write_str("outer text")
        }
    }
    let (keep, logger) = keep_logger();
    let _scope = log::scoped(logger.clone());
    let chatty = Chatty(logger.clone());
    let before = log::stats();
    logger.log(Level::Info, "t", &chatty, &[]);
    assert!(log::stats().reentrant_dropped >= before.reentrant_dropped + 2);
    assert_eq!(keep.lines(), ["INFO t outer text"]);

    // The same through a macro and as a field value.
    let before = log::stats();
    xbase::info!(target: "t", "m", v = display(&chatty));
    assert!(log::stats().reentrant_dropped >= before.reentrant_dropped + 2);
    assert_eq!(keep.lines(), ["INFO t outer text", "INFO t m v=outer text"]);
}

#[test]
fn a_flush_that_fails_is_swallowed_and_counted() {
    // G41: the part that needs no program-wide logger.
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
                "error" => Err(Error::new(
                    ErrorKind::Unavailable,
                    "test.sink.flush",
                    "cannot flush",
                )),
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

    make("fine").flush();
    assert_eq!(flushes.load(Ordering::SeqCst), 1);

    let before = log::stats();
    make("error").flush();
    assert!(log::stats().write_errors > before.write_errors);

    let before = log::stats();
    let fragile = make("panic");
    fragile.flush();
    assert!(log::stats().sink_panics > before.sink_panics);
    // And it can be asked again; nothing is stuck.
    fragile.flush();
    assert_eq!(flushes.load(Ordering::SeqCst), 4);

    // A flush is asked for whatever the level is.
    make("fine").with_level(LevelFilter::Off).flush();
    assert_eq!(flushes.load(Ordering::SeqCst), 5);

    // The default `flush` of the trait does nothing and succeeds.
    let (_, plain) = keep_logger();
    let before = log::stats().write_errors;
    plain.flush();
    let _ = before;
    assert!(Keep::default().flush().is_ok());
}

#[test]
fn a_sink_that_fails_when_dropped_does_not_reach_the_caller() {
    // G59
    struct Bomb(Arc<AtomicUsize>);
    impl Drop for Bomb {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
            panic!("the sink broke when dropped (this panic is part of a test)");
        }
    }
    impl Sink for Bomb {
        fn write(&self, _: &Record<'_>) -> xbase::Result<()> {
            Ok(())
        }
    }
    let dropped = Arc::new(AtomicUsize::new(0));
    let before = log::stats();
    {
        // The scope holds the only handle; ending it drops the sink.
        let _scope = log::scoped(Logger::new(Bomb(Arc::clone(&dropped))));
        xbase::error!("fine");
    }
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
    assert!(log::stats().sink_panics > before.sink_panics);
}

#[test]
fn many_threads_share_one_logger() {
    let (keep, logger) = keep_logger();
    let threads: Vec<_> = (0..8)
        .map(|n| {
            let logger = logger.clone();
            std::thread::spawn(move || {
                for i in 0..500 {
                    logger.log(
                        Level::Info,
                        "t",
                        &"m",
                        &[
                            Field::new("thread", n.to_value()),
                            Field::new("i", i.to_value()),
                        ],
                    );
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    let lines = keep.lines();
    assert_eq!(lines.len(), 4_000);
    let unique: HashSet<&String> = lines.iter().collect();
    assert_eq!(unique.len(), 4_000);
    assert!(
        lines
            .iter()
            .all(|line| line.starts_with("INFO t m thread="))
    );
}

// ---------------------------------------------------------- scoped logger

#[test]
fn a_scope_gets_the_records_of_its_thread() {
    // G7: the thread's side. The program-wide side is in log_global.rs.
    let (keep, logger) = keep_logger();
    {
        let _scope = log::scoped(logger);
        xbase::info!(target: "t", "inside");
        xbase::debug!(target: "t", "below the level of the logger");

        // Another thread has no scope: its records do not come here.
        std::thread::spawn(|| xbase::error!(target: "t", "from another thread"))
            .join()
            .unwrap();
    }
    xbase::info!(target: "t", "after the scope");
    assert_eq!(keep.lines(), ["INFO t inside"]);
}

#[test]
fn scopes_nest_and_restore_in_order() {
    // G7
    let (a, logger_a) = keep_logger();
    let (b, logger_b) = keep_logger();
    let (c, logger_c) = keep_logger();
    let guard_a = log::scoped(logger_a);
    xbase::info!(target: "t", "1");
    let guard_b = log::scoped(logger_b);
    xbase::info!(target: "t", "2");
    let guard_c = log::scoped(logger_c);
    xbase::info!(target: "t", "3");
    drop(guard_c);
    xbase::info!(target: "t", "4");
    drop(guard_b);
    xbase::info!(target: "t", "5");
    drop(guard_a);
    xbase::info!(target: "t", "6");
    assert_eq!(a.lines(), ["INFO t 1", "INFO t 5"]);
    assert_eq!(b.lines(), ["INFO t 2", "INFO t 4"]);
    assert_eq!(c.lines(), ["INFO t 3"]);
}

#[test]
fn scope_guards_dropped_out_of_order() {
    // G7
    let (a, logger_a) = keep_logger();
    let (b, logger_b) = keep_logger();
    let (c, logger_c) = keep_logger();
    let guard_a = log::scoped(logger_a);
    let guard_b = log::scoped(logger_b);
    let guard_c = log::scoped(logger_c);
    xbase::info!(target: "t", "1");

    // The middle one goes first: the newest stays in use.
    drop(guard_b);
    xbase::info!(target: "t", "2");
    // The oldest goes next: still the newest.
    drop(guard_a);
    xbase::info!(target: "t", "3");
    // A new scope on top of what is left.
    let (d, logger_d) = keep_logger();
    let guard_d = log::scoped(logger_d);
    xbase::info!(target: "t", "4");
    // The older of the two goes: the newer stays in use.
    drop(guard_c);
    xbase::info!(target: "t", "5");
    drop(guard_d);
    xbase::info!(target: "t", "6: nobody");

    assert!(a.lines().is_empty());
    assert!(b.lines().is_empty());
    assert_eq!(c.lines(), ["INFO t 1", "INFO t 2", "INFO t 3"]);
    assert_eq!(d.lines(), ["INFO t 4", "INFO t 5"]);

    // The newest goes first while an older one stays: back to the older.
    let (e, logger_e) = keep_logger();
    let (f, logger_f) = keep_logger();
    let guard_e = log::scoped(logger_e);
    let guard_f = log::scoped(logger_f);
    drop(guard_f);
    xbase::info!(target: "t", "7");
    drop(guard_e);
    assert_eq!(e.lines(), ["INFO t 7"]);
    assert!(f.lines().is_empty());
}

#[test]
fn the_same_logger_in_two_scopes() {
    let (keep, logger) = keep_logger();
    let outer = log::scoped(logger.clone());
    let inner = log::scoped(logger.clone());
    xbase::info!(target: "t", "1");
    drop(outer);
    xbase::info!(target: "t", "2");
    drop(inner);
    xbase::info!(target: "t", "3");
    assert_eq!(keep.lines(), ["INFO t 1", "INFO t 2"]);
}

#[test]
fn a_scope_ends_when_its_thread_unwinds() {
    let (outer, outer_logger) = keep_logger();
    let (inner, inner_logger) = keep_logger();
    let _scope = log::scoped(outer_logger);
    // A `Logger` is not `UnwindSafe`, so the test has to say it is.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _inner = log::scoped(inner_logger);
        xbase::info!(target: "t", "before");
        panic!("unwinding through a scope (this panic is part of a test)");
    }));
    assert!(result.is_err());
    xbase::info!(target: "t", "after");
    assert_eq!(inner.lines(), ["INFO t before"]);
    assert_eq!(outer.lines(), ["INFO t after"]);
}

#[test]
fn a_scoped_logger_has_its_own_level() {
    let (keep, logger) = keep_logger();
    let _scope = log::scoped(logger.clone().with_level(LevelFilter::Trace));
    xbase::trace!(target: "t", "1");
    logger.set_level(LevelFilter::Error);
    xbase::warn!(target: "t", "2");
    xbase::error!(target: "t", "3");
    logger.set_level(LevelFilter::Off);
    xbase::error!(target: "t", "4");
    assert_eq!(keep.lines(), ["TRACE t 1", "ERROR t 3"]);
}

#[test]
fn a_scope_inside_a_sink_and_a_sink_inside_a_scope() {
    // A sink may open a scope of its own; it ends with the call.
    struct Scoping(Keep);
    impl Sink for Scoping {
        fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
            let (_, other) = keep_logger();
            let _inner = log::scoped(other);
            self.0.write(record)
        }
    }
    let keep = Keep::default();
    let _scope = log::scoped(Logger::new(Scoping(keep.clone())));
    xbase::info!(target: "t", "1");
    xbase::info!(target: "t", "2");
    assert_eq!(keep.lines(), ["INFO t 1", "INFO t 2"]);
}

#[test]
fn every_thread_has_its_own_scopes() {
    let threads: Vec<_> = (0..8u32)
        .map(|n| {
            std::thread::spawn(move || {
                let (keep, logger) = keep_logger();
                let _scope = log::scoped(logger);
                for i in 0..300u32 {
                    if i % 50 == 0 {
                        let (nested, nested_logger) = keep_logger();
                        let _nested = log::scoped(nested_logger);
                        xbase::info!(target: "t", "nested", thread = n);
                        assert_eq!(nested.lines().len(), 1);
                    }
                    xbase::info!(target: "t", "m", thread = n, i = i);
                }
                let lines = keep.lines();
                assert_eq!(lines.len(), 300);
                let mine = format!("INFO t m thread={n} i=");
                assert!(lines.iter().all(|line| line.starts_with(&mine)));
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
}

#[test]
fn a_leaked_scope_guard_does_no_harm() {
    // G60
    let (keep, logger) = keep_logger();
    std::thread::spawn(move || {
        std::mem::forget(log::scoped(logger));
        xbase::info!(target: "t", "still scoped");
    })
    .join()
    .unwrap();
    assert_eq!(keep.lines(), ["INFO t still scoped"]);
}
