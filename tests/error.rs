// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Tests of `xbase::Error` and the `error` module: catalogue 7.1 of the
//! proposal (E1 to E24, except E23, which is `tests/error_codes.rs`).

mod common;

use std::error::Error as StdError;
use std::fmt;
use std::io;

use common::{Rng, first_unsafe_char};
use xbase::error::{echo, is_valid_code};
use xbase::{Attr, Context, Error, ErrorKind, Report, Result};

/// A valid code of exactly 64 bytes.
const CODE_64: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// A code of 65 bytes: one too long.
const CODE_65: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn plain(message: &'static str) -> Error {
    Error::new(ErrorKind::Other, "test.plain", message)
}

/// An error with `depth` causes under it; the last one is an `io::Error`.
fn nested(depth: usize) -> Error {
    assert!(depth >= 1);
    let mut error = plain("level 1").with_source(io::Error::other("the root"));
    for level in 2..=depth {
        error = Error::new(ErrorKind::Other, "test.nested", format!("level {level}"))
            .with_source(error);
    }
    error
}

/// A foreign error whose cause is itself, for ever.
#[derive(Debug)]
struct Loop;

impl fmt::Display for Loop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("round and round")
    }
}

impl StdError for Loop {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(self)
    }
}

#[test]
fn a_static_message_is_kept_as_it_is() {
    // E1
    const MESSAGE: &str = "the JSON value is nested too deep";
    let error = Error::new(ErrorKind::LimitExceeded, "xdata.json.depth", MESSAGE);
    assert_eq!(error.message(), MESSAGE);
    // The very same bytes: nothing was copied.
    assert_eq!(error.message().as_ptr(), MESSAGE.as_ptr());
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert_eq!(error.code(), "xdata.json.depth");
    assert!(error.is(ErrorKind::LimitExceeded));
    assert!(!error.is(ErrorKind::Other));
    assert!(error.has_code("xdata.json.depth"));
    assert!(!error.has_code("xdata.json"));

    let owned = Error::new(ErrorKind::Other, "a.b", String::from("made at run time"));
    assert_eq!(owned.message(), "made at run time");
}

