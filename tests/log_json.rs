// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! JSON lines: the format, escaping, keys, values and times. Catalogue
//! 7.9 of the proposal, the JSON side of G8 to G22, G49, G50, and
//! property 9 of 8.4.
//!
//! Every line made here goes through the strict JSON checker of
//! `tests/common`, which also refuses a key that is there twice (G15).

mod common;

use std::collections::HashSet;
use std::error::Error as StdError;
use std::fmt;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::json::{self, Json};
use common::{Rng, first_unsafe_char};
use xbase::log::{Field, JsonSink, Level, LevelFilter, Logger, MemorySink, ToValue, Value};

// ---------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------

/// A writer whose bytes can be read back.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Shared {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).expect("a sink wrote invalid UTF-8")
    }
}

/// What every line must be: one line, valid JSON with no key twice, no
/// raw unsafe character, not too long. Gives the parsed object.
fn check_line(line: &str) -> Json {
    assert!(line.ends_with('\n'), "no line break at the end: {line:?}");
    assert_eq!(
        line.matches('\n').count(),
        1,
        "more than one line: {line:?}"
    );
    let body = line.strip_suffix('\n').unwrap();
    assert_eq!(
        first_unsafe_char(body),
        None,
        "raw unsafe character in {line:?}"
    );
    assert!(line.len() <= 65_536, "line of {} bytes", line.len());
    json::parse_line(line).unwrap_or_else(|e| panic!("{e}: {line:?}"))
}

