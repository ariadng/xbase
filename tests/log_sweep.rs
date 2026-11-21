// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A sweep of Unicode scalar values through every place of a log line
//! and of an error text (missing test 6 of the wave 1 review).
//!
//! The catalogue items G9 and E12 name sixteen characters. Here every
//! character of the escape set goes through, with the character before
//! and after each range, a list of characters that are deliberately
//! *not* escaped, and one in every thousand of all the rest. (All
//! 1 112 064 take most of a minute in a release build; the review ran
//! that once.)
//!
//! For each character `c`, the text `a{c}b` is put into the target, the
//! message, a key, a text value, a `Display` value, a `Debug` value, an
//! error of xbase (message, context frame, a cause of xbase, a cause of
//! std), an error converted from std and a foreign error. Each line is
//! then read back by a strict reader that was written apart from the
//! library: the text line by `common::text_line`, the JSON line by
//! `common::json`. Every text must come back exactly as it went in.

mod common;

use std::fmt;
use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use common::first_unsafe_char;
use common::json::{self, Json};
use common::text_line::{Token, is_bare_char, is_key_char, parse_text_line};
use xbase::log::{Field, JsonSink, Level, Logger, TextSink, ToValue, Value, debug, display};
use xbase::{Error, ErrorKind};

/// The escape set, range by range: proposal 5.7 and the characters the
/// orchestrator added (see the top of `src/util/escape.rs`).
const ESCAPE_SET: &[(u32, u32)] = &[
    (0x0000, 0x001F),
    (0x007F, 0x009F),
    (0x00AD, 0x00AD),
    (0x034F, 0x034F),
    (0x061C, 0x061C),
    (0x115F, 0x1160),
    (0x17B4, 0x17B5),
    (0x180B, 0x180F),
    (0x200B, 0x200F),
    (0x2028, 0x202E),
    (0x2060, 0x2064),
    (0x2066, 0x206F),
    (0x3164, 0x3164),
    (0xFEFF, 0xFEFF),
    (0xFFA0, 0xFFA0),
    (0xFFF9, 0xFFFB),
    (0xE0000, 0xE007F),
];

/// Characters that are written as they are, on purpose.
const NOT_ESCAPED: &[u32] = &[
    0x00A0, 0x2000, 0x200A, 0x202F, 0x205F, 0x2065, 0x3000, // spaces and a gap in the set
    0xFE00, 0xFE0F, 0xE0100, 0xE01EF, // variation selectors: emoji need them
    0x0600, 0x06DD, 0x070F, 0x2800, 0xFFFC, 0x1D173, 0x110BD, // other format characters
    0xE000, 0xF8FF, 0xFFFE, 0xFFFF, 0x10FFFF, // private use and non-characters
    0x1F600, 0x10000,
];

fn in_escape_set(code: u32) -> bool {
    ESCAPE_SET
        .iter()
        .any(|&(low, high)| (low..=high).contains(&code))
}

/// The characters of the sweep.
fn sweep() -> Vec<char> {
    let mut codes: Vec<u32> = Vec::new();
    for &(low, high) in ESCAPE_SET {
        codes.extend(low.saturating_sub(1)..=high + 1);
    }
    codes.extend(NOT_ESCAPED);
    // ASCII in full: quotes, the backslash, `=`, the space, brackets.
    codes.extend(0x20..0x7F);
    codes.extend((0..=0x10_FFFFu32).filter(|code| code % 1_000 == 7));
    codes.sort_unstable();
    codes.dedup();
    codes.into_iter().filter_map(char::from_u32).collect()
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Shared {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).expect("a sink wrote invalid UTF-8")
    }
}

/// An error that is not of xbase and prints its text as it is.
#[derive(Debug)]
struct Foreign(String);

impl fmt::Display for Foreign {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Foreign {}

/// Prints its text as it is, also as `Debug`.
struct Raw<'a>(&'a str);