#[test]
fn the_short_constructors_set_the_kind() {
    // E1
    assert_eq!(
        Error::invalid_input("a.b", "m").kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(
        Error::invalid_argument("a.b", "m").kind(),
        ErrorKind::InvalidArgument
    );
    assert_eq!(
        Error::out_of_range("a.b", "m").kind(),
        ErrorKind::OutOfRange
    );
    assert_eq!(
        Error::unsupported("a.b", "m").kind(),
        ErrorKind::Unsupported
    );
    assert_eq!(Error::internal("a.b", "m").kind(), ErrorKind::Internal);
    for error in [
        Error::invalid_input("a.b", "m"),
        Error::invalid_argument("a.b", "m"),
        Error::out_of_range("a.b", "m"),
        Error::unsupported("a.b", "m"),
        Error::internal("a.b", "m"),
    ] {
        assert_eq!(error.code(), "a.b");
        assert_eq!(error.message(), "m");
    }
}

#[test]
fn an_empty_message_is_allowed() {
    // E2
    let error = plain("");
    assert_eq!(error.message(), "");
    assert_eq!(error.to_string(), "");
    assert_eq!(format!("{error:?}"), "[test.plain, other]");

    let error = plain("").context("inner").context("outer");
    assert_eq!(error.to_string(), "outer: inner");
    assert_eq!(format!("{error:?}"), "outer: inner [test.plain, other]");
}

#[test]
fn valid_and_invalid_codes() {
    // E3
    assert!(is_valid_code("xbase.hex.odd_length"));
    let good = Error::new(ErrorKind::InvalidInput, "xbase.hex.odd_length", "m");
    assert_eq!(good.code(), "xbase.hex.odd_length");
    assert_eq!(good.attr("bad_code"), None);
    for code in ["a.b", "a.b.c.d.e", "a1.b_2", "x.y9", "lib.area_name.x0_"] {
        assert!(is_valid_code(code), "{code}");
        assert_eq!(Error::new(ErrorKind::Other, code, "m").code(), code);
    }

    // (the bad code, what the attribute `bad_code` must hold)
    let bad: &[(&'static str, &str)] = &[
        ("", ""),
        ("x", "x"),
        ("X.y", "X.y"),
        ("x..y", "x..y"),
        (".x.y", ".x.y"),
        ("x.y.", "x.y."),
        ("x.1y", "x.1y"),
        ("x.y z", "x.y z"),
        ("x.y\n", "x.y\\n"),
        ("x.é", "x.é"),
        ("x._y", "x._y"),
        ("x.y-z", "x.y-z"),
        ("x.Y", "x.Y"),
        (" x.y", " x.y"),
        ("x.y\u{202e}", "x.y\\u{202e}"),
        ("x.\u{1b}[31m", "x.\\u{1b}[31m"),
        ("a\\b.c", "a\\\\b.c"),
        (CODE_65, &CODE_65[..64]),
    ];
    for &(code, kept) in bad {
        assert!(!is_valid_code(code), "{code:?}");
        let error = Error::new(ErrorKind::Timeout, code, "the message");
        assert_eq!(error.code(), "xbase.error.bad_code", "{code:?}");
        // The kind and the message are the ones that were given.
        assert_eq!(error.kind(), ErrorKind::Timeout);
        assert_eq!(error.message(), "the message");
        assert_eq!(
            error.attr("bad_code"),
            Some(&Attr::from(kept.to_string())),
            "{code:?}"
        );
        assert_eq!(first_unsafe_char(&format!("{error:?}")), None);
    }
}

#[test]
fn a_long_bad_code_is_cut_on_a_character_border() {
    // E3
    // 63 ASCII bytes, then a two-byte character: the cut at 64 bytes
    // would split it, so only 63 bytes are kept.
    let code: &'static str = Box::leak(format!("{}é.tail", "a".repeat(63)).into_boxed_str());
    let error = Error::new(ErrorKind::Other, code, "m");
    assert_eq!(error.code(), "xbase.error.bad_code");
    assert_eq!(error.attr("bad_code"), Some(&Attr::from("a".repeat(63))));

    // A huge bad code costs 64 bytes, not its own size.
    let huge: &'static str = Box::leak("Z".repeat(1 << 20).into_boxed_str());
    let error = Error::new(ErrorKind::Other, huge, "m");
    assert_eq!(error.attr("bad_code"), Some(&Attr::from("Z".repeat(64))));
    assert!(format!("{error:?}").len() < 200);
}

#[test]
fn a_code_of_64_bytes_is_valid() {
    // E4
    assert_eq!(CODE_64.len(), 64);
    assert_eq!(CODE_65.len(), 65);
    assert!(is_valid_code(CODE_64));
    assert!(!is_valid_code(CODE_65));
    let error = Error::new(ErrorKind::Other, CODE_64, "m");
    assert_eq!(error.code(), CODE_64);
    assert_eq!(error.attr("bad_code"), None);
}

#[test]
fn context_frames_are_capped_at_32() {
    // E5
    let mut error = plain("the message");
    for n in 1..=32 {
        error = error.context(format!("c{n}"));
    }
    let frames: Vec<&str> = error.contexts().collect();
    assert_eq!(frames.len(), 32);
    assert_eq!(frames[0], "c32");
    assert_eq!(frames[31], "c1");
    let text = error.to_string();
    assert!(text.starts_with("c32: c31: c30: "), "{text}");
    assert!(text.ends_with(": c2: c1: the message"), "{text}");
    assert!(!text.contains("more"));

    // The 33rd frame is dropped and counted.
    let error = error.context("c33");
    assert_eq!(error.contexts().count(), 32);
    assert_eq!(error.contexts().next(), Some("c32"));
    let text = error.to_string();
    assert!(text.starts_with("c32: c31: "), "{text}");
    assert!(text.ends_with(": c1: the message (1 more)"), "{text}");

    // A loop that adds a frame each round cannot grow the error.
    let mut error = error;
    for _ in 33..1_000 {
        error = error.context("again");
    }
    assert_eq!(error.contexts().count(), 32);
    let text = error.to_string();
    assert!(text.ends_with(": c1: the message (968 more)"), "{text}");
    assert!(!text.contains("again"));
    assert!(format!("{error:?}").contains("the message (968 more) [test.plain, other]"));
}

#[test]
fn attributes_are_capped_at_16() {
    // E6
    const KEYS: [&str; 17] = [
        "k0", "k1", "k2", "k3", "k4", "k5", "k6", "k7", "k8", "k9", "k10", "k11", "k12", "k13",
        "k14", "k15", "k16",
    ];
    let mut error = plain("m");
    for (n, key) in KEYS.iter().take(16).enumerate() {
        error = error.with_attr(key, n);
    }
    assert_eq!(error.attrs().count(), 16);
    for (n, key) in KEYS.iter().take(16).enumerate() {
        assert_eq!(error.attr(key), Some(&Attr::U64(n as u64)));
    }

    // A 17th key is dropped.
    let error = error.with_attr(KEYS[16], 16u8);
    assert_eq!(error.attrs().count(), 16);
    assert_eq!(error.attr("k16"), None);

    // Setting a key again replaces the value, also at the cap, and keeps
    // the place of the key.
    let error = error.with_attr("k3", "new").with_attr("k3", -3i64);
    assert_eq!(error.attrs().count(), 16);
    assert_eq!(error.attr("k3"), Some(&Attr::I64(-3)));
    let keys: Vec<&str> = error.attrs().map(|(key, _)| key).collect();
    assert_eq!(keys, &KEYS[..16]);

    let twice = plain("m").with_attr("a", 1u8).with_attr("a", 2u8);
    assert_eq!(twice.attrs().count(), 1);
    assert_eq!(twice.attr("a"), Some(&Attr::U64(2)));
}

#[test]
fn attribute_values_convert_from_plain_types() {
    // E6
    let error = plain("m")
        .with_attr("u8", 1u8)
        .with_attr("u16", 2u16)
        .with_attr("u32", 3u32)
        .with_attr("u64", u64::MAX)
        .with_attr("usize", usize::MAX)
        .with_attr("i8", -1i8)
        .with_attr("i16", -2i16)
        .with_attr("i32", -3i32)
        .with_attr("i64", i64::MIN)
        .with_attr("isize", isize::MIN)
        .with_attr("bool", true)
        .with_attr("str", "text")
        .with_attr("string", String::from("owned"));
    assert_eq!(error.attr("u8"), Some(&Attr::U64(1)));
    assert_eq!(error.attr("u16"), Some(&Attr::U64(2)));
    assert_eq!(error.attr("u32"), Some(&Attr::U64(3)));
    assert_eq!(error.attr("u64"), Some(&Attr::U64(u64::MAX)));
    assert_eq!(error.attr("usize"), Some(&Attr::U64(usize::MAX as u64)));
    assert_eq!(error.attr("i8"), Some(&Attr::I64(-1)));
    assert_eq!(error.attr("i16"), Some(&Attr::I64(-2)));
    assert_eq!(error.attr("i32"), Some(&Attr::I64(-3)));
    assert_eq!(error.attr("i64"), Some(&Attr::I64(i64::MIN)));
    assert_eq!(error.attr("isize"), Some(&Attr::I64(isize::MIN as i64)));
    assert_eq!(error.attr("bool"), Some(&Attr::Bool(true)));
    assert_eq!(error.attr("str"), Some(&Attr::Str("text".into())));
    assert_eq!(error.attr("string"), Some(&Attr::Str("owned".into())));
    assert_eq!(error.attr(""), None);
}

#[test]
fn position_is_the_unsigned_attribute() {
    // E7
    assert_eq!(
        plain("m").with_attr("position", 17usize).position(),
        Some(17)
    );
    assert_eq!(plain("m").with_attr("position", 0u8).position(), Some(0));
    assert_eq!(
        plain("m").with_attr("position", u64::MAX).position(),
        Some(u64::MAX)
    );
    assert_eq!(plain("m").with_attr("position", "five").position(), None);
    assert_eq!(plain("m").with_attr("position", 5i32).position(), None);
    assert_eq!(plain("m").with_attr("position", true).position(), None);
    assert_eq!(plain("m").with_attr("pos", 5u8).position(), None);
    assert_eq!(plain("m").position(), None);
}

#[test]
fn a_second_source_replaces_the_first() {
    // E8
    let error = plain("m")
        .with_source(io::Error::other("first"))
        .with_source(fmt::Error);
    let source = error.source().unwrap();
    assert!(source.is::<fmt::Error>());
    assert_eq!(error.chain().count(), 2);
    assert!(error.find_source::<io::Error>().is_none());
    assert!(plain("m").source().is_none());
}

#[test]
fn a_chain_of_five_causes() {
    // E9
    let error = nested(5);
    let texts: Vec<String> = error.chain().map(|e| e.to_string()).collect();
    assert_eq!(
        texts,
        [
            "level 5", "level 4", "level 3", "level 2", "level 1", "the root"
        ]
    );
    assert_eq!(error.root_cause().to_string(), "the root");
    assert!(error.root_cause().is::<io::Error>());

    // With no cause, the error is its own root.
    let alone = plain("alone");
    assert_eq!(alone.chain().count(), 1);
    assert_eq!(alone.root_cause().to_string(), "alone");
    assert!(alone.root_cause().is::<Error>());
}

#[test]
fn a_cause_loop_stops_after_32_steps() {
    // E10
    let error = plain("the top").with_source(Loop);
    // The error itself and 32 causes.
    assert_eq!(error.chain().count(), 33);
    assert_eq!(error.root_cause().to_string(), "round and round");
    assert!(error.find_source::<io::Error>().is_none());

    let report = error.report().to_string();
    assert_eq!(report.matches("caused by: round and round").count(), 32);
    assert_eq!(report.lines().count(), 33);
    assert_eq!(format!("{error:?}"), report);
    // Display never walks the chain.
    assert_eq!(error.to_string(), "the top");
}

#[test]
fn find_source_looks_32_causes_deep() {
    // E11
    for depth in [1, 2, 5, 31, 32] {
        let error = nested(depth);
        let found = error.find_source::<io::Error>();
        assert_eq!(
            found.map(|e| e.to_string()),
            Some("the root".to_string()),
            "depth {depth}"
        );
    }
    // One step past the cap is not reached.
    assert!(nested(33).find_source::<io::Error>().is_none());
    assert_eq!(nested(33).chain().count(), 33);
    assert_eq!(nested(40).chain().count(), 33);

    // Absent types, and the error itself, are not found.
    assert!(nested(3).find_source::<fmt::Error>().is_none());
    assert!(plain("m").find_source::<Error>().is_none());
    // A cause that is an xbase error is found.
    let outer = nested(3);
    let inner = outer.find_source::<Error>().unwrap();
    assert_eq!(inner.message(), "level 2");
}

#[test]
fn unsafe_characters_are_escaped_when_printed() {
    // E12
    const RAW: &str = "a\nb\rc\u{1b}[31md\u{202e}e\u{2028}f\0g\"h";
    const ESCAPED: &str = "a\\nb\\rc\\u{1b}[31md\\u{202e}e\\u{2028}f\\u{0}g\"h";

    let error = Error::new(ErrorKind::Other, "test.raw", RAW)
        .context(RAW)
        .with_attr("note", RAW)
        .with_source(io::Error::other(RAW));

    // The stored text is not changed.
    assert_eq!(error.message(), RAW);
    assert_eq!(error.contexts().next(), Some(RAW));
    assert_eq!(error.attr("note"), Some(&Attr::from(RAW)));

    let display = error.to_string();
    assert_eq!(display, format!("{ESCAPED}: {ESCAPED}"));
    assert_eq!(first_unsafe_char(&display), None);
    assert_eq!(display.lines().count(), 1);

    let debug = format!("{error:?}");
    // One line for the error, one for the cause; nothing else breaks a line.
    assert_eq!(debug.lines().count(), 2);
    assert_eq!(first_unsafe_char(&debug.replace('\n', "")), None);
    // The text holds a `[`, which belongs to the form of a report line,
    // so it is put in quotes there, and its own quote is escaped
    // (finding B6 of the wave 1 review).
    let quoted = format!("\"{}\"", ESCAPED.replace('"', "\\\""));
    assert!(
        debug.starts_with(&format!(
            "\"{0}: {0}\" [test.raw, other] note=",
            &quoted[1..quoted.len() - 1]
        )),
        "{debug}"
    );
    assert!(
        debug.ends_with(&format!("\ncaused by: {quoted}")),
        "{debug}"
    );
    // Inside an attribute value the quote is escaped too.
    assert!(
        debug.contains(&format!("note=\"{}\"", ESCAPED.replace('"', "\\\""))),
        "{debug}"
    );
    assert_eq!(format!("{error:#?}"), debug);
    assert_eq!(error.report().to_string(), debug);

    // A backslash is doubled, so the escapes cannot be faked.
    assert_eq!(plain("a\\nb").to_string(), "a\\\\nb");
}

#[test]
fn every_hostile_character_is_escaped() {
    // E12
    for &c in common::HOSTILE_CHARS {
        let text = format!("x{c}y");
        let error = Error::new(ErrorKind::Other, "test.raw", text.clone())
            .context(text.clone())
            .with_attr("k", text.clone())
            .with_source(io::Error::other(text.clone()));
        let cp = u32::from(c);
        assert_eq!(first_unsafe_char(&error.to_string()), None, "U+{cp:04X}");
        let debug = format!("{error:?}");
        assert_eq!(debug.matches('\n').count(), 1, "U+{cp:04X}");
        assert_eq!(
            first_unsafe_char(&debug.replace('\n', "")),
            None,
            "U+{cp:04X}"
        );
        assert_eq!(first_unsafe_char(&echo(&text)), None, "U+{cp:04X}");
        assert_eq!(error.message(), text);
    }
}

#[test]
fn random_text_prints_as_one_safe_line() {
    // E12 (property 10 of proposal 8.4)
    let mut rng = Rng::new(common::DEFAULT_SEED);
    for case in 0..common::DEFAULT_CASES {
        let mut error = Error::new(ErrorKind::Other, "test.random", rng.string(40));
        for _ in 0..rng.range(0, 4) {
            error = error.context(rng.string(20));
        }
        if rng.bool() {
            error = error.with_attr("text", rng.string(20));
        }
        if rng.bool() {
            error = error.with_source(io::Error::other(rng.string(20)));
        }
        let display = error.to_string();
        assert_eq!(
            first_unsafe_char(&display),
            None,
            "case {case}: {display:?}"
        );
        let debug = format!("{error:?}");
        let lines: Vec<&str> = debug.split('\n').collect();
        assert_eq!(lines.len(), error.chain().count(), "case {case}");
        for line in lines {
            assert_eq!(first_unsafe_char(line), None, "case {case}: {line:?}");
        }
    }
}

#[test]
fn the_debug_form() {
    // E13
    let error = Error::invalid_input("xbase.base64.invalid_char", "invalid base64 character")
        .with_attr("position", 5usize)
        .context("decoding the key");
    assert_eq!(
        format!("{error:?}"),
        "decoding the key: invalid base64 character [xbase.base64.invalid_char, invalid_input] position=5"
    );
    assert_eq!(format!("{error:#?}"), format!("{error:?}"));
    assert_eq!(
        error.to_string(),
        "decoding the key: invalid base64 character"
    );

    // Attributes of each type, in the order they were set.
    let error = plain("m")
        .with_attr("needed", 8u8)
        .with_attr("delta", -2i8)
        .with_attr("strict", false)
        .with_attr("field", "user name");
    assert_eq!(
        format!("{error:?}"),
        "m [test.plain, other] needed=8 delta=-2 strict=false field=\"user name\""
    );

    // One `caused by:` line per cause. A cause that is an xbase error
    // shows its code, kind and attributes as well.
    let low = io::Error::new(io::ErrorKind::NotFound, "no such file");
    let middle = Error::from(low).context("reading the key file");
    let top = Error::internal("app.start.failed", "cannot start")
        .with_source(middle)
        .context("starting the server");
    assert_eq!(
        format!("{top:?}"),
        "starting the server: cannot start [app.start.failed, internal]\n\
         caused by: reading the key file: no such file [std.io, not_found]"
    );
    // The std error is still the cause; the report does not print its
    // text a second time (finding B13 of the wave 1 review).
    assert_eq!(top.chain().count(), 3);
    assert_eq!(top.root_cause().to_string(), "no such file");
    assert_eq!(top.to_string(), "starting the server: cannot start");

    // `Report` prints the same text with `{}` and with `{:?}`.
    let report: Report<'_> = top.report();
    assert_eq!(report.to_string(), format!("{top:?}"));
    assert_eq!(format!("{report:?}"), format!("{top:?}"));
    assert!(!report.to_string().ends_with('\n'));
}

#[test]
fn a_failed_main_prints_the_report() {
    // E13
    fn run() -> Result<()> {
        Err(Error::invalid_input("app.args.bad", "bad argument").context("reading the arguments"))
    }
    let shown = format!("{:?}", run().unwrap_err());
    assert_eq!(
        shown,
        "reading the arguments: bad argument [app.args.bad, invalid_input]"
    );
}

#[test]
fn a_clone_is_equal_in_every_part() {
    // E14
    let error = Error::new(ErrorKind::Exhausted, "test.clone", "the message")
        .context("inner")
        .context("outer")
        .with_attr("position", 3u8)
        .with_attr("name", "x")
        .with_source(io::Error::other("the cause"));
    let copy = error.clone();
    assert_eq!(copy.kind(), error.kind());
    assert_eq!(copy.code(), error.code());
    assert_eq!(copy.message(), error.message());
    assert_eq!(
        copy.contexts().collect::<Vec<_>>(),
        error.contexts().collect::<Vec<_>>()
    );
    assert_eq!(
        copy.attrs().collect::<Vec<_>>(),
        error.attrs().collect::<Vec<_>>()
    );
    assert_eq!(copy.to_string(), error.to_string());
    assert_eq!(format!("{copy:?}"), format!("{error:?}"));

    // The cause is shared, not copied: both point at the same value.
    let a = error.source().unwrap() as *const dyn StdError as *const u8;
    let b = copy.source().unwrap() as *const dyn StdError as *const u8;
    assert_eq!(a, b);

    // Changing the copy leaves the original alone.
    let changed = copy.context("more").with_attr("position", 9u8);
    assert_eq!(error.contexts().count(), 2);
    assert_eq!(error.position(), Some(3));
    assert_eq!(changed.contexts().count(), 3);
    assert_eq!(changed.position(), Some(9));
    drop(error);
    assert_eq!(changed.source().unwrap().to_string(), "the cause");
}

#[test]
fn the_types_are_send_and_sync() {
    // E15
    fn send_sync<T: Send + Sync>() {}
    fn send_sync_static<T: Send + Sync + 'static>() {}
    fn is_clone<T: Clone>() {}
    send_sync_static::<Error>();
    send_sync_static::<ErrorKind>();
    send_sync_static::<Attr>();
    send_sync::<Report<'_>>();
    send_sync_static::<Result<u8>>();
    is_clone::<Error>();

    // An error can cross a thread border and come back.
    let error = plain("made here").with_source(io::Error::other("the cause"));
    let back = std::thread::spawn(move || error.context("seen there"))
        .join()
        .unwrap();
    assert_eq!(back.to_string(), "seen there: made here");
}

#[test]
fn an_error_is_one_pointer_wide() {
    // E16
    assert_eq!(size_of::<Error>(), size_of::<usize>());
    assert_eq!(size_of::<Result<()>>(), size_of::<usize>());
    assert_eq!(size_of::<Option<Error>>(), size_of::<usize>());
    assert!(size_of::<Result<u64>>() <= 2 * size_of::<u64>());
}

#[test]
fn io_errors_map_by_their_kind() {
    // E17
    let table = [
        (io::ErrorKind::NotFound, ErrorKind::NotFound),
        (io::ErrorKind::PermissionDenied, ErrorKind::PermissionDenied),
        (io::ErrorKind::AlreadyExists, ErrorKind::AlreadyExists),
        (io::ErrorKind::TimedOut, ErrorKind::Timeout),
        (io::ErrorKind::OutOfMemory, ErrorKind::OutOfMemory),
        (io::ErrorKind::Unsupported, ErrorKind::Unsupported),
        (io::ErrorKind::InvalidInput, ErrorKind::InvalidArgument),
        (io::ErrorKind::InvalidData, ErrorKind::InvalidInput),
        (io::ErrorKind::Interrupted, ErrorKind::Io),
        (io::ErrorKind::UnexpectedEof, ErrorKind::Io),
        (io::ErrorKind::BrokenPipe, ErrorKind::Io),
        (io::ErrorKind::ConnectionRefused, ErrorKind::Io),
        (io::ErrorKind::WouldBlock, ErrorKind::Io),
        (io::ErrorKind::WriteZero, ErrorKind::Io),
        (io::ErrorKind::Other, ErrorKind::Io),
    ];
    for (from, to) in table {
        let error = Error::from(io::Error::new(from, "the text"));
        assert_eq!(error.kind(), to, "{from:?}");
        assert_eq!(error.code(), "std.io");
        assert_eq!(error.message(), "the text");
        let source = error.source().unwrap();
        let inner = source.downcast_ref::<io::Error>().unwrap();
        assert_eq!(inner.kind(), from);
        assert_eq!(error.find_source::<io::Error>().unwrap().kind(), from);
    }

    // A real one, from the operating system.
    let real = std::fs::read("/this/path/does/not/exist/xbase").unwrap_err();
    let error = Error::from(real);
    assert_eq!(error.kind(), ErrorKind::NotFound);
    assert_eq!(error.code(), "std.io");
}

#[test]
fn a_from_utf8_error_drops_the_bytes() {
    // E18
    let mut bytes = b"SECRET-KEY-MATERIAL-".to_vec();
    bytes.push(0xFF);
    bytes.extend_from_slice(b"-MORE-SECRET");
    let from_utf8 = String::from_utf8(bytes).unwrap_err();
    let position = from_utf8.utf8_error().valid_up_to();
    let error = Error::from(from_utf8);

    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert_eq!(error.code(), "std.utf8");
    // The cause is the small `Utf8Error`, not the error that owns the bytes.
    assert!(error.find_source::<std::string::FromUtf8Error>().is_none());
    let cause = error.find_source::<std::str::Utf8Error>().unwrap();
    assert_eq!(cause.valid_up_to(), position);

    let mut shown = vec![error.to_string(), format!("{error:?}")];
    shown.push(error.message().to_string());
    for item in error.chain() {
        shown.push(item.to_string());
        shown.push(format!("{item:?}"));
    }
    for (key, value) in error.attrs() {
        shown.push(format!("{key} {value:?}"));
    }
    for text in shown {
        assert!(!text.contains("SECRET"), "{text}");
        assert!(!text.contains("KEY"), "{text}");
    }
}

#[test]
fn the_question_mark_converts_std_errors() {
    // E19
    fn io_error() -> Result<()> {
        Err(io::Error::new(io::ErrorKind::PermissionDenied, "no"))?;
        Ok(())
    }
    fn parse_int() -> Result<u8> {
        Ok("x1".parse::<u8>()?)
    }
    fn parse_float() -> Result<f64> {
        Ok("one".parse::<f64>()?)
    }
    fn parse_char() -> Result<char> {
        Ok("ab".parse::<char>()?)
    }
    fn parse_addr() -> Result<std::net::IpAddr> {
        Ok("not an address".parse::<std::net::IpAddr>()?)
    }
    fn utf8(bytes: &[u8]) -> Result<&str> {
        Ok(std::str::from_utf8(bytes)?)
    }
    fn from_utf8(bytes: Vec<u8>) -> Result<String> {
        Ok(String::from_utf8(bytes)?)
    }
    fn int_conversion() -> Result<u8> {
        Ok(u8::try_from(300u32)?)
    }
    fn system_time() -> Result<std::time::Duration> {
        let later = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1);
        Ok(std::time::UNIX_EPOCH.duration_since(later)?)
    }
    fn format() -> Result<()> {
        Err(fmt::Error)?;
        Ok(())
    }
    fn reserve() -> Result<()> {
        let mut bytes: Vec<u8> = Vec::new();
        bytes.try_reserve(usize::MAX)?;
        Ok(())
    }

    let invalid = vec![b'a', 0xC3, 0x28];
    let cases: Vec<(Error, ErrorKind, &str)> = vec![
        (
            io_error().unwrap_err(),
            ErrorKind::PermissionDenied,
            "std.io",
        ),
        (
            parse_int().unwrap_err(),
            ErrorKind::InvalidInput,
            "std.parse_int",
        ),
        (
            parse_float().unwrap_err(),
            ErrorKind::InvalidInput,
            "std.parse_float",
        ),
        (
            parse_char().unwrap_err(),
            ErrorKind::InvalidInput,
            "std.parse_char",
        ),
        (
            parse_addr().unwrap_err(),
            ErrorKind::InvalidInput,
            "std.addr_parse",
        ),
        (
            utf8(&invalid).unwrap_err(),
            ErrorKind::InvalidInput,
            "std.utf8",
        ),
        (
            from_utf8(invalid.clone()).unwrap_err(),
            ErrorKind::InvalidInput,
            "std.utf8",
        ),
        (
            int_conversion().unwrap_err(),
            ErrorKind::InvalidInput,
            "std.int_conversion",
        ),
        (
            system_time().unwrap_err(),
            ErrorKind::OutOfRange,
            "std.time",
        ),
        (format().unwrap_err(), ErrorKind::Other, "std.fmt"),
        (reserve().unwrap_err(), ErrorKind::OutOfMemory, "std.alloc"),
    ];
    for (error, kind, code) in cases {
        assert_eq!(error.kind(), kind, "{code}");
        assert_eq!(error.code(), code);
        // The message is the text of the std error, which is the cause.
        let cause = error.source().unwrap();
        assert_eq!(error.message(), cause.to_string(), "{code}");
        assert!(!error.message().is_empty(), "{code}");
        assert_eq!(error.chain().count(), 2, "{code}");
    }
    assert!(
        parse_int()
            .unwrap_err()
            .find_source::<std::num::ParseIntError>()
            .is_some()
    );
    assert!(
        int_conversion()
            .unwrap_err()
            .find_source::<std::num::TryFromIntError>()
            .is_some()
    );
    assert!(
        system_time()
            .unwrap_err()
            .find_source::<std::time::SystemTimeError>()
            .is_some()
    );
    assert!(
        reserve()
            .unwrap_err()
            .find_source::<std::collections::TryReserveError>()
            .is_some()
    );
    assert!(
        parse_addr()
            .unwrap_err()
            .find_source::<std::net::AddrParseError>()
            .is_some()
    );
}

#[test]
fn context_on_a_result() {
    // E20
    // On a std error: converts and adds the frame.
    let failed: std::result::Result<u8, io::Error> =
        Err(io::Error::new(io::ErrorKind::NotFound, "no such file"));
    let error = failed.context("reading the key file").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound);
    assert_eq!(error.code(), "std.io");
    assert_eq!(error.to_string(), "reading the key file: no such file");

    // On an xbase error: adds the frame.
    let failed: Result<u8> = Err(plain("bad"));
    let error = failed
        .context("inner")
        .with_context(|| format!("outer {}", 7))
        .unwrap_err();
    assert_eq!(error.to_string(), "outer 7: inner: bad");
    assert_eq!(error.code(), "test.plain");

    // An `Ok` passes through untouched, and the closure is not called.
    let fine: std::result::Result<u8, io::Error> = Ok(7);
    assert_eq!(fine.context("never shown").unwrap(), 7);
    let fine: Result<String> = Ok(String::from("value"));
    let mut called = false;
    let value = fine
        .with_context(|| {
            called = true;
            "never made"
        })
        .unwrap();
    assert_eq!(value, "value");
    assert!(!called);

    // The closure is called exactly once on an error.
    let mut calls = 0;
    let failed: std::result::Result<u8, fmt::Error> = Err(fmt::Error);
    let error = failed
        .with_context(|| {
            calls += 1;
            "writing"
        })
        .unwrap_err();
    assert_eq!(calls, 1);
    assert_eq!(error.code(), "std.fmt");
    assert!(error.to_string().starts_with("writing: "));

    // Static and owned text both work.
    let failed: Result<()> = Err(plain("bad"));
    assert_eq!(
        failed
            .context(String::from("owned"))
            .unwrap_err()
            .to_string(),
        "owned: bad"
    );
}