/// One record through a `JsonSink` set up by `setup`: the raw output
/// and what it parses to.
fn json_with(
    setup: impl FnOnce(JsonSink) -> JsonSink,
    level: Level,
    target: &str,
    message: &dyn fmt::Display,
    fields: &[Field<'_>],
) -> (String, Json) {
    let out = Shared::default();
    let sink = setup(JsonSink::new(out.clone()));
    let logger = Logger::new(sink).with_level(LevelFilter::Trace);
    logger.log(level, target, message, fields);
    let line = out.text();
    let parsed = check_line(&line);
    (line, parsed)
}

/// One record at `Info` with target `t`, no time: the raw output.
fn line_of(message: &dyn fmt::Display, fields: &[Field<'_>]) -> String {
    json_with(|s| s.timestamps(false), Level::Info, "t", message, fields).0
}

/// The same, parsed.
fn object_of(message: &dyn fmt::Display, fields: &[Field<'_>]) -> Json {
    json_with(|s| s.timestamps(false), Level::Info, "t", message, fields).1
}

/// The members of a line after `level`, `target` and `msg`, as JSON
/// source, for records with message `m`.
fn fields_of(fields: &[Field<'_>]) -> String {
    let line = line_of(&"m", fields);
    let start = "{\"level\":\"info\",\"target\":\"t\",\"msg\":\"m\"";
    let rest = line
        .strip_prefix(start)
        .unwrap_or_else(|| panic!("unexpected start: {line:?}"));
    let rest = rest.strip_suffix("}\n").unwrap();
    rest.strip_prefix(',').unwrap_or(rest).to_string()
}

fn string(text: &str) -> Json {
    Json::String(text.to_string())
}

fn number(text: &str) -> Json {
    Json::Number(text.to_string())
}

fn strings(texts: &[&str]) -> Json {
    Json::Array(texts.iter().map(|t| string(t)).collect())
}

fn object(members: &[(&str, Json)]) -> Json {
    Json::Object(
        members
            .iter()
            .map(|(key, value)| (key.to_string(), value.clone()))
            .collect(),
    )
}

/// A value that writes its text as it is, also as `Debug`.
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

/// An error that is not from xbase: its text is not escaped by anyone
/// before the sink.
#[derive(Debug)]
struct Foreign {
    text: String,
    cause: Option<Box<Foreign>>,
}

impl Foreign {
    fn chain(texts: &[&str]) -> Foreign {
        let mut error: Option<Foreign> = None;
        for text in texts.iter().rev() {
            error = Some(Foreign {
                text: text.to_string(),
                cause: error.map(Box::new),
            });
        }
        error.expect("an empty chain")
    }
}

impl fmt::Display for Foreign {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl StdError for Foreign {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.cause
            .as_deref()
            .map(|c| c as &(dyn StdError + 'static))
    }
}

/// An error that is its own cause.
#[derive(Debug)]
struct Looping;

impl fmt::Display for Looping {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("round")
    }
}

impl StdError for Looping {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(self)
    }
}

/// A clock, as a sink takes it.
type Clock = fn() -> SystemTime;

fn fixed() -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(1_795_275_362_123)
}

/// Every character of the escape set, as `tests/common` knows it.
fn escape_set() -> Vec<char> {
    let set: Vec<char> = (0..=0x10_FFFFu32)
        .filter_map(char::from_u32)
        .filter(|c| first_unsafe_char(c.encode_utf8(&mut [0u8; 4])).is_some())
        .collect();
    assert!(set.len() >= 200, "the escape set shrank to {}", set.len());
    set
}

/// Cuts `text` to at most `max` bytes, on a character border.
fn floor(text: &str, max: usize) -> &str {
    let mut at = max.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    &text[..at]
}

/// The keys a JSON line shows for fields with these names: cut, then
/// made unique. Written apart from the library, the slow obvious way.
fn expected_keys(raws: &[String]) -> Vec<String> {
    let mut taken: HashSet<String> = ["ts", "level", "target", "msg", "fields_dropped"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut keys = Vec::new();
    for raw in raws {
        let mut base = floor(raw, 64).to_string();
        if base.is_empty() {
            base.push('_');
        }
        let mut key = base.clone();
        let mut number = 1;
        while taken.contains(&key) {
            number += 1;
            let suffix = format!("_{number}");
            key = format!("{}{suffix}", floor(&base, 64 - suffix.len()));
        }
        taken.insert(key.clone());
        keys.push(key);
    }
    keys
}

// ---------------------------------------------------------------------
// The format
// ---------------------------------------------------------------------

#[test]
fn the_line_of_the_plan() {
    let (line, parsed) = json_with(
        |s| s.clock(fixed),
        Level::Warn,
        "audit",
        &"login failed",
        &[
            Field::new("user", "alice".to_value()),
            Field::new("tries", 3.to_value()),
            Field::new("note", "two words".to_value()),
        ],
    );
    assert_eq!(
        line,
        "{\"ts\":\"2026-11-21T15:36:02.123Z\",\"level\":\"warn\",\"target\":\"audit\",\
         \"msg\":\"login failed\",\"user\":\"alice\",\"tries\":3,\"note\":\"two words\"}\n"
    );
    assert_eq!(
        parsed.keys(),
        ["ts", "level", "target", "msg", "user", "tries", "note"]
    );
}

#[test]
fn the_level_is_in_lower_case() {
    let expected = [
        (Level::Trace, "trace"),
        (Level::Debug, "debug"),
        (Level::Info, "info"),
        (Level::Warn, "warn"),
        (Level::Error, "error"),
    ];
    for (level, word) in expected {
        let (line, _) = json_with(|s| s.timestamps(false), level, "t", &"m", &[]);
        assert_eq!(
            line,
            format!("{{\"level\":\"{word}\",\"target\":\"t\",\"msg\":\"m\"}}\n")
        );
    }
}

#[test]
fn empty_parts_still_give_a_well_formed_line() {
    let (line, _) = json_with(|s| s.timestamps(false), Level::Info, "", &"", &[]);
    assert_eq!(line, "{\"level\":\"info\",\"target\":\"\",\"msg\":\"\"}\n");
}

#[test]
fn the_memory_sink_keeps_the_line_of_the_plan() {
    let sink = MemorySink::json();
    let logger = Logger::new(sink.clone());
    logger.log(
        Level::Info,
        "mylib",
        &"done",
        &[Field::new("count", 2.to_value())],
    );
    assert_eq!(
        sink.lines(),
        [r#"{"level":"info","target":"mylib","msg":"done","count":2}"#]
    );
    for line in sink.lines() {
        check_line(&format!("{line}\n"));
    }
}

// ---------------------------------------------------------------------
// Escaping and injection
// ---------------------------------------------------------------------

#[test]
fn a_line_break_in_the_message_stays_on_one_line() {
    // G8
    let (line, parsed) = json_with(|s| s.timestamps(false), Level::Info, "t", &"a\nb", &[]);
    // The source has a backslash and an `n`; a parser reads two lines.
    assert_eq!(
        line,
        "{\"level\":\"info\",\"target\":\"t\",\"msg\":\"a\\nb\"}\n"
    );
    assert_eq!(parsed.get("msg"), Some(&string("a\nb")));
}

#[test]
fn the_named_hostile_characters_never_reach_a_line_raw() {
    // G9
    let hostile = [
        '\r',
        '\n',
        '\t',
        '\0',
        '\u{1b}',
        '\u{07}',
        '\u{7f}',
        '\u{85}',
        '\u{9b}',
        '\u{2028}',
        '\u{2029}',
        '\u{202e}',
        '\u{2066}',
        '\u{200b}',
        '\u{feff}',
        '\u{e0001}',
    ];
    for c in hostile {
        every_place_is_escaped(c);
    }
}

#[test]
fn every_character_of_the_escape_set_is_escaped_in_every_place() {
    for c in escape_set() {
        every_place_is_escaped(c);
    }
}

/// Puts `c` into the message, the target, a key, a text value, a
/// `Display` value, a `Debug` value and the text of two errors, and
/// checks the line and what it reads back as.
fn every_place_is_escaped(c: char) {
    let s = format!("a{c}b");
    let own = xbase::Error::internal("app.x.y", s.clone());
    let foreign = Foreign::chain(&[&s, &s]);
    let raw = Raw(&s);
    let fields = [
        Field::new(&s, Value::Str(&s)),
        Field::new("d", Value::Display(&raw)),
        Field::new("g", Value::Debug(&raw)),
        Field::new("own", own.to_value()),
        Field::new("foreign", Value::Error(&foreign)),
    ];
    let (_, parsed) = json_with(|j| j.timestamps(false), Level::Info, &s, &raw, &fields);
    // `json_with` has checked: one line, valid JSON, nothing raw.
    let expected = object(&[
        ("level", string("info")),
        ("target", string(&s)),
        ("msg", string(&s)),
        (&s, string(&s)),
        ("d", string(&s)),
        ("g", string(&s)),
        (
            "own",
            object(&[
                // The stored message comes back as it was given: the
                // line escapes it once, not on top of the escapes of
                // the error's own `Display` (the double escape of the
                // wave 1 review).
                ("message", string(&s)),
                ("code", string("app.x.y")),
                ("kind", string("internal")),
                ("causes", strings(&[])),
            ]),
        ),
        (
            "foreign",
            object(&[("message", string(&s)), ("causes", strings(&[&s]))]),
        ),
    ]);
    assert_eq!(parsed, expected, "U+{:04X}", u32::from(c));
}

#[test]
fn control_characters_use_the_escapes_of_json() {
    let line = line_of(&"\u{8}\u{c}\n\r\t\u{0}\u{1f}\u{7f}\u{2028}\u{e0001}", &[]);
    assert_eq!(
        line,
        "{\"level\":\"info\",\"target\":\"t\",\
         \"msg\":\"\\b\\f\\n\\r\\t\\u0000\\u001f\\u007f\\u2028\\udb40\\udc01\"}\n"
    );
}

#[test]
fn quotes_and_backslashes_are_escaped() {
    // G10
    let message = "say \"hi\" \\ bye";
    let value = "a\"b\\c";
    let (line, parsed) = json_with(
        |s| s.timestamps(false),
        Level::Info,
        "t\"\\",
        &message,
        &[
            Field::new("v", value.to_value()),
            Field::new("k\"\\", value.to_value()),
        ],
    );
    assert_eq!(
        line,
        "{\"level\":\"info\",\"target\":\"t\\\"\\\\\",\"msg\":\"say \\\"hi\\\" \\\\ bye\",\
         \"v\":\"a\\\"b\\\\c\",\"k\\\"\\\\\":\"a\\\"b\\\\c\"}\n"
    );
    assert_eq!(parsed.get("target"), Some(&string("t\"\\")));
    assert_eq!(parsed.get("msg"), Some(&string(message)));
    assert_eq!(parsed.get("v"), Some(&string(value)));
    assert_eq!(parsed.get("k\"\\"), Some(&string(value)));
    // A text that ends in a backslash cannot swallow its closing quote.
    let parsed = object_of(
        &"m\\",
        &[
            Field::new("v", "x\\".to_value()),
            Field::new("w", 1.to_value()),
        ],
    );
    assert_eq!(parsed.get("msg"), Some(&string("m\\")));
    assert_eq!(parsed.get("v"), Some(&string("x\\")));
    assert_eq!(parsed.get("w"), Some(&number("1")));
}

#[test]
fn structure_cannot_be_injected() {
    let attacks = [
        "\"}{\"level\":\"error\"",
        "\",\"level\":\"error\",\"x\":\"",
        "\"}\n{\"level\":\"error\",\"msg\":\"second record\"}",
        "\\\",\"admin\":true,\"x\":\"",
        "\\",
        "\"",
        "\\u0022",
        "]}",
        "{\"a\":[",
        "\u{2028}{\"level\":\"error\"}",
        "done user=admin",
        "\u{1b}[2K\u{1b}[1A",
        "[redacted]",
    ];
    for attack in attacks {
        let raw = Raw(attack);
        let error = Foreign::chain(&[attack, attack]);
        let fields = [
            Field::new("s", Value::Str(attack)),
            Field::new("d", Value::Display(&raw)),
            Field::new("g", Value::Debug(&raw)),
            Field::new("e", Value::Error(&error)),
            Field::new(attack, Value::Bool(true)),
            Field::new("real", 1.to_value()),
        ];
        let (_, parsed) = json_with(|s| s.timestamps(false), Level::Info, attack, &raw, &fields);
        let expected = object(&[
            ("level", string("info")),
            ("target", string(attack)),
            ("msg", string(attack)),
            ("s", string(attack)),
            ("d", string(attack)),
            ("g", string(attack)),
            (
                "e",
                object(&[("message", string(attack)), ("causes", strings(&[attack]))]),
            ),
            (attack, Json::Bool(true)),
            ("real", number("1")),
        ]);
        assert_eq!(parsed, expected, "{attack:?}");
    }
}

#[test]
fn keys_are_kept_escaped_and_cut() {
    // G13
    let v = || 1.to_value();
    // A JSON key is a string: it is kept as it is, and escaped.
    assert_eq!(fields_of(&[Field::new("user id", v())]), "\"user id\":1");
    assert_eq!(fields_of(&[Field::new("a=b", v())]), "\"a=b\":1");
    assert_eq!(fields_of(&[Field::new("é", v())]), "\"é\":1");
    assert_eq!(
        fields_of(&[Field::new("a\"b\\c\nd", v())]),
        "\"a\\\"b\\\\c\\nd\":1"
    );
    // An empty key is `_`, as in a text line.
    assert_eq!(fields_of(&[Field::new("", v())]), "\"_\":1");
    // Cut at 64 bytes, on a character border.
    let long = "k".repeat(100);
    assert_eq!(
        fields_of(&[Field::new(&long, v())]),
        format!("\"{}\":1", "k".repeat(64))
    );
    let wide = "é".repeat(40);
    assert_eq!(
        fields_of(&[Field::new(&wide, v())]),
        format!("\"{}\":1", "é".repeat(32))
    );
    let odd = format!("a{}", "é".repeat(40));
    assert_eq!(
        fields_of(&[Field::new(&odd, v())]),
        format!("\"a{}\":1", "é".repeat(31))
    );
    let four = "\u{1f600}".repeat(17);
    assert_eq!(
        fields_of(&[Field::new(&four, v())]),
        format!("\"{}\":1", "\u{1f600}".repeat(16))
    );
    // The cut counts the key before escaping: 64 control characters stay.
    let controls = "\u{1}".repeat(65);
    assert_eq!(
        fields_of(&[Field::new(&controls, v())]),
        format!("\"{}\":1", "\\u0001".repeat(64))
    );
    // The exact length, at the cap and around it, and for a key that
    // is renamed: the number is inside the 64 bytes. (The edge-case
    // audit found that a cap of 65 on a renamed key passed this test.)
    for length in [63usize, 64, 65, 100] {
        let key = "k".repeat(length);
        let rest = fields_of(&[Field::new(&key, v()), Field::new(&key, v())]);
        let (first, second) = rest.split_once(',').unwrap();
        let first = first
            .strip_suffix("\":1")
            .unwrap()
            .strip_prefix('"')
            .unwrap();
        let second = second
            .strip_suffix("\":1")
            .unwrap()
            .strip_prefix('"')
            .unwrap();
        assert_eq!(first.len(), length.min(64), "{length}");
        assert_eq!(first, "k".repeat(length.min(64)));
        assert_eq!(second.len(), (length + 2).min(64), "{length}");
        assert_eq!(second, format!("{}_2", "k".repeat(length.min(62))));
    }
}

#[test]
fn reserved_and_repeated_keys_are_renamed() {
    // G14
    let v = || 1.to_value();
    let rest = fields_of(&[
        Field::new("level", v()),
        Field::new("msg", v()),
        Field::new("ts", v()),
        Field::new("target", v()),
    ]);
    assert_eq!(rest, "\"level_2\":1,\"msg_2\":1,\"ts_2\":1,\"target_2\":1");
    let rest = fields_of(&[
        Field::new("k", v()),
        Field::new("k", v()),
        Field::new("k", v()),
    ]);
    assert_eq!(rest, "\"k\":1,\"k_2\":1,\"k_3\":1");
    // A field that is really named `k_2` after two `k`.
    let rest = fields_of(&[
        Field::new("k", v()),
        Field::new("k", v()),
        Field::new("k_2", v()),
    ]);
    assert_eq!(rest, "\"k\":1,\"k_2\":1,\"k_2_2\":1");
    let rest = fields_of(&[
        Field::new("k_2", v()),
        Field::new("k", v()),
        Field::new("k", v()),
    ]);
    assert_eq!(rest, "\"k_2\":1,\"k\":1,\"k_3\":1");
    // The new name must not be a reserved one either.
    let rest = fields_of(&[Field::new("level_2", v()), Field::new("level", v())]);
    assert_eq!(rest, "\"level_2\":1,\"level_3\":1");
    let rest = fields_of(&[Field::new("fields_dropped", v())]);
    assert_eq!(rest, "\"fields_dropped_2\":1");
    // Keys that need escaping are compared as the keys they are.
    let rest = fields_of(&[
        Field::new("a\nb", v()),
        Field::new("a\nb", v()),
        Field::new("a\\nb", v()),
        Field::new("a\u{0}", v()),
        Field::new("a\u{0}", v()),
    ]);
    assert_eq!(
        rest,
        "\"a\\nb\":1,\"a\\nb_2\":1,\"a\\\\nb\":1,\"a\\u0000\":1,\"a\\u0000_2\":1"
    );
    // Two ways to write the same letter are two keys: no parser joins them.
    let rest = fields_of(&[Field::new("\u{e9}", v()), Field::new("e\u{301}", v())]);
    assert_eq!(rest, "\"\u{e9}\":1,\"e\u{301}\":1");
    // Two empty keys, and a key that is `_` already.
    let rest = fields_of(&[
        Field::new("", v()),
        Field::new("", v()),
        Field::new("_", v()),
    ]);
    assert_eq!(rest, "\"_\":1,\"__2\":1,\"__3\":1");
    // Case matters.
    assert_eq!(fields_of(&[Field::new("Level", v())]), "\"Level\":1");
    // With the time on, `ts` is the time and the field is `ts_2`.
    let (_, parsed) = json_with(
        |s| s.clock(fixed),
        Level::Info,
        "t",
        &"m",
        &[
            Field::new("ts", "fake".to_value()),
            Field::new("level", "error".to_value()),
        ],
    );
    assert_eq!(
        parsed.keys(),
        ["ts", "level", "target", "msg", "ts_2", "level_2"]
    );
    assert_eq!(parsed.get("ts"), Some(&string("2026-11-21T15:36:02.123Z")));
    assert_eq!(parsed.get("level"), Some(&string("info")));
}

#[test]
fn a_renamed_key_stays_inside_64_bytes() {
    let long = "é".repeat(32);
    let rest = fields_of(&[
        Field::new(&long, 1.to_value()),
        Field::new(&long, 2.to_value()),
        Field::new(&long, 3.to_value()),
    ]);
    let cut = "é".repeat(31);
    assert_eq!(rest, format!("\"{long}\":1,\"{cut}_2\":2,\"{cut}_3\":3"));
    // A character that would be split by the cut goes whole.
    let odd = format!("a{}", "é".repeat(31));
    let rest = fields_of(&[
        Field::new(&odd, 1.to_value()),
        Field::new(&odd, 2.to_value()),
    ]);
    assert_eq!(rest, format!("\"{odd}\":1,\"a{}_2\":2", "é".repeat(30)));
}

#[test]
fn no_line_has_a_key_twice() {
    // G15
    let names = [
        "k",
        "k",
        "k_2",
        "k_2",
        "k_3",
        "level",
        "level_2",
        "msg",
        "ts",
        "target",
        "",
        "",
        "_",
        "__2",
        "a\"b",
        "a\"b",
        "a\\\"b",
        "\u{0}",
        "\u{0}",
        "\\u0000",
        "fields_dropped",
        "fields_dropped",
        "K",
        "k ",
    ];
    let fields: Vec<Field<'_>> = names.iter().map(|n| Field::new(n, Value::Null)).collect();
    // `json_with` runs the checker, which refuses a second use of a key.
    let (_, parsed) = json_with(|s| s.clock(fixed), Level::Info, "t", &"m", &fields);
    let keys = parsed.keys();
    assert_eq!(keys.len(), 4 + names.len());
    let unique: HashSet<&str> = keys.iter().copied().collect();
    assert_eq!(unique.len(), keys.len());
    let owned: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    assert_eq!(keys[4..], expected_keys(&owned));
}

#[test]
fn text_outside_the_basic_plane_is_passed_through() {
    // G16
    let line = line_of(
        &"done \u{1f600}",
        &[Field::new("mood", "\u{1f600}\u{1f512}".to_value())],
    );
    assert_eq!(
        line,
        "{\"level\":\"info\",\"target\":\"t\",\"msg\":\"done \u{1f600}\",\
         \"mood\":\"\u{1f600}\u{1f512}\"}\n"
    );
    assert!(!line.contains("\\u"));
    let parsed = object_of(
        &"é中",
        &[Field::new("\u{1f600}", "\u{10000}\u{10ffff}".to_value())],
    );
    assert_eq!(parsed.get("msg"), Some(&string("é中")));
    assert_eq!(
        parsed.get("\u{1f600}"),
        Some(&string("\u{10000}\u{10ffff}"))
    );
}

// ---------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------

#[test]
fn numbers_are_json_numbers() {
    // G17
    let fields = [
        Field::new("a", i64::MIN.to_value()),
        Field::new("b", i64::MAX.to_value()),
        Field::new("c", u64::MAX.to_value()),
        Field::new("d", 0.to_value()),
        Field::new("e", (-0.0f64).to_value()),
        Field::new("f", 0.1f64.to_value()),
        Field::new("g", 1e300f64.to_value()),
        Field::new("h", 5e-324f64.to_value()),
        Field::new("i", f64::MAX.to_value()),
        Field::new("j", f64::MIN.to_value()),
        Field::new("k", 1.0f64.to_value()),
        Field::new("l", 1.5f32.to_value()),
        Field::new("m", usize::MAX.to_value()),
        Field::new("n", (-7i8).to_value()),
    ];
    assert_eq!(
        fields_of(&fields),
        "\"a\":-9223372036854775808,\"b\":9223372036854775807,\"c\":18446744073709551615,\
         \"d\":0,\"e\":-0.0,\"f\":0.1,\"g\":1e300,\"h\":5e-324,\"i\":1.7976931348623157e308,\
         \"j\":-1.7976931348623157e308,\"k\":1.0,\"l\":1.5,\"m\":18446744073709551615,\"n\":-7"
    );
    let parsed = object_of(&"m", &fields);
    assert_eq!(parsed.get("a").unwrap().as_i64(), Some(i64::MIN));
    assert_eq!(parsed.get("b").unwrap().as_i64(), Some(i64::MAX));
    assert_eq!(parsed.get("c").unwrap().as_u64(), Some(u64::MAX));
    assert_eq!(
        parsed.get("e").unwrap().as_f64().map(f64::to_bits),
        Some((-0.0f64).to_bits())
    );
    assert_eq!(parsed.get("h").unwrap().as_f64(), Some(5e-324));
    assert_eq!(parsed.get("i").unwrap().as_f64(), Some(f64::MAX));
}

#[test]
fn every_kind_of_float_reads_back_as_itself() {
    let mut rng = Rng::new(common::DEFAULT_SEED);
    for _ in 0..common::DEFAULT_CASES {
        let x = f64::from_bits(rng.next_u64());
        let parsed = object_of(&"m", &[Field::new("x", x.to_value())]);
        let value = parsed.get("x").unwrap();
        if x.is_finite() {
            assert_eq!(value.as_f64().map(f64::to_bits), Some(x.to_bits()), "{x:?}");
        } else {
            assert!(value.as_str().is_some(), "{x:?}");
        }
    }
}

#[test]
fn floats_that_are_not_numbers_are_strings() {
    // G18
    let rest = fields_of(&[
        Field::new("a", f64::NAN.to_value()),
        Field::new("b", f64::INFINITY.to_value()),
        Field::new("c", f64::NEG_INFINITY.to_value()),
        Field::new("d", (-f64::NAN).to_value()),
        Field::new("e", f32::NAN.to_value()),
        Field::new("f", f32::NEG_INFINITY.to_value()),
    ]);
    assert_eq!(
        rest,
        "\"a\":\"NaN\",\"b\":\"inf\",\"c\":\"-inf\",\"d\":\"NaN\",\"e\":\"NaN\",\"f\":\"-inf\""
    );
}

#[test]
fn null_booleans_and_text() {
    let addr = std::net::Ipv4Addr::LOCALHOST;
    let list = vec![1, 2];
    let rest = fields_of(&[
        Field::new("a", None::<i32>.to_value()),
        Field::new("b", true.to_value()),
        Field::new("c", false.to_value()),
        Field::new("d", Some("x").to_value()),
        Field::new("e", "".to_value()),
        Field::new("f", "null".to_value()),
        Field::new("g", "1".to_value()),
        Field::new("addr", Value::Display(&addr)),
        Field::new("ch", 'x'.to_value()),
        Field::new("list", Value::Debug(&list)),
        Field::new("r", xbase::log::redacted()),
    ]);
    assert_eq!(
        rest,
        "\"a\":null,\"b\":true,\"c\":false,\"d\":\"x\",\"e\":\"\",\"f\":\"null\",\"g\":\"1\",\
         \"addr\":\"127.0.0.1\",\"ch\":\"x\",\"list\":\"[1, 2]\",\"r\":\"[redacted]\""
    );
}

#[test]
fn bytes_are_lower_case_hex() {
    // G20
    assert_eq!(
        fields_of(&[Field::new("b", Value::Bytes(&[]))]),
        "\"b\":\"\""
    );
    assert_eq!(
        fields_of(&[Field::new("b", Value::Bytes(&[0, 255]))]),
        "\"b\":\"00ff\""
    );
    let all: Vec<u8> = (0..=255).collect();
    let hex: String = all.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        fields_of(&[Field::new("b", Value::Bytes(&all))]),
        format!("\"b\":\"{hex}\"")
    );
    // 10 000 bytes are 20 000 hex digits: cut at the value cap of 2 048.
    let big = vec![0xABu8; 10_000];
    assert_eq!(
        fields_of(&[Field::new("b", Value::Bytes(&big))]),
        format!("\"b\":\"{}…[cut]\"", "ab".repeat(1_024))
    );
}

#[test]
fn an_error_is_an_object() {
    // G21
    let root = std::io::Error::other("the disk is gone");
    let middle = xbase::Error::internal("app.store.failed", "saving failed").with_source(root);
    let top = xbase::Error::invalid_input("app.request.bad", "request refused")
        .with_source(middle)
        .context("handling /save");
    assert_eq!(
        fields_of(&[Field::new("error", top.to_value())]),
        "\"error\":{\"message\":\"handling /save: request refused\",\
         \"code\":\"app.request.bad\",\"kind\":\"invalid_input\",\
         \"causes\":[\"saving failed\",\"the disk is gone\"]}"
    );
    // An error from elsewhere: no code and no kind.
    let plain = std::io::Error::other("no route");
    assert_eq!(
        fields_of(&[Field::new("error", Value::Error(&plain))]),
        "\"error\":{\"message\":\"no route\",\"causes\":[]}"
    );
    // An error of xbase without a cause.
    let alone = xbase::Error::unsupported("app.a.b", "not here");
    assert_eq!(
        fields_of(&[Field::new("error", alone.to_value())]),
        "\"error\":{\"message\":\"not here\",\"code\":\"app.a.b\",\"kind\":\"unsupported\",\
         \"causes\":[]}"
    );
    // Only the error itself gets a code; an xbase cause is one more text.
    let outer = Foreign {
        text: "outer".to_string(),
        cause: None,
    };
    let wrapped = xbase::Error::internal("app.a.b", "inner").with_source(outer);
    let parsed = object_of(&"m", &[Field::new("error", wrapped.to_value())]);
    assert_eq!(
        parsed.get("error").unwrap().keys(),
        ["message", "code", "kind", "causes"]
    );
    // A cause that points back at itself: the walk stops after 32 causes.
    let parsed = object_of(&"m", &[Field::new("error", Value::Error(&Looping))]);
    let error = parsed.get("error").unwrap();
    assert_eq!(error.get("message"), Some(&string("round")));
    assert_eq!(error.get("causes"), Some(&strings(&["round"; 32])));
}

#[test]
fn a_long_chain_of_causes_is_walked_32_deep() {
    let texts: Vec<String> = (0..100).map(|n| format!("e{n}")).collect();
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    let error = Foreign::chain(&refs);
    let parsed = object_of(&"m", &[Field::new("error", Value::Error(&error))]);
    let error = parsed.get("error").unwrap();
    assert_eq!(error.get("message"), Some(&string("e0")));
    assert_eq!(error.get("causes"), Some(&strings(&refs[1..33])));
}

/// Writes `self.0`, then fails.
struct Failing(&'static str);

impl fmt::Display for Failing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)?;
        Err(fmt::Error)
    }
}

impl fmt::Debug for Failing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl StdError for Failing {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        static CAUSE: Failing = Failing("cause");
        if self.0 == "top" { Some(&CAUSE) } else { None }
    }
}

#[test]
fn a_value_that_fails_to_print_is_marked_and_the_record_is_written() {
    // G22
    let rest = fields_of(&[
        Field::new("a", Value::Display(&Failing("partial"))),
        Field::new("b", Value::Debug(&Failing(""))),
        Field::new("c", Value::Error(&Failing("top"))),
        Field::new("after", 1.to_value()),
    ]);
    assert_eq!(
        rest,
        "\"a\":\"partial[format error]\",\"b\":\"[format error]\",\
         \"c\":{\"message\":\"top[format error]\",\"causes\":[\"cause[format error]\"]},\
         \"after\":1"
    );
    // The same for a message.
    let line = line_of(&Failing("so far"), &[Field::new("after", 1.to_value())]);
    assert_eq!(
        line,
        "{\"level\":\"info\",\"target\":\"t\",\"msg\":\"so far[format error]\",\"after\":1}\n"
    );
}

// ---------------------------------------------------------------------
// Times
// ---------------------------------------------------------------------

#[test]
fn without_timestamps_there_is_no_ts() {
    // G49
    let (line, parsed) = json_with(|s| s.timestamps(false), Level::Info, "app", &"m", &[]);
    assert_eq!(
        line,
        "{\"level\":\"info\",\"target\":\"app\",\"msg\":\"m\"}\n"
    );
    assert_eq!(parsed.get("ts"), None);
    // Also when a clock was set.
    let (_, parsed) = json_with(
        |s| s.clock(fixed).timestamps(false),
        Level::Info,
        "app",
        &"m",
        &[],
    );
    assert_eq!(parsed.keys(), ["level", "target", "msg"]);
    // `MemorySink` never writes the time.
    let sink = MemorySink::json();
    Logger::new(sink.clone()).log(Level::Info, "app", &"m", &[]);
    assert_eq!(
        sink.lines(),
        ["{\"level\":\"info\",\"target\":\"app\",\"msg\":\"m\"}"]
    );
}

#[test]
fn a_fixed_clock_gives_the_time_of_the_line() {
    // G50
    let (_, parsed) = json_with(|s| s.clock(fixed), Level::Info, "app", &"m", &[]);
    assert_eq!(parsed.keys(), ["ts", "level", "target", "msg"]);
    assert_eq!(parsed.get("ts"), Some(&string("2026-11-21T15:36:02.123Z")));
    let clocks: [(Clock, &str); 5] = [
        (|| UNIX_EPOCH, "1970-01-01T00:00:00.000Z"),
        (
            || UNIX_EPOCH - Duration::from_millis(1),
            "1969-12-31T23:59:59.999Z",
        ),
        (
            || UNIX_EPOCH + Duration::from_secs(1_709_164_800),
            "2024-02-29T00:00:00.000Z",
        ),
        (
            || UNIX_EPOCH + Duration::from_secs(253_402_300_800),
            "9999-12-31T23:59:59.999Z",
        ),
        (
            || UNIX_EPOCH - Duration::from_secs(62_167_219_201),
            "0000-01-01T00:00:00.000Z",
        ),
    ];
    for (clock, stamp) in clocks {
        let (_, parsed) = json_with(|s| s.clock(clock), Level::Info, "app", &"m", &[]);
        assert_eq!(parsed.get("ts"), Some(&string(stamp)));
        assert_eq!(stamp.len(), 24);
    }
}

#[test]
fn without_a_clock_the_line_shows_when_the_record_was_made() {
    let (_, parsed) = json_with(|s| s, Level::Info, "app", &"m", &[]);
    let stamp = parsed.get("ts").unwrap().as_str().unwrap();
    let shape: String = stamp
        .chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect();
    assert_eq!(shape, "0000-00-00T00:00:00.000Z");
    // This test was written in 2026; the clock of the machine is later.
    assert!(stamp > "2026-01-01T00:00:00.000Z", "{stamp}");
}

// ---------------------------------------------------------------------
// Property 9 of 8.4
// ---------------------------------------------------------------------

/// One random value, kept so that it can be borrowed as a `Value`.
enum Kept {
    Null,
    Bool(bool),
    I64(i64),
    U64(u64),
    F64(f64),
    Str(String),
    Bytes(Vec<u8>),
    Display(String),
    Debug(String),
    OwnError(xbase::Error),
    ForeignError(Foreign),
    Redacted,
}

impl Kept {
    fn random(rng: &mut Rng) -> Kept {
        match rng.below(12) {
            0 => Kept::Null,
            1 => Kept::Bool(rng.bool()),
            2 => Kept::I64(rng.next_u64() as i64),
            3 => Kept::U64(rng.next_u64()),
            4 => Kept::F64(match rng.below(6) {
                0 => f64::NAN,
                1 => f64::INFINITY,
                2 => f64::NEG_INFINITY,
                3 => -0.0,
                _ => f64::from_bits(rng.next_u64()),
            }),
            5 => Kept::Str(rng.string(80)),
            6 => {
                let len = rng.range(0, 40);
                Kept::Bytes(rng.bytes(len))
            }
            7 => Kept::Display(rng.string(80)),
            8 => Kept::Debug(rng.string(80)),
            9 => Kept::OwnError(
                xbase::Error::internal("app.x.y", rng.string(40))
                    .with_source(Foreign::chain(&[&rng.string(20)])),
            ),
            10 => {
                let (a, b) = (rng.string(40), rng.string(40));
                Kept::ForeignError(Foreign::chain(&[&a, &b]))
            }
            _ => Kept::Redacted,
        }
    }

    fn value(&self) -> Value<'_> {
        match self {
            Kept::Null => Value::Null,
            Kept::Bool(b) => Value::Bool(*b),
            Kept::I64(n) => Value::I64(*n),
            Kept::U64(n) => Value::U64(*n),
            Kept::F64(x) => Value::F64(*x),
            Kept::Str(s) => Value::Str(s),
            Kept::Bytes(b) => Value::Bytes(b),
            Kept::Display(s) => Value::Display(s),
            Kept::Debug(s) => Value::Debug(s),
            Kept::OwnError(e) => Value::Error(e),
            Kept::ForeignError(e) => Value::Error(e),
            Kept::Redacted => Value::Redacted,
        }
    }

    /// What a JSON line must hold for the value.
    fn expected(&self) -> Json {
        match self {
            Kept::Null => Json::Null,
            Kept::Bool(b) => Json::Bool(*b),
            Kept::I64(n) => number(&n.to_string()),
            Kept::U64(n) => number(&n.to_string()),
            Kept::F64(x) if x.is_finite() => number(&format!("{x:?}")),
            Kept::F64(x) => string(&format!("{x:?}")),
            Kept::Str(s) | Kept::Display(s) => string(s),
            Kept::Bytes(b) => string(&b.iter().map(|b| format!("{b:02x}")).collect::<String>()),
            Kept::Debug(s) => string(&format!("{s:?}")),
            Kept::OwnError(e) => {
                let cause = e.chain().nth(1).unwrap().to_string();
                object(&[
                    ("message", string(e.message())),
                    ("code", string(e.code())),
                    ("kind", string(e.kind().as_str())),
                    ("causes", strings(&[&cause])),
                ])
            }
            Kept::ForeignError(e) => object(&[
                ("message", string(&e.text)),
                ("causes", strings(&[&e.cause.as_ref().unwrap().text])),
            ]),
            Kept::Redacted => string("[redacted]"),
        }
    }
}