impl fmt::Display for Raw<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl fmt::Debug for Raw<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// What every line must be.
fn check_line(line: &str, c: char) {
    let code = u32::from(c);
    assert!(
        line.ends_with('\n'),
        "U+{code:04X}: no line break at the end"
    );
    assert_eq!(line.matches('\n').count(), 1, "U+{code:04X}: {line:?}");
    let body = line.strip_suffix('\n').unwrap();
    assert_eq!(first_unsafe_char(body), None, "U+{code:04X}: {line:?}");
    assert!(
        !body.chars().any(|c| in_escape_set(u32::from(c))),
        "U+{code:04X}: {line:?}"
    );
    // A character outside the set is written as it is.
    if !in_escape_set(code) && c != '"' && c != '\\' {
        assert!(body.contains(c), "U+{code:04X} was escaped: {line:?}");
    }
}

/// How a text shows in a text line.
fn shown(text: &str) -> Token {
    if !text.is_empty() && text.chars().all(is_bare_char) {
        Token::bare(text)
    } else {
        Token::quoted(text)
    }
}

/// The errors of one round: an error of xbase with a frame and two
/// causes, an error converted from std, and a foreign one.
fn errors(s: &str) -> (Error, Error, Foreign) {
    let low =
        Error::invalid_input("app.c.d", s.to_string()).with_source(io::Error::other(s.to_string()));
    let own = Error::internal("app.x.y", s.to_string())
        .context(s.to_string())
        .with_attr("note", s.to_string())
        .with_source(low);
    let converted = Error::from(io::Error::other(s.to_string()));
    (own, converted, Foreign(s.to_string()))
}

#[test]
fn every_swept_character_reads_back_from_a_text_line() {
    // G71 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // G9 and E12, widened
    for c in sweep() {
        let s = format!("a{c}b");
        let (own, converted, foreign) = errors(&s);
        let raw = Raw(&s);
        let fields = [
            Field::new(&s, Value::Str(&s)),
            Field::new("d", display(&raw).into_value()),
            Field::new("g", debug(&raw).into_value()),
            Field::new("own", own.to_value()),
            Field::new("converted", converted.to_value()),
            Field::new("foreign", Value::Error(&foreign)),
            Field::new("last", c.to_value()),
        ];
        let out = Shared::default();
        let logger = Logger::new(TextSink::new(out.clone()).timestamps(false));
        logger.log(Level::Warn, &s, &raw, &fields);
        let line = out.text();
        check_line(&line, c);
        let read = parse_text_line(&line, false)
            .unwrap_or_else(|e| panic!("U+{:04X}: {e}: {line:?}", u32::from(c)));
        assert_eq!(read.level, "WARN ");
        assert_eq!(read.target, shown(&s), "{line:?}");
        assert_eq!(read.message, Token::quoted(&s), "{line:?}");
        // Exactly the seven fields, in order, each with its own text.
        let key: String = s
            .bytes()
            .map(|b| {
                if is_key_char(char::from(b)) {
                    char::from(b)
                } else {
                    '_'
                }
            })
            .collect();
        let expected = [
            (key, shown(&s)),
            ("d".to_string(), shown(&s)),
            ("g".to_string(), shown(&s)),
            // Frame, message, the cause of xbase, the cause of std.
            (
                "own".to_string(),
                Token::quoted(&format!("{s}: {s}: {s}: {s}")),
            ),
            // The text of the std error once, not twice.
            ("converted".to_string(), shown(&s)),
            ("foreign".to_string(), shown(&s)),
            ("last".to_string(), shown(&c.to_string())),
        ];
        assert_eq!(read.fields, expected, "{line:?}");
    }
}