#[test]
fn the_names_of_the_kinds_are_pinned() {
    // E21
    let table = [
        (ErrorKind::InvalidInput, "invalid_input"),
        (ErrorKind::InvalidArgument, "invalid_argument"),
        (ErrorKind::OutOfRange, "out_of_range"),
        (ErrorKind::LimitExceeded, "limit_exceeded"),
        (ErrorKind::NotFound, "not_found"),
        (ErrorKind::AlreadyExists, "already_exists"),
        (ErrorKind::PermissionDenied, "permission_denied"),
        (ErrorKind::Unsupported, "unsupported"),
        (ErrorKind::Unavailable, "unavailable"),
        (ErrorKind::Timeout, "timeout"),
        (ErrorKind::Io, "io"),
        (ErrorKind::Exhausted, "exhausted"),
        (ErrorKind::OutOfMemory, "out_of_memory"),
        (ErrorKind::Cancelled, "cancelled"),
        (ErrorKind::Internal, "internal"),
        (ErrorKind::Other, "other"),
    ];
    assert_eq!(table.len(), 16);
    let mut seen = std::collections::HashSet::new();
    for (kind, name) in table {
        assert_eq!(kind.as_str(), name);
        assert_eq!(kind.to_string(), name);
        assert!(seen.insert(name), "{name} is there twice");
        assert!(
            name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
            "{name}"
        );
        // The kind shows up by this name in the report.
        let error = Error::new(kind, "a.b", "m");
        assert_eq!(format!("{error:?}"), format!("m [a.b, {name}]"));
    }
    // `as_str` works in a constant.
    const NAME: &str = ErrorKind::Io.as_str();
    assert_eq!(NAME, "io");
}