/// The redaction rule, written apart from the library.
fn hidden_by_key(key: &str) -> bool {
    // Finding B11 of the wave 1 review: the separators are taken out,
    // of the key and of the words, so camel case is caught too.
    let folded = key.to_lowercase().replace(['-', '.', ' ', '_'], "");
    [
        "password",
        "passwd",
        "secret",
        "token",
        "authorization",
        "api_key",
        "apikey",
        "cookie",
        "credential",
        "private_key",
        "session",
    ]
    .iter()
    .any(|word| folded.contains(&word.replace('_', "")))
}

fn random_key(rng: &mut Rng) -> String {
    match rng.below(8) {
        0 => (*rng.pick(&[
            "level",
            "msg",
            "ts",
            "target",
            "fields_dropped",
            "k",
            "k_2",
            "",
        ]))
        .to_string(),
        1 => (*rng.pick(&["password", "Api-Key", "user", "id", "x.session.y"])).to_string(),
        2 => rng.string(12),
        3 => rng.string(40),
        4 => "long_key_".repeat(rng.range(1, 12)),
        _ => {
            let len = rng.range(1, 10);
            rng.ascii_from(b"abcdefghij_.-", len)
        }
    }
}

#[test]
fn random_records_give_valid_json_that_reads_back() {
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 0x4A53_4F4E);
    for case in 0..common::DEFAULT_CASES {
        let target = rng.string(20);
        let message = rng.string(60);
        let count = if rng.one_in(20) {
            rng.range(60, 70)
        } else {
            rng.range(0, 8)
        };
        let keys: Vec<String> = (0..count).map(|_| random_key(&mut rng)).collect();
        let kept: Vec<Kept> = (0..count).map(|_| Kept::random(&mut rng)).collect();
        let fields: Vec<Field<'_>> = keys
            .iter()
            .zip(&kept)
            .map(|(key, value)| Field::new(key, value.value()))
            .collect();
        let level = *rng.pick(&[
            Level::Trace,
            Level::Debug,
            Level::Info,
            Level::Warn,
            Level::Error,
        ]);
        let with_time = rng.bool();
        let (line, parsed) = json_with(
            |s| {
                if with_time {
                    s.clock(fixed)
                } else {
                    s.timestamps(false)
                }
            },
            level,
            &target,
            &message,
            &fields,
        );
        // `json_with` has checked: one `\n`, at the end; nothing raw;
        // valid JSON; no key twice.
        let mut expected: Vec<(String, Json)> = Vec::new();
        if with_time {
            expected.push(("ts".to_string(), string("2026-11-21T15:36:02.123Z")));
        }
        expected.push(("level".to_string(), string(&level.as_str().to_lowercase())));
        expected.push(("target".to_string(), string(&target)));
        expected.push(("msg".to_string(), string(&message)));
        // No cap is hit by these sizes, except the count of fields.
        let written = count.min(64);
        for (shown_key, (raw_key, value)) in expected_keys(&keys)
            .into_iter()
            .zip(keys.iter().zip(&kept))
            .take(written)
        {
            let value = if hidden_by_key(raw_key) {
                string("[redacted]")
            } else {
                value.expected()
            };
            expected.push((shown_key, value));
        }
        if count > written {
            expected.push((
                "fields_dropped".to_string(),
                number(&(count - written).to_string()),
            ));
        }
        assert_eq!(parsed, Json::Object(expected), "case {case}: {line:?}");
    }
}