#[test]
fn every_swept_character_reads_back_from_a_json_line() {
    // G71 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // G9, G10 and G15, widened; and the double escape of the review:
    // an error of xbase reads back as it was given.
    let string = |text: &str| Json::String(text.to_string());
    for c in sweep() {
        let s = format!("a{c}b");
        let (own, converted, foreign) = errors(&s);
        let raw = Raw(&s);
        let fields = [
            Field::new(&s, Value::Str(&s)),
            Field::new("d", display(&raw).into_value()),
            Field::new("g", debug(&raw).into_value()),
            Field::new("own", own.to_value()),
            Field::new("converted", converted.to_value()),
            Field::new("foreign", Value::Error(&foreign)),
            Field::new("last", c.to_value()),
        ];
        let out = Shared::default();
        let logger = Logger::new(JsonSink::new(out.clone()).timestamps(false));
        logger.log(Level::Warn, &s, &raw, &fields);
        let line = out.text();
        check_line(&line, c);
        let parsed = json::parse_line(&line)
            .unwrap_or_else(|e| panic!("U+{:04X}: {e}: {line:?}", u32::from(c)));
        let expected = Json::Object(vec![
            ("level".to_string(), string("warn")),
            ("target".to_string(), string(&s)),
            ("msg".to_string(), string(&s)),
            (s.clone(), string(&s)),
            ("d".to_string(), string(&s)),
            ("g".to_string(), string(&s)),
            (
                "own".to_string(),
                Json::Object(vec![
                    ("message".to_string(), string(&format!("{s}: {s}"))),
                    ("code".to_string(), string("app.x.y")),
                    ("kind".to_string(), string("internal")),
                    (
                        "causes".to_string(),
                        Json::Array(vec![string(&s), string(&s)]),
                    ),
                ]),
            ),
            (
                "converted".to_string(),
                Json::Object(vec![
                    ("message".to_string(), string(&s)),
                    ("code".to_string(), string("std.io")),
                    ("kind".to_string(), string("io")),
                    ("causes".to_string(), Json::Array(Vec::new())),
                ]),
            ),
            (
                "foreign".to_string(),
                Json::Object(vec![
                    ("message".to_string(), string(&s)),
                    ("causes".to_string(), Json::Array(Vec::new())),
                ]),
            ),
            ("last".to_string(), string(&c.to_string())),
        ]);
        assert_eq!(parsed, expected, "U+{:04X}: {line:?}", u32::from(c));
    }
}

#[test]
fn every_swept_character_is_safe_in_an_error_text() {
    // E31 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // E12, widened
    for c in sweep() {
        let code = u32::from(c);
        let s = format!("a{c}b");
        let (own, converted, _) = errors(&s);
        let echoed = xbase::error::echo(&s);
        let display = own.to_string();
        let converted_display = converted.to_string();
        for text in [&echoed, &display, &converted_display] {
            assert_eq!(first_unsafe_char(text), None, "U+{code:04X}: {text:?}");
            assert!(!text.contains('\n'));
        }
        for report in [
            format!("{own:?}"),
            format!("{own:#?}"),
            own.report().to_string(),
            format!("{converted:?}"),
        ] {
            // The only line breaks are the ones before `caused by:`.
            for (number, line) in report.split('\n').enumerate() {
                assert_eq!(first_unsafe_char(line), None, "U+{code:04X}: {report:?}");
                assert!(!line.chars().any(|c| in_escape_set(u32::from(c))));
                assert_eq!(number > 0, line.starts_with("caused by: "), "{report:?}");
            }
            assert!(!report.ends_with('\n'));
        }
        // Frame, message; then the cause of xbase and the cause of std.
        assert_eq!(format!("{own:?}").split('\n').count(), 3, "U+{code:04X}");
        assert_eq!(format!("{converted:?}").split('\n').count(), 1);
        // The stored text is never changed.
        assert_eq!(own.message(), s);
        assert_eq!(own.kind(), ErrorKind::Internal);
    }
}

#[test]
fn the_sweep_holds_what_it_says() {
    let chars = sweep();
    // Every character of the set, and both neighbours of every range.
    for &(low, high) in ESCAPE_SET {
        for code in low.saturating_sub(1)..=high + 1 {
            if let Some(c) = char::from_u32(code) {
                assert!(chars.contains(&c), "U+{code:04X}");
            }
        }
    }
    // About one in a thousand of the rest: 1 112 scalar values end in
    // 007, and the set with its neighbours adds some hundreds.
    assert!(
        chars.len() > 1_400 && chars.len() < 3_000,
        "{}",
        chars.len()
    );
    // The copy of the set in `tests/common` agrees with the one here for
    // every scalar value.
    for code in 0..=0x10_FFFFu32 {
        if let Some(c) = char::from_u32(code) {
            let found = first_unsafe_char(c.encode_utf8(&mut [0u8; 4])).is_some();
            assert_eq!(found, in_escape_set(code), "U+{code:04X}");
        }
    }
    for &code in NOT_ESCAPED {
        assert!(!in_escape_set(code), "U+{code:04X}");
    }
}