#[test]
fn echo_cuts_and_escapes() {
    // E22
    assert_eq!(echo(""), "");
    assert_eq!(echo("config.toml"), "config.toml");

    let exact = "x".repeat(120);
    assert_eq!(echo(&exact), exact);
    assert_eq!(echo(&"x".repeat(121)), exact);
    assert_eq!(echo(&"x".repeat(100_000)), exact);

    // 200 four-byte characters: 120 characters are kept, cut on a border.
    let wide = "\u{1f600}".repeat(200);
    let cut = echo(&wide);
    assert_eq!(cut.chars().count(), 120);
    assert_eq!(cut.len(), 480);
    assert_eq!(cut, "\u{1f600}".repeat(120));

    // Mixed widths, with the cut right after a multi-byte character.
    let mixed = format!("{}é{}", "a".repeat(119), "b".repeat(50));
    assert_eq!(echo(&mixed), format!("{}é", "a".repeat(119)));

    // Control and direction characters are escaped; a quote is kept.
    assert_eq!(echo("a\nb\tc\rd"), "a\\nb\\tc\\rd");
    assert_eq!(echo("\u{1b}[2J"), "\\u{1b}[2J");
    assert_eq!(echo("\u{202e}txt.exe"), "\\u{202e}txt.exe");
    assert_eq!(echo("a\0b"), "a\\u{0}b");
    assert_eq!(echo("say \"hi\""), "say \"hi\"");
    assert_eq!(echo("back\\slash"), "back\\\\slash");

    // The cut counts characters of the input, before escaping.
    let breaks = "\n".repeat(500);
    assert_eq!(echo(&breaks), "\\n".repeat(120));

    let mut rng = Rng::new(22);
    for _ in 0..2_000 {
        let input = rng.string(300);
        let out = echo(&input);
        assert_eq!(first_unsafe_char(&out), None);
        // Each character gives at most `\u{10ffff}`: ten bytes.
        assert!(out.len() <= 120 * 10);
    }
}