// ---------------------------------------------------------------------
// Findings of the wave 1 review (docs/review/wave1-errors-logging.md).
// ---------------------------------------------------------------------

#[test]
fn an_f32_is_a_number_in_its_own_shortest_form() {
    // G66 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // G19, and finding B7 of the wave 1 review: `0.1f32` was written as
    // `0.10000000149011612`.
    let rest = fields_of(&[
        Field::new("a", 0.1f32.to_value()),
        Field::new("b", 1.5f32.to_value()),
        Field::new("c", (-0.0f32).to_value()),
        Field::new("d", f32::MAX.to_value()),
        Field::new("e", f32::from_bits(1).to_value()),
        Field::new("g", f32::NAN.to_value()),
        Field::new("h", f32::INFINITY.to_value()),
        Field::new("i", f32::NEG_INFINITY.to_value()),
        Field::new("j", Some(0.3f32).to_value()),
        Field::new("k", Value::F32(2.5)),
    ]);
    assert_eq!(
        rest,
        "\"a\":0.1,\"b\":1.5,\"c\":-0.0,\"d\":3.4028235e38,\"e\":1e-45,\
         \"g\":\"NaN\",\"h\":\"inf\",\"i\":\"-inf\",\"j\":0.3,\"k\":2.5"
    );
    // Every finite `f32` that is tried gives a JSON number that reads
    // back as the same `f32`.
    let mut rng = Rng::new(common::DEFAULT_SEED);
    for _ in 0..2_000 {
        let value = f32::from_bits(rng.next_u64() as u32);
        let parsed = object_of(&"m", &[Field::new("x", value.to_value())]);
        let member = parsed.get("x").unwrap();
        if value.is_finite() {
            let Json::Number(text) = member else {
                panic!("not a number: {member:?}");
            };
            assert_eq!(text.parse::<f32>().unwrap().to_bits(), value.to_bits());
        } else {
            assert!(matches!(member, Json::String(_)), "{member:?}");
        }
    }
}