#[test]
fn an_error_goes_into_a_boxed_std_error() {
    // E24
    fn boxed() -> std::result::Result<(), Box<dyn StdError + Send + Sync>> {
        let failed: Result<()> = Err(plain("inside").context("outside"));
        failed?;
        Ok(())
    }
    fn boxed_plain() -> std::result::Result<(), Box<dyn StdError>> {
        Err(plain("inside"))?;
        Ok(())
    }
    let error = boxed().unwrap_err();
    assert_eq!(error.to_string(), "outside: inside");
    // It is still the same type inside the box.
    let inner = error.downcast_ref::<Error>().unwrap();
    assert_eq!(inner.code(), "test.plain");
    assert_eq!(boxed_plain().unwrap_err().to_string(), "inside");

    // And it can be the cause of any other error type.
    let wrapped = io::Error::other(plain("inside"));
    assert_eq!(wrapped.to_string(), "inside");
    let as_dyn: &(dyn StdError + 'static) = &plain("x");
    assert!(as_dyn.is::<Error>());
}

// ---------------------------------------------------------------------
// Findings of the wave 1 review (docs/review/wave1-errors-logging.md).
// ---------------------------------------------------------------------

/// A foreign error whose `Display` writes `before` and then returns an
/// error.
#[derive(Debug)]
struct BadDisplay(&'static str);

impl fmt::Display for BadDisplay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)?;
        Err(fmt::Error)
    }
}

impl StdError for BadDisplay {}

/// A foreign error whose `Display` writes without end, and goes on
/// after the writer has refused.
#[derive(Debug)]
struct Endless;

impl fmt::Display for Endless {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for _ in 0..100_000 {
            let _ = f.write_str("0123456789");
        }
        Ok(())
    }
}

impl StdError for Endless {}

#[test]
fn converting_an_io_error_whose_display_fails_does_not_panic() {
    // E25 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Finding B2 of the wave 1 review: `to_string()` panicked here.
    let error: Error = io::Error::other(BadDisplay("")).into();
    assert_eq!(error.message(), "<display failed>");
    assert_eq!(error.code(), "std.io");
    assert!(error.find_source::<io::Error>().is_some());

    // What was written before the failure is kept.
    let error: Error = io::Error::other(BadDisplay("half a sent")).into();
    assert_eq!(error.message(), "half a sent<display failed>");
    assert_eq!(error.to_string(), "half a sent<display failed>");

    // And through `.context(..)` on a `Result`.
    let failed: std::result::Result<(), io::Error> = Err(io::Error::other(BadDisplay("x")));
    let error = failed.context("saving").unwrap_err();
    assert_eq!(error.to_string(), "saving: x<display failed>");
}

#[test]
fn the_text_taken_from_a_std_error_is_capped() {
    // E25 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Finding B2: a payload cannot write a message of any size.
    let error: Error = io::Error::other(Endless).into();
    assert_eq!(error.message().len(), 8_192 + "…<cut>".len());
    assert!(error.message().ends_with("78901…<cut>"));

    // The cut is on a character border.
    #[derive(Debug)]
    struct Wide;
    impl fmt::Display for Wide {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a")?;
            f.write_str(&"\u{1f600}".repeat(3_000))
        }
    }
    impl StdError for Wide {}
    let error: Error = io::Error::other(Wide).into();
    let kept = error.message().strip_suffix("…<cut>").unwrap();
    assert_eq!(kept.len(), 1 + 4 * 2_047);
    assert!(kept.len() <= 8_192);
}

#[test]
fn the_report_of_a_cause_whose_display_fails_does_not_panic() {
    // E26 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Finding B3 of the wave 1 review: `{:?}` and `report()` failed, and
    // `format!` then panicked.
    let error = plain("top").with_source(BadDisplay("so far"));
    assert_eq!(error.to_string(), "top");
    let expected = "top [test.plain, other]\ncaused by: so far<display failed>";
    assert_eq!(format!("{error:?}"), expected);
    assert_eq!(format!("{error:#?}"), expected);
    assert_eq!(error.report().to_string(), expected);
    assert_eq!(format!("{:?}", error.report()), expected);

    // Deeper in the chain, and the causes after it are still printed.
    #[derive(Debug)]
    struct Middle(io::Error);
    impl fmt::Display for Middle {
        fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
            Err(fmt::Error)
        }
    }
    impl StdError for Middle {
        fn source(&self) -> Option<&(dyn StdError + 'static)> {
            Some(&self.0)
        }
    }
    let error = plain("top").with_source(Middle(io::Error::other("the root")));
    assert_eq!(
        format!("{error:?}"),
        "top [test.plain, other]\ncaused by: <display failed>\ncaused by: the root"
    );

    // A cause that writes without end is cut, in the report too.
    let error = plain("top").with_source(Endless);
    let report = format!("{error:?}");
    assert!(report.ends_with("…<cut>"));
    assert!(report.len() < 8_192 + 100);
}

#[test]
fn a_chain_of_a_million_does_not_overflow_the_stack() {
    // E27 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Finding B4 of the wave 1 review: dropping such a chain ended the program.
    // The thread has a small stack, so recursion over the chain in any
    // of these calls would be seen.
    let run = std::thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(|| {
            let mut error = plain("the first failure");
            for _ in 0..1_000_000 {
                error = plain("retry").with_source(error);
            }
            assert_eq!(error.to_string(), "retry");
            assert_eq!(error.chain().count(), 33);
            assert_eq!(error.root_cause().to_string(), "retry");
            assert!(error.find_source::<Error>().is_some());
            assert!(error.find_source::<io::Error>().is_none());
            let copy = error.clone();
            let report = format!("{copy:?}");
            assert_eq!(report.lines().count(), 33);
            assert_eq!(error.report().to_string(), report);

            // Walked by hand: at most 1 024 causes were kept, the
            // nearest ones, and the report says how many went.
            let mut kept = 0u32;
            let mut cause = StdError::source(&error);
            while let Some(current) = cause {
                kept += 1;
                cause = current.source();
            }
            assert!((513..=1_024).contains(&kept), "{kept}");
            let dropped = 1_000_000 - kept;
            let first_line = report.lines().next().unwrap();
            assert_eq!(
                first_line,
                format!("retry [test.plain, other] ({dropped} causes dropped)")
            );
            drop(error);
            drop(copy);
        })
        .unwrap();
    run.join().unwrap();
}

#[test]
fn a_chain_at_the_depth_cap_is_whole() {
    // E27 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // 1 024 causes are kept; the 1 025th wrap cuts to the nearest 512.
    let mut error = Error::new(ErrorKind::Other, "test.nested", "level 0");
    for level in 1..=1_024 {
        error = Error::new(ErrorKind::Other, "test.nested", format!("level {level}"))
            .with_source(error);
    }
    let depth = |error: &Error| {
        let mut last = error.message().to_string();
        let mut count = 0;
        let mut cause = StdError::source(error);
        while let Some(current) = cause {
            count += 1;
            last = current
                .downcast_ref::<Error>()
                .unwrap()
                .message()
                .to_string();
            cause = current.source();
        }
        (count, last)
    };
    assert_eq!(depth(&error), (1_024, "level 0".to_string()));
    assert!(!format!("{error:?}").contains("dropped"));

    let error = plain("one more").with_source(error);
    assert_eq!(depth(&error), (513, "level 512".to_string()));
    let report = format!("{error:?}");
    assert!(report.starts_with("one more [test.plain, other] (512 causes dropped)\n"));
    // The count is on the first line only.
    assert_eq!(report.matches("causes dropped").count(), 1);
    // A cause that is taken out and printed by itself says it too.
    let cause = error.find_source::<Error>().unwrap();
    assert!(
        format!("{cause:?}").starts_with("level 1024 [test.nested, other] (512 causes dropped)\n")
    );
    // A foreign cause counts as one and is never cut.
    let error = plain("top").with_source(Loop);
    assert_eq!(error.chain().count(), 33);
}

#[test]
fn the_report_cannot_be_forged_from_data() {
    // E28 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Finding B6 of the wave 1 review.
    // The message of the review: it looked like a code and an attribute.
    let error =
        Error::new(ErrorKind::Other, "a.b", "m [x.y, internal] position=1").with_attr("a=1 b", 2u8);
    assert_eq!(
        format!("{error:?}"),
        "\"m [x.y, internal] position=1\" [a.b, other] a_1_b=2"
    );
    assert_eq!(error.to_string(), "m [x.y, internal] position=1");

    // A plain text is not quoted, and a quote inside it stays as it is.
    assert_eq!(
        format!("{:?}", plain("no field \"name\"")),
        "no field \"name\" [test.plain, other]"
    );
    // A text that begins with a quote is quoted, so that "begins with a
    // quote" always means "is quoted".
    assert_eq!(
        format!("{:?}", plain("\"x\" [a.b, io]")),
        "\"\\\"x\\\" [a.b, io]\" [test.plain, other]"
    );
    assert_eq!(
        format!("{:?}", plain("\"quoted\" name")),
        "\"\\\"quoted\\\" name\" [test.plain, other]"
    );
    // Each of the three characters of the form, in the message and in a
    // context frame.
    for raw in ["a[b", "a]b", "a=b"] {
        let in_message = Error::new(ErrorKind::Other, "a.b", raw);
        assert_eq!(format!("{in_message:?}"), format!("\"{raw}\" [a.b, other]"));
        let in_frame = Error::new(ErrorKind::Other, "a.b", "m").context(raw);
        assert_eq!(
            format!("{in_frame:?}"),
            format!("\"{raw}: m\" [a.b, other]")
        );
    }
    // A backslash before the closing quote cannot open the text again.
    assert_eq!(
        format!("{:?}", plain("a=b\\")),
        "\"a=b\\\\\" [test.plain, other]"
    );

    // Keys: every byte outside `A-Z a-z 0-9 _ . -` is `_`.
    let error = plain("m")
        .with_attr("", 1u8)
        .with_attr("a b", 2u8)
        .with_attr("c=d", 3u8)
        .with_attr("e\"f", 4u8)
        .with_attr("g\nh", 5u8)
        .with_attr("é", 6u8)
        .with_attr("ok.key-1_x", 7u8)
        .with_attr("[k]", "v\" w=1");
    assert_eq!(
        format!("{error:?}"),
        "m [test.plain, other] _=1 a_b=2 c_d=3 e_f=4 g_h=5 __=6 ok.key-1_x=7 _k_=\"v\\\" w=1\""
    );
    // The stored key is not changed.
    assert_eq!(error.attr("a b"), Some(&Attr::U64(2)));

    // A foreign cause cannot pass for a cause of this crate.
    let error = plain("top").with_source(io::Error::other("x [a.b, internal] position=9"));
    assert_eq!(
        format!("{error:?}"),
        "top [test.plain, other]\ncaused by: \"x [a.b, internal] position=9\""
    );
    // A cause of this crate is quoted by the same rule.
    let error = plain("top").with_source(plain("in=side"));
    assert_eq!(
        format!("{error:?}"),
        "top [test.plain, other]\ncaused by: \"in=side\" [test.plain, other]"
    );
}

/// Reads one line of a report by the rule written at `Report`: the
/// text, the code, the kind and the attributes as `(key, value)`.
fn parse_report_line(line: &str) -> (String, String, String, Vec<(String, String)>) {
    let mut text = String::new();
    let rest;
    if let Some(quoted) = line.strip_prefix('"') {
        let mut chars = quoted.char_indices();
        let mut end = None;
        while let Some((index, c)) = chars.next() {
            match c {
                '\\' => {
                    let (_, escaped) = chars.next().expect("an escape has two characters");
                    text.push('\\');
                    text.push(escaped);
                }
                '"' => {
                    end = Some(index);
                    break;
                }
                other => text.push(other),
            }
        }
        rest = &quoted[end.expect("the quoted text is closed") + 1..];
    } else {
        let open = line.find('[').expect("a line has a code");
        text.push_str(line[..open].trim_end());
        assert!(!text.contains(['[', ']', '=']), "{line}");
        rest = &line[open..];
    }
    let rest = rest.trim_start().strip_prefix('[').expect("the code group");
    let close = rest.find(']').unwrap();
    let (code, kind) = rest[..close].split_once(", ").unwrap();
    assert!(xbase::error::is_valid_code(code), "{line}");
    let mut attrs = Vec::new();
    let mut tail = &rest[close + 1..];
    while let Some(after) = tail.strip_prefix(' ') {
        if after.starts_with('(') {
            break;
        }
        let (key, value_on) = after.split_once('=').unwrap();
        assert!(
            key.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')),
            "{line}"
        );
        let value_len = if let Some(body) = value_on.strip_prefix('"') {
            let mut skip = false;
            let mut len = None;
            for (index, c) in body.char_indices() {
                if skip {
                    skip = false;
                } else if c == '\\' {
                    skip = true;
                } else if c == '"' {
                    len = Some(index + 2);
                    break;
                }
            }
            len.expect("a text value is closed")
        } else {
            value_on.find(' ').unwrap_or(value_on.len())
        };
        attrs.push((key.to_string(), value_on[..value_len].to_string()));
        tail = &value_on[value_len..];
    }
    (text, code.to_string(), kind.to_string(), attrs)
}