#[test]
fn a_display_value_can_be_made_inside_the_field() {
    // G67 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Finding B8 of the wave 1 review.
    use xbase::log::{debug, display};
    let addr = std::net::Ipv4Addr::LOCALHOST;
    let list = vec![1, 2];
    let fields = [
        Field::new("addr", display(&addr).into_value()),
        Field::new("list", Value::from(debug(&list))),
    ];
    assert_eq!(
        fields_of(&fields),
        "\"addr\":\"127.0.0.1\",\"list\":\"[1, 2]\""
    );
}

#[test]
fn an_xbase_error_reads_back_as_it_was_given() {
    // G70 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // G8, G10, G21, and the "known double escape" of the wave 1
    // review: the `message` of an error of xbase held the already
    // escaped text, so a JSON reader got `a\nb` with a backslash and an
    // `n`, not the line break. Every other value read back; this one
    // did not. The same for a cause that is an error of xbase.
    let low = xbase::Error::invalid_input("app.c.d", "low\tpart \"q\" \\ \u{202e}");
    let error = xbase::Error::internal("app.x.y", "a\nb\u{0}")
        .context("frame\r\u{1b}[0m")
        .with_source(low);
    let parsed = object_of(&"m", &[Field::new("error", error.to_value())]);
    assert_eq!(
        parsed.get("error"),
        Some(&object(&[
            ("message", string("frame\r\u{1b}[0m: a\nb\u{0}")),
            ("code", string("app.x.y")),
            ("kind", string("internal")),
            ("causes", strings(&["low\tpart \"q\" \\ \u{202e}"])),
        ]))
    );
    // The JSON source has each character escaped once.
    let rest = fields_of(&[Field::new(
        "e",
        xbase::Error::internal("app.x.y", "a\nb").to_value(),
    )]);
    assert_eq!(
        rest,
        "\"e\":{\"message\":\"a\\nb\",\"code\":\"app.x.y\",\"kind\":\"internal\",\"causes\":[]}"
    );
}

#[test]
fn an_error_converted_from_std_says_its_text_once() {
    // G70 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Finding B13 of the wave 1 review: the message and the first cause
    // were the same text.
    let converted = xbase::Error::from(std::io::Error::other("x")).context("saving");
    let parsed = object_of(&"m", &[Field::new("error", converted.to_value())]);
    assert_eq!(
        parsed.get("error"),
        Some(&object(&[
            ("message", string("saving: x")),
            ("code", string("std.io")),
            ("kind", string("io")),
            ("causes", strings(&[])),
        ]))
    );
    // Below another error.
    let top = xbase::Error::internal("app.x.y", "top")
        .with_source(xbase::Error::from(std::io::Error::other("disk")));
    let parsed = object_of(&"m", &[Field::new("error", top.to_value())]);
    assert_eq!(
        parsed.get("error").and_then(|e| e.get("causes")),
        Some(&strings(&["disk"]))
    );
    // A cause set by hand is always written.
    let same = xbase::Error::internal("app.x.y", "same").with_source(Foreign::chain(&["same"]));
    let parsed = object_of(&"m", &[Field::new("error", same.to_value())]);
    assert_eq!(
        parsed.get("error").and_then(|e| e.get("causes")),
        Some(&strings(&["same"]))
    );
}