#[test]
fn a_report_line_of_random_data_reads_back_as_what_it_is() {
    // E28 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Finding B6: not `contains`, a parse. Whatever the message, the frames and
    // the text attributes hold, the code, the kind and the attributes
    // that are read back are the real ones.
    let mut rng = Rng::new(common::DEFAULT_SEED);
    let pieces = [
        " [a.b, internal]",
        " position=1",
        "\"",
        "\\",
        "=",
        "[",
        "]",
        " ",
        "x",
        "caused by: ",
        "\n",
        "(3 causes dropped)",
    ];
    for _ in 0..3_000 {
        let text = |rng: &mut Rng| {
            let mut out = String::new();
            for _ in 0..rng.below(6) {
                if rng.bool() {
                    let piece: &&str = rng.pick(&pieces);
                    out.push_str(piece);
                } else {
                    out.push_str(&rng.string(4));
                }
            }
            out
        };
        let message = text(&mut rng);
        let mut error = Error::new(ErrorKind::Timeout, "real.code", message)
            .with_attr("count", 7u8)
            .with_attr("note", text(&mut rng));
        if rng.bool() {
            error = error.context(text(&mut rng));
        }
        let report = format!("{error:?}");
        assert_eq!(report.lines().count(), 1, "{report:?}");
        let (shown, code, kind, attrs) = parse_report_line(&report);
        assert_eq!(code, "real.code", "{report}");
        assert_eq!(kind, "timeout", "{report}");
        assert_eq!(attrs.len(), 2, "{report}");
        assert_eq!(attrs[0], ("count".to_string(), "7".to_string()), "{report}");
        assert_eq!(attrs[1].0, "note", "{report}");
        // The text is the display text (with `"` escaped when quoted).
        let display = error.to_string();
        if report.starts_with('"') {
            assert_eq!(shown, display.replace('"', "\\\""), "{report}");
        } else {
            assert_eq!(shown, display.trim_end(), "{report}");
        }
    }
}

#[test]
fn a_converted_std_error_prints_its_text_once() {
    // E29 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Finding B13 of the wave 1 review: it read `ctx: x [std.io, io]` and then
    // `caused by: x`.
    let failed: std::result::Result<(), io::Error> = Err(io::Error::other("x"));
    let error = failed.context("ctx").unwrap_err();
    assert_eq!(error.to_string(), "ctx: x");
    assert_eq!(format!("{error:?}"), "ctx: x [std.io, io]");
    // The cause is still there for code.
    assert_eq!(error.chain().count(), 2);
    assert!(StdError::source(&error).is_some());
    assert!(error.find_source::<io::Error>().is_some());

    // Every conversion.
    let parse = "x".parse::<u8>().unwrap_err();
    let text = parse.to_string();
    let error = Error::from(parse);
    assert_eq!(
        format!("{error:?}"),
        format!("{text} [std.parse_int, invalid_input]")
    );
    let error = Error::from(fmt::Error);
    assert_eq!(format!("{error:?}").lines().count(), 1);

    // What is below the std error is still printed: an `io::Error` made
    // from an error hands on the cause of that error. (Since finding S1
    // of the security review the inner error is in the chain itself,
    // item E36; what is printed did not change.)
    let inner = plain("inner").with_source(io::Error::other("the root"));
    let error = Error::from(io::Error::other(inner));
    assert_eq!(
        format!("{error:?}"),
        "inner [std.io, io]\ncaused by: the root"
    );
    assert_eq!(error.chain().count(), 3);
    assert_eq!(
        error.find_source::<Error>().map(Error::code),
        Some("test.plain")
    );

    // Deeper in a chain the same holds.
    let low = Error::from(io::Error::other("disk"));
    let top = plain("top").with_source(low);
    assert_eq!(
        format!("{top:?}"),
        "top [test.plain, other]\ncaused by: disk [std.io, io]"
    );

    // A cause set by hand is always printed, also when its text is the
    // same, and also on an error that was converted before.
    let error = plain("same").with_source(io::Error::other("same"));
    assert_eq!(
        format!("{error:?}"),
        "same [test.plain, other]\ncaused by: same"
    );
    let error = Error::from(io::Error::other("x")).with_source(io::Error::other("y"));
    assert_eq!(format!("{error:?}"), "x [std.io, io]\ncaused by: y");
    // A clone prints the same.
    let error = Error::from(io::Error::other("x"));
    assert_eq!(format!("{:?}", error.clone()), "x [std.io, io]");
}

#[test]
fn empty_context_frames_are_printed_as_they_are() {
    // E30 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Missing test 11 of the wave 1 review: pinned, not skipped. An
    // empty frame is the caller's own text; hiding it would hide a bug.
    let error = plain("m").context("").context("");
    assert_eq!(error.to_string(), ": : m");
    assert_eq!(format!("{error:?}"), ": : m [test.plain, other]");
    let error = plain("").context("").context("").context("");
    assert_eq!(error.to_string(), ": : ");
    assert_eq!(format!("{error:?}"), ": :  [test.plain, other]");
    let error = plain("").context("");
    assert_eq!(error.to_string(), "");
    assert_eq!(format!("{error:?}"), " [test.plain, other]");
}

/// Runs `work` on a thread with a small stack, so that any recursion
/// over a long chain is seen as a crash of the test.
fn on_a_small_stack(work: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(work)
        .unwrap()
        .join()
        .unwrap();
}

/// Checks a chain built by a million wraps: it prints, it was cut to
/// the cap, and every method that walks it returns.
fn check_a_long_chain(error: Error, wraps: u32, per_wrap: u32, lines: usize) {
    assert_eq!(error.chain().count(), 33);
    assert!(error.find_source::<Error>().is_some());
    let _ = error.root_cause().to_string();
    let copy = error.clone();
    let report = format!("{copy:?}");
    assert_eq!(report.lines().count(), lines);
    assert_eq!(error.report().to_string(), report);
    let mut kept = 0u32;
    let mut cause = StdError::source(&error);
    while let Some(current) = cause {
        // Every cause is an error of xbase, held directly: nothing is
        // hidden inside a wrapper where the cap could not see it.
        assert!(current.is::<Error>(), "cause {kept} is a wrapper");
        kept += 1;
        cause = current.source();
    }
    assert!((513..=1_025).contains(&kept), "{kept}");
    let dropped = wraps * per_wrap - kept;
    let first_line = report.lines().next().unwrap();
    assert!(
        first_line.ends_with(&format!("({dropped} causes dropped)")),
        "{first_line}"
    );
    drop(error);
    drop(copy);
}

#[test]
fn a_chain_of_a_million_through_a_box() {
    // E36 (a new item). Finding S1 of the security review: 3 000 levels
    // of `with_source(Box::new(error))` overflowed a 256 KiB stack when
    // the chain was dropped.
    on_a_small_stack(|| {
        let mut error = plain("the first failure");
        for _ in 0..1_000_000u32 {
            error = plain("retry").with_source(Box::new(error));
        }
        check_a_long_chain(error, 1_000_000, 1, 33);
    });
}

#[test]
fn a_chain_of_a_million_through_an_arc() {
    // E36. Finding S1: an `Arc<Error>` as a cause.
    on_a_small_stack(|| {
        let mut error = plain("the first failure");
        for _ in 0..1_000_000u32 {
            error = plain("retry").with_source(std::sync::Arc::new(error));
        }
        check_a_long_chain(error, 1_000_000, 1, 33);
    });
    // The same with the `Arc` of any error, which is what xbase itself
    // stores.
    on_a_small_stack(|| {
        let mut error = plain("the first failure");
        for _ in 0..1_000_000u32 {
            let shared: std::sync::Arc<dyn StdError + Send + Sync> = std::sync::Arc::new(error);
            error = plain("retry").with_source(shared);
        }
        check_a_long_chain(error, 1_000_000, 1, 33);
    });
}

#[test]
fn a_chain_of_a_million_through_io_errors() {
    // E36. Finding S1: the chain that xbase's own conversion built. An
    // adapter returns `io::Error::other(error)`, the caller uses `?`.
    on_a_small_stack(|| {
        let mut error = plain("the first failure");
        for _ in 0..1_000_000u32 {
            error = Error::from(io::Error::other(error));
        }
        assert_eq!(error.code(), "std.io");
        assert_eq!(error.to_string(), "the first failure");
        // Every level repeats the text of the one below it, so the
        // report is one line.
        check_a_long_chain(error, 1_000_000, 1, 1);
    });
    // And an `io::Error` that carries an error, set as a cause by hand:
    // it is converted, so each wrap adds two causes.
    on_a_small_stack(|| {
        let mut error = plain("the first failure");
        for _ in 0..1_000_000u32 {
            error = plain("retry").with_source(io::Error::other(error));
        }
        // Of each pair of causes, the converted one is printed and the
        // one inside it, which has the same text, is not.
        check_a_long_chain(error, 1_000_000, 2, 17);
    });
}

#[test]
fn an_error_taken_out_of_a_wrapper_is_the_direct_cause() {
    // E36. What `with_source` and `?` do with the wrappers of std.
    let inner = || {
        Error::invalid_input("test.inner", "the inner error")
            .with_attr("position", 7u64)
            .context("reading")
    };
    let is_inner = |error: &Error| {
        let cause = StdError::source(error).unwrap();
        let cause = cause.downcast_ref::<Error>().expect("a direct cause");
        assert_eq!(cause.code(), "test.inner");
        assert_eq!(cause.position(), Some(7));
        assert_eq!(cause.to_string(), "reading: the inner error");
    };
    is_inner(&plain("top").with_source(inner()));
    is_inner(&plain("top").with_source(Box::new(inner())));
    is_inner(&plain("top").with_source(std::sync::Arc::new(inner())));
    let shared: std::sync::Arc<dyn StdError + Send + Sync> = std::sync::Arc::new(inner());
    is_inner(&plain("top").with_source(shared));

    // An `Arc` that someone else still holds: the cause is a clone, and
    // the holder keeps its own.
    let held = std::sync::Arc::new(inner());
    let error = plain("top").with_source(std::sync::Arc::clone(&held));
    is_inner(&error);
    assert_eq!(held.code(), "test.inner");
    assert_eq!(std::sync::Arc::strong_count(&held), 1);

    // `?` on an `io::Error` that carries an error of xbase: code and
    // kind of the `io::Error`, the text as message, the inner error as
    // the direct cause.
    let converted = Error::from(io::Error::new(io::ErrorKind::TimedOut, inner()));
    assert_eq!(converted.code(), "std.io");
    assert_eq!(converted.kind(), ErrorKind::Timeout);
    assert_eq!(converted.message(), "reading: the inner error");
    is_inner(&converted);
    assert!(converted.find_source::<io::Error>().is_none());
    // The text is printed once, as for every converted std error.
    assert_eq!(
        format!("{converted:?}"),
        "reading: the inner error [std.io, timeout]"
    );
    assert_eq!(
        converted.find_source::<Error>().and_then(Error::position),
        Some(7)
    );

    // An `io::Error` without such a payload is kept as it was.
    let plain_io = Error::from(io::Error::other("the disk is gone"));
    assert!(plain_io.find_source::<io::Error>().is_some());
    let by_hand = plain("top").with_source(io::Error::other("the disk is gone"));
    assert!(by_hand.find_source::<io::Error>().is_some());
    assert!(StdError::source(&by_hand).unwrap().is::<io::Error>());
    // Other foreign types too.
    let foreign = plain("top").with_source(Loop);
    assert!(StdError::source(&foreign).unwrap().is::<Loop>());
    let boxed_foreign = plain("top").with_source(Box::new(Loop));
    assert!(StdError::source(&boxed_foreign).unwrap().is::<Box<Loop>>());
}

/// A foreign error whose `Display` panics.
#[derive(Debug)]
struct PanicsWhenShown;

impl fmt::Display for PanicsWhenShown {
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
        panic!("the Display of a cause panicked (this line is part of test E32)");
    }
}

impl StdError for PanicsWhenShown {}

#[test]
fn a_cause_whose_display_panics() {
    // E32 (a new item). Defect D3 of the edge-case audit. The rule: xbase
    // never turns an `Err` into a panic; a panic raised inside foreign
    // code passes through `report()`, `{:?}` and the conversions, as
    // the docs say. Inside a log call it is caught.
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let error = Error::internal("test.top", "saving failed").with_source(PanicsWhenShown);
    // `Display` prints the error itself, not its causes: no panic.
    assert_eq!(error.to_string(), "saving failed");
    assert_eq!(error.message(), "saving failed");
    assert_eq!(error.chain().count(), 2);
    assert!(error.find_source::<PanicsWhenShown>().is_some());
    let copy = error.clone();
    drop(copy);
    // The report and `{:?}` print the cause: the panic passes through.
    assert!(catch_unwind(AssertUnwindSafe(|| error.report().to_string())).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| format!("{error:?}"))).is_err());
    // The conversion takes the text of the payload: the same.
    assert!(
        catch_unwind(AssertUnwindSafe(|| Error::from(io::Error::other(
            PanicsWhenShown
        ))))
        .is_err()
    );
    // The error is still whole afterwards.
    assert_eq!(error.code(), "test.top");

    // The log path catches it: the call returns, the record is lost and
    // counted, and the next record is written.
    use xbase::log::{Field, Level, Logger, MemorySink, Value};
    for sink in [MemorySink::text(), MemorySink::json()] {
        let logger = Logger::new(sink.clone());
        let before = xbase::log::stats().sink_panics;
        logger.log(
            Level::Error,
            "test",
            &"with a cause that panics",
            &[Field::new("error", Value::Error(&error))],
        );
        assert!(xbase::log::stats().sink_panics > before);
        assert!(sink.lines().is_empty());
        logger.log(Level::Error, "test", &"the next record", &[]);
        assert_eq!(sink.lines().len(), 1);
    }
}

#[test]
fn width_and_precision_are_ignored() {
    // E33 (a new item). An error is a sentence, not a column: padding
    // and cutting flags do nothing.
    let error = Error::new(ErrorKind::NotFound, "test.msg", "msg");
    assert_eq!(format!("[{error:>20}]"), "[msg]");
    assert_eq!(format!("[{error:<20}]"), "[msg]");
    assert_eq!(format!("[{error:^20}]"), "[msg]");
    assert_eq!(format!("[{error:.2}]"), "[msg]");
    assert_eq!(format!("[{error:*>9.1}]"), "[msg]");
    let kind = ErrorKind::NotFound;
    assert_eq!(format!("[{kind:>20}]"), "[not_found]");
    assert_eq!(format!("[{kind:<20}]"), "[not_found]");
    assert_eq!(format!("[{kind:.2}]"), "[not_found]");
    let report = error.report();
    assert_eq!(format!("[{report:>40.3}]"), "[msg [test.msg, not_found]]");
}

#[test]
fn a_message_of_a_megabyte_is_kept_whole() {
    // E34 (a new item). The message of an error is the caller's own
    // text and has no cap; the caps are on what comes from outside
    // (frames, attributes, causes, foreign text, `echo`).
    let message = "m".repeat(1_000_000);
    let error = Error::new(ErrorKind::Other, "test.big", message.clone());
    assert_eq!(error.message().len(), 1_000_000);
    assert_eq!(error.to_string().len(), 1_000_000);
    assert_eq!(error.to_string(), message);
    let report = error.report().to_string();
    assert_eq!(report.len(), 1_000_000 + " [test.big, other]".len());
}

#[test]
fn echo_counts_characters_before_escaping() {
    // E35 (a new item). The cap of `echo` is 120 characters of input;
    // each may grow when escaped.
    let breaks = "\n".repeat(120);
    assert_eq!(echo(&breaks), "\\n".repeat(120));
    assert_eq!(echo(&breaks).chars().count(), 240);
    let more = "\n".repeat(121);
    assert_eq!(echo(&more), "\\n".repeat(120));
    // The longest escape is `\u{10ffff}`, ten characters: 1 200 out.
    let longest = "\u{10ffff}".repeat(500);
    assert_eq!(echo(&longest), "\\u{10ffff}".repeat(120));
    assert_eq!(echo(&longest).len(), 1_200);
}
