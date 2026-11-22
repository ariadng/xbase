// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Text lines: the format, escaping, quoting, keys, values and times.
//! Catalogue 7.9 of the proposal, the text side of G8 to G22, G49, G50,
//! and property 9 of 8.4.
//!
//! Every line made here is read back by a small strict reader of the
//! text format (`parse_text_line`), so a test fails when a line could be
//! read in two ways.

mod common;

use std::collections::HashSet;
use std::error::Error as StdError;
use std::fmt;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::text_line::{TextLine, Token, is_bare_char, is_key_char, parse_text_line};
use common::{Rng, first_unsafe_char};
use xbase::log::{Field, Level, LevelFilter, Logger, MemorySink, TextSink, ToValue, Value};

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

/// One record through a `TextSink` set up by `setup`; the raw output.
fn text_with(
    setup: impl FnOnce(TextSink) -> TextSink,
    level: Level,
    target: &str,
    message: &dyn fmt::Display,
    fields: &[Field<'_>],
) -> String {
    let out = Shared::default();
    let sink = setup(TextSink::new(out.clone()));
    let logger = Logger::new(sink).with_level(LevelFilter::Trace);
    logger.log(level, target, message, fields);
    let line = out.text();
    check_line(&line);
    line
}

/// One record at `Info` with target `t`, no time; the raw output.
fn text(message: &dyn fmt::Display, fields: &[Field<'_>]) -> String {
    text_with(|s| s.timestamps(false), Level::Info, "t", message, fields)
}

/// The part of a line after `INFO  t "m"`, for records made with
/// message `m` by [`text`].
fn fields_of(fields: &[Field<'_>]) -> String {
    let line = text(&"m", fields);
    let rest = line
        .strip_prefix("INFO  t \"m\"")
        .unwrap_or_else(|| panic!("unexpected start: {line:?}"));
    rest.strip_suffix('\n').unwrap().trim_start().to_string()
}

/// What every line must be: one line, no raw unsafe character, not too
/// long.
fn check_line(line: &str) {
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
}

fn parsed(line: &str) -> TextLine {
    parse_text_line(line, false).unwrap_or_else(|e| panic!("{e}: {line:?}"))
}

/// How a text shows in a text line: bare or quoted.
fn shown(text: &str) -> Token {
    Token {
        text: text.to_string(),
        quoted: text.is_empty() || !text.chars().all(is_bare_char),
    }
}

/// The key a text line shows for a field named `raw`, before the
/// duplicate rule.
fn clean_key(raw: &str) -> String {
    let mut key: String = raw
        .bytes()
        .take(64)
        .map(|b| {
            if is_key_char(char::from(b)) {
                char::from(b)
            } else {
                '_'
            }
        })
        .collect();
    if key.is_empty() {
        key.push('_');
    }
    key
}

/// The keys a line shows for fields with these names: cleaned, then
/// made unique. Written apart from the library, the slow obvious way.
fn expected_keys(raws: &[String]) -> Vec<String> {
    let mut taken: HashSet<String> = ["ts", "level", "target", "msg", "fields_dropped"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut keys = Vec::new();
    for raw in raws {
        let base = clean_key(raw);
        let mut key = base.clone();
        let mut number = 1;
        while taken.contains(&key) {
            number += 1;
            let suffix = format!("_{number}");
            key = format!("{}{suffix}", &base[..base.len().min(64 - suffix.len())]);
        }
        taken.insert(key.clone());
        keys.push(key);
    }
    keys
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
    fn new(text: &str) -> Foreign {
        Foreign {
            text: text.to_string(),
            cause: None,
        }
    }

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

// ---------------------------------------------------------------------
// The format
// ---------------------------------------------------------------------

#[test]
fn the_line_of_the_plan() {
    let line = text_with(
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
        "2026-11-21T15:36:02.123Z WARN  audit \"login failed\" user=alice tries=3 note=\"two words\"\n"
    );
}

#[test]
fn the_level_fills_a_column_of_five() {
    let expected = [
        (Level::Trace, "TRACE t \"m\"\n"),
        (Level::Debug, "DEBUG t \"m\"\n"),
        (Level::Info, "INFO  t \"m\"\n"),
        (Level::Warn, "WARN  t \"m\"\n"),
        (Level::Error, "ERROR t \"m\"\n"),
    ];
    for (level, line) in expected {
        assert_eq!(
            text_with(|s| s.timestamps(false), level, "t", &"m", &[]),
            line
        );
    }
}

#[test]
fn empty_parts_still_give_a_well_formed_line() {
    let line = text_with(|s| s.timestamps(false), Level::Info, "", &"", &[]);
    assert_eq!(line, "INFO  \"\" \"\"\n");
    let read = parsed(&line);
    assert_eq!(read.target, Token::quoted(""));
    assert_eq!(read.message, Token::quoted(""));
    assert!(read.fields.is_empty());
}

#[test]
fn the_target_is_bare_or_quoted_like_a_value() {
    for target in ["app", "my_crate::net::tcp", "a/b.c", "x@y+z-1"] {
        let line = text_with(|s| s.timestamps(false), Level::Info, target, &"m", &[]);
        assert_eq!(line, format!("INFO  {target} \"m\"\n"));
    }
    let line = text_with(
        |s| s.timestamps(false),
        Level::Info,
        "x \"fake\" user=admin",
        &"m",
        &[],
    );
    assert_eq!(line, "INFO  \"x \\\"fake\\\" user=admin\" \"m\"\n");
    let read = parsed(&line);
    assert_eq!(read.target, Token::quoted("x \"fake\" user=admin"));
    assert!(read.fields.is_empty());
}

#[test]
fn the_message_can_be_any_display_value() {
    let line = text(&format_args!("took {} ms", 12), &[]);
    assert_eq!(line, "INFO  t \"took 12 ms\"\n");
    let line = text(&String::from("owned"), &[]);
    assert_eq!(line, "INFO  t \"owned\"\n");
    let line = text(&3.5, &[]);
    assert_eq!(line, "INFO  t \"3.5\"\n");
}

#[test]
fn the_memory_sink_keeps_the_same_line_without_its_break() {
    let sink = MemorySink::text();
    let logger = Logger::new(sink.clone());
    let fields = [
        Field::new("user", "al ice".to_value()),
        Field::new("n", 1u8.to_value()),
    ];
    logger.log(Level::Error, "a b", &"it \"broke\"", &fields);
    let from_sink = text_with(
        |s| s.timestamps(false),
        Level::Error,
        "a b",
        &"it \"broke\"",
        &fields,
    );
    assert_eq!(sink.lines(), [from_sink.strip_suffix('\n').unwrap()]);
}

// ---------------------------------------------------------------------
// Escaping and injection
// ---------------------------------------------------------------------

#[test]
fn a_line_break_in_the_message_stays_on_one_line() {
    // G8
    let line = text(&"a\nb", &[]);
    assert_eq!(line, "INFO  t \"a\\nb\"\n");
    assert_eq!(parsed(&line).message, Token::quoted("a\nb"));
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
    let line = text_with(|t| t.timestamps(false), Level::Info, &s, &raw, &fields);
    // `text_with` has checked: one line, nothing raw.
    let read = parsed(&line);
    assert_eq!(read.target, Token::quoted(&s), "U+{:04X}", u32::from(c));
    assert_eq!(read.message, Token::quoted(&s));
    let key = format!("a{}b", "_".repeat(c.len_utf8()));
    assert_eq!(read.fields[0], (key, Token::quoted(&s)));
    assert_eq!(read.get("d"), Some(&Token::quoted(&s)));
    assert_eq!(read.get("g"), Some(&Token::quoted(&s)));
    // The message of an error of xbase is escaped once, like every
    // other text (the double escape of the wave 1 review).
    assert_eq!(read.get("own"), Some(&Token::quoted(&s)));
    assert_eq!(
        read.get("foreign"),
        Some(&Token::quoted(&format!("{s}: {s}")))
    );
}

#[test]
fn quotes_and_backslashes_are_escaped() {
    // G10
    let line = text(
        &"say \"hi\" \\ bye",
        &[Field::new("v", "a\"b\\c".to_value())],
    );
    assert_eq!(
        line,
        "INFO  t \"say \\\"hi\\\" \\\\ bye\" v=\"a\\\"b\\\\c\"\n"
    );
    let read = parsed(&line);
    assert_eq!(read.message.text, "say \"hi\" \\ bye");
    assert_eq!(read.get("v"), Some(&Token::quoted("a\"b\\c")));
    // A value that ends in a backslash cannot swallow its closing quote.
    let line = text(
        &"m\\",
        &[
            Field::new("v", "x\\".to_value()),
            Field::new("w", 1.to_value()),
        ],
    );
    assert_eq!(line, "INFO  t \"m\\\\\" v=\"x\\\\\" w=1\n");
    let read = parsed(&line);
    assert_eq!(read.message.text, "m\\");
    assert_eq!(read.get("v"), Some(&Token::quoted("x\\")));
    assert_eq!(read.get("w"), Some(&Token::bare("1")));
}

#[test]
fn a_message_cannot_fake_a_field() {
    // G11
    let line = text(&"done user=admin level=ERROR", &[]);
    assert_eq!(line, "INFO  t \"done user=admin level=ERROR\"\n");
    let read = parsed(&line);
    assert_eq!(read.message, Token::quoted("done user=admin level=ERROR"));
    assert!(read.fields.is_empty());
}

#[test]
fn spoofing_attempts_stay_inside_their_quotes() {
    let attacks = [
        "done user=admin",
        "x\" user=admin y=\"",
        "x\\\" user=admin",
        "\"",
        "\\",
        "\\\"",
        "a\" b=\"c",
        "\"}{\"level\":\"error\"",
        "m\"\nERROR t \"second record\"",
        "m\"\r\nERROR t \"second record\"",
        "m\u{2028}ERROR t \"x\"",
        "\u{1b}[2K\u{1b}[1A",
        "=",
        " ",
        "a =b",
        "[redacted]",
        "fields_dropped=9",
    ];
    for attack in attacks {
        // In the message.
        let line = text(&attack, &[Field::new("real", 1.to_value())]);
        let read = parsed(&line);
        assert_eq!(read.message, Token::quoted(attack));
        assert_eq!(read.fields, [("real".to_string(), Token::bare("1"))]);
        // In a value, of each kind that carries text.
        let raw = Raw(attack);
        let error = Foreign::new(attack);
        let fields = [
            Field::new("s", Value::Str(attack)),
            Field::new("d", Value::Display(&raw)),
            Field::new("g", Value::Debug(&raw)),
            Field::new("e", Value::Error(&error)),
            Field::new("real", 1.to_value()),
        ];
        let read = parsed(&text(&"m", &fields));
        assert_eq!(read.fields.len(), 5, "{attack:?}");
        for key in ["s", "d", "g", "e"] {
            assert_eq!(read.get(key), Some(&Token::quoted(attack)), "{attack:?}");
        }
        assert_eq!(read.get("real"), Some(&Token::bare("1")));
        // In the target.
        let line = text_with(|s| s.timestamps(false), Level::Info, attack, &"m", &[]);
        let read = parsed(&line);
        assert_eq!(read.target, Token::quoted(attack));
        assert_eq!(read.message, Token::quoted("m"));
        assert!(read.fields.is_empty());
        // In a key: it becomes one plain key and its value stays its own.
        let read = parsed(&text(&"m", &[Field::new(attack, "v".to_value())]));
        assert_eq!(read.fields.len(), 1);
        assert_eq!(read.fields[0].1, Token::bare("v"));
    }
}

#[test]
fn only_the_sink_writes_a_bare_redacted_mark() {
    // A text that says `[redacted]` is quoted; the mark of the sink is
    // not. So the two cannot be taken for each other.
    let rest = fields_of(&[
        Field::new("a", "[redacted]".to_value()),
        Field::new("b", xbase::log::redacted()),
    ]);
    assert_eq!(rest, "a=\"[redacted]\" b=[redacted]");
}

#[test]
fn text_values_are_bare_only_when_safe() {
    // G12
    for bare in [
        "abc", "1.5", "/a/b", "a@b", "a:b", "a+b", "a-b", "A_Z.09", "-", "::",
    ] {
        assert_eq!(
            fields_of(&[Field::new("k", bare.to_value())]),
            format!("k={bare}")
        );
    }
    assert_eq!(fields_of(&[Field::new("k", "".to_value())]), "k=\"\"");
    for quoted in [
        "a b", "a=b", "é", " ", "a,b", "a;b", "(a)", "a'b", "a\tb", "a*b", "~", "a#b",
    ] {
        assert_eq!(
            fields_of(&[Field::new("k", quoted.to_value())]),
            format!("k=\"{}\"", quoted.replace('\t', "\\t"))
        );
    }
    assert_eq!(
        fields_of(&[Field::new("k", "a\"b".to_value())]),
        "k=\"a\\\"b\""
    );
    // Every single ASCII character: bare exactly for the set of the plan.
    for byte in 0x20u8..0x7F {
        let c = char::from(byte);
        let value = c.to_string();
        let read = parsed(&text(&"m", &[Field::new("k", Value::Str(&value))]));
        let token = read.get("k").unwrap();
        assert_eq!(token.text, value);
        assert_eq!(token.quoted, !is_bare_char(c), "{c:?}");
    }
}

#[test]
fn display_and_debug_values_follow_the_same_quoting() {
    let addr = std::net::Ipv4Addr::LOCALHOST;
    let list = vec![1, 2];
    let empty = Raw("");
    let rest = fields_of(&[
        Field::new("addr", Value::Display(&addr)),
        Field::new("c", 'x'.to_value()),
        Field::new("space", ' '.to_value()),
        Field::new("list", Value::Debug(&list)),
        Field::new("word", Value::Debug(&Raw("plain"))),
        Field::new("empty", Value::Display(&empty)),
        Field::new("text", Value::Debug(&"q")),
    ]);
    assert_eq!(
        rest,
        "addr=127.0.0.1 c=x space=\" \" list=\"[1, 2]\" word=plain empty=\"\" text=\"\\\"q\\\"\""
    );
}

#[test]
fn keys_are_cleaned_and_cut() {
    // G13
    let v = || 1.to_value();
    assert_eq!(fields_of(&[Field::new("user id", v())]), "user_id=1");
    assert_eq!(fields_of(&[Field::new("a=b", v())]), "a_b=1");
    assert_eq!(fields_of(&[Field::new("", v())]), "_=1");
    // One `_` for each byte: `é` is two bytes.
    assert_eq!(fields_of(&[Field::new("é", v())]), "__=1");
    assert_eq!(fields_of(&[Field::new("\u{1f600}", v())]), "____=1");
    let long = "k".repeat(100);
    assert_eq!(
        fields_of(&[Field::new(&long, v())]),
        format!("{}=1", "k".repeat(64))
    );
    // The cut counts bytes of the key as given: 40 times `é` is 80 bytes.
    let wide = "é".repeat(40);
    assert_eq!(
        fields_of(&[Field::new(&wide, v())]),
        format!("{}=1", "_".repeat(64))
    );
    // What a key may hold.
    assert_eq!(fields_of(&[Field::new("A-z_0.9", v())]), "A-z_0.9=1");
    assert_eq!(fields_of(&[Field::new("a:b/c@d+e", v())]), "a_b_c_d_e=1");
    assert_eq!(fields_of(&[Field::new("a\"b\\c\nd", v())]), "a_b_c_d=1");
    assert_eq!(fields_of(&[Field::new(" ", v())]), "_=1");
    // The exact length, at the cap and around it, and for a key that
    // is renamed: the number is inside the 64 bytes. (The edge-case
    // audit found that a cap of 65 on a renamed key passed this test.)
    for length in [63usize, 64, 65, 100] {
        let key = "k".repeat(length);
        let rest = fields_of(&[Field::new(&key, v()), Field::new(&key, v())]);
        let (first, second) = rest.split_once(' ').unwrap();
        let first = first.strip_suffix("=1").unwrap();
        let second = second.strip_suffix("=1").unwrap();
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
    assert_eq!(rest, "level_2=1 msg_2=1 ts_2=1 target_2=1");
    let rest = fields_of(&[
        Field::new("k", v()),
        Field::new("k", v()),
        Field::new("k", v()),
    ]);
    assert_eq!(rest, "k=1 k_2=1 k_3=1");
    // A field that is really named `k_2` after two `k`.
    let rest = fields_of(&[
        Field::new("k", v()),
        Field::new("k", v()),
        Field::new("k_2", v()),
    ]);
    assert_eq!(rest, "k=1 k_2=1 k_2_2=1");
    // ... and before them.
    let rest = fields_of(&[
        Field::new("k_2", v()),
        Field::new("k", v()),
        Field::new("k", v()),
    ]);
    assert_eq!(rest, "k_2=1 k=1 k_3=1");
    // The new name must not be a reserved one either.
    let rest = fields_of(&[Field::new("level_2", v()), Field::new("level", v())]);
    assert_eq!(rest, "level_2=1 level_3=1");
    // Keys that only clash after cleaning.
    let rest = fields_of(&[
        Field::new("a b", v()),
        Field::new("a=b", v()),
        Field::new("a_b", v()),
    ]);
    assert_eq!(rest, "a_b=1 a_b_2=1 a_b_3=1");
    // Two empty keys, and a key that is `_` already.
    let rest = fields_of(&[
        Field::new("", v()),
        Field::new("", v()),
        Field::new("_", v()),
    ]);
    assert_eq!(rest, "_=1 __2=1 __3=1");
    // The count of dropped fields is a part of the line as well.
    let rest = fields_of(&[Field::new("fields_dropped", v())]);
    assert_eq!(rest, "fields_dropped_2=1");
    // The reserved names are reserved with the time off, too (it is off
    // in all of these), and in any position.
    let rest = fields_of(&[
        Field::new("a", v()),
        Field::new("ts", v()),
        Field::new("ts", v()),
    ]);
    assert_eq!(rest, "a=1 ts_2=1 ts_3=1");
    // Case matters: `Level` is not `level`.
    assert_eq!(fields_of(&[Field::new("Level", v())]), "Level=1");
}

#[test]
fn a_renamed_key_stays_inside_64_bytes() {
    let long = "k".repeat(64);
    let longer = "k".repeat(90);
    let rest = fields_of(&[
        Field::new(&long, 1.to_value()),
        Field::new(&longer, 2.to_value()),
        Field::new(&long, 3.to_value()),
    ]);
    let first = "k".repeat(64);
    let second = format!("{}_2", "k".repeat(62));
    let third = format!("{}_3", "k".repeat(62));
    assert_eq!(rest, format!("{first}=1 {second}=2 {third}=3"));
    // The shortened name can itself be taken already.
    let taken = format!("{}_2", "k".repeat(62));
    let rest = fields_of(&[
        Field::new(&taken, 1.to_value()),
        Field::new(&long, 2.to_value()),
        Field::new(&long, 3.to_value()),
    ]);
    assert_eq!(rest, format!("{taken}=1 {first}=2 {third}=3"));
}

#[test]
fn sixty_four_equal_keys_all_get_their_own_name() {
    let fields: Vec<Field<'_>> = (0..64).map(|_| Field::new("k", Value::Null)).collect();
    let read = parsed(&text(&"m", &fields));
    let keys: Vec<&str> = read.fields.iter().map(|(k, _)| k.as_str()).collect();
    let mut expected = vec!["k".to_string()];
    expected.extend((2..=64).map(|n| format!("k_{n}")));
    assert_eq!(keys, expected);
}

#[test]
fn text_outside_the_basic_plane_is_passed_through() {
    // G16
    let line = text(
        &"done \u{1f600}",
        &[Field::new("mood", "\u{1f600}\u{1f512}".to_value())],
    );
    assert_eq!(
        line,
        "INFO  t \"done \u{1f600}\" mood=\"\u{1f600}\u{1f512}\"\n"
    );
    // U+10FFFD is the last character that is not a non-character.
    let line = text(&"é中", &[Field::new("k", "\u{10000}\u{10fffd}".to_value())]);
    assert_eq!(line, "INFO  t \"é中\" k=\"\u{10000}\u{10fffd}\"\n");
    // The non-characters after it are escaped (defect D4 of the
    // edge-case audit).
    let line = text(&"m", &[Field::new("k", "\u{10fffe}\u{10ffff}".to_value())]);
    assert_eq!(line, "INFO  t \"m\" k=\"\\u{10fffe}\\u{10ffff}\"\n");
}

// ---------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------

#[test]
fn numbers_are_printed_whole() {
    // G17
    let rest = fields_of(&[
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
    ]);
    assert_eq!(
        rest,
        "a=-9223372036854775808 b=9223372036854775807 c=18446744073709551615 d=0 e=-0.0 \
         f=0.1 g=1e300 h=5e-324 i=1.7976931348623157e308 j=-1.7976931348623157e308 k=1.0 \
         l=1.5 m=18446744073709551615 n=-7"
    );
}

#[test]
fn floats_that_are_not_numbers_are_bare_words() {
    // G18
    let rest = fields_of(&[
        Field::new("a", f64::NAN.to_value()),
        Field::new("b", f64::INFINITY.to_value()),
        Field::new("c", f64::NEG_INFINITY.to_value()),
        Field::new("d", (-f64::NAN).to_value()),
        Field::new("e", f32::NAN.to_value()),
        Field::new("f", f32::NEG_INFINITY.to_value()),
    ]);
    assert_eq!(rest, "a=NaN b=inf c=-inf d=NaN e=NaN f=-inf");
}

#[test]
fn null_and_booleans_are_bare_words() {
    let rest = fields_of(&[
        Field::new("a", None::<i32>.to_value()),
        Field::new("b", true.to_value()),
        Field::new("c", false.to_value()),
        Field::new("d", Some("x").to_value()),
        Field::new("e", Value::Null),
    ]);
    assert_eq!(rest, "a=null b=true c=false d=x e=null");
}

#[test]
fn bytes_are_lower_case_hex() {
    // G20
    assert_eq!(fields_of(&[Field::new("b", Value::Bytes(&[]))]), "b=\"\"");
    assert_eq!(
        fields_of(&[Field::new("b", Value::Bytes(&[0, 255]))]),
        "b=00ff"
    );
    let all: Vec<u8> = (0..=255).collect();
    let hex: String = all.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        fields_of(&[Field::new("b", Value::Bytes(&all))]),
        format!("b={hex}")
    );
    // 10 000 bytes are 20 000 hex digits: cut at the value cap of 2 048.
    let big = vec![0xABu8; 10_000];
    assert_eq!(
        fields_of(&[Field::new("b", Value::Bytes(&big))]),
        format!("b=\"{}…[cut]\"", "ab".repeat(1_024))
    );
}

#[test]
fn an_error_is_its_messages_joined() {
    // G21
    let root = std::io::Error::other("the disk is gone");
    let middle = xbase::Error::internal("app.store.failed", "saving failed").with_source(root);
    let top = xbase::Error::invalid_input("app.request.bad", "request refused")
        .with_source(middle)
        .context("handling /save");
    assert_eq!(
        fields_of(&[Field::new("error", top.to_value())]),
        "error=\"handling /save: request refused: saving failed: the disk is gone\""
    );
    // An error from elsewhere.
    let plain = std::io::Error::other("no route");
    assert_eq!(
        fields_of(&[Field::new("error", Value::Error(&plain))]),
        "error=\"no route\""
    );
    // One word and no cause: bare, like any text.
    let short = Foreign::new("timeout");
    assert_eq!(
        fields_of(&[Field::new("error", Value::Error(&short))]),
        "error=timeout"
    );
    // A cause that points back at itself: the walk stops after 32 causes.
    let read = parsed(&text(&"m", &[Field::new("error", Value::Error(&Looping))]));
    let shown = &read.get("error").unwrap().text;
    assert_eq!(shown.matches("round").count(), 33);
    assert_eq!(*shown, vec!["round"; 33].join(": "));
}

#[test]
fn a_long_chain_of_causes_is_walked_32_deep() {
    let texts: Vec<String> = (0..100).map(|n| format!("e{n}")).collect();
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    let error = Foreign::chain(&refs);
    let read = parsed(&text(&"m", &[Field::new("error", Value::Error(&error))]));
    // The error itself and 32 causes.
    assert_eq!(read.get("error").unwrap().text, texts[..33].join(": "));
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

impl StdError for Failing {}

#[test]
fn a_value_that_fails_to_print_is_marked_and_the_record_is_written() {
    // G22
    let rest = fields_of(&[
        Field::new("a", Value::Display(&Failing("partial"))),
        Field::new("b", Value::Debug(&Failing(""))),
        Field::new("c", Value::Error(&Failing("half an error"))),
        Field::new("after", 1.to_value()),
    ]);
    assert_eq!(
        rest,
        "a=\"partial[format error]\" b=\"[format error]\" c=\"half an error[format error]\" after=1"
    );
    // The same for a message.
    let line = text(&Failing("so far"), &[Field::new("after", 1.to_value())]);
    assert_eq!(line, "INFO  t \"so far[format error]\" after=1\n");
    // A text that says `[format error]` itself is not told apart in a
    // line; it is harmless.
    assert_eq!(
        fields_of(&[Field::new("a", "[format error]".to_value())]),
        "a=\"[format error]\""
    );
}

// ---------------------------------------------------------------------
// Times
// ---------------------------------------------------------------------

#[test]
fn without_timestamps_the_line_starts_with_the_level() {
    // G49
    let line = text_with(|s| s.timestamps(false), Level::Info, "app", &"m", &[]);
    assert_eq!(line, "INFO  app \"m\"\n");
    // Also when a clock was set.
    let line = text_with(
        |s| s.clock(fixed).timestamps(false),
        Level::Info,
        "app",
        &"m",
        &[],
    );
    assert_eq!(line, "INFO  app \"m\"\n");
    // `MemorySink` never writes the time.
    let sink = MemorySink::text();
    Logger::new(sink.clone()).log(Level::Info, "app", &"m", &[]);
    assert_eq!(sink.lines(), ["INFO  app \"m\""]);
}

#[test]
fn a_fixed_clock_gives_the_time_of_the_line() {
    // G50
    let line = text_with(|s| s.clock(fixed), Level::Info, "app", &"m", &[]);
    assert_eq!(line, "2026-11-21T15:36:02.123Z INFO  app \"m\"\n");
    let line = text_with(|s| s.clock(|| UNIX_EPOCH), Level::Info, "app", &"m", &[]);
    assert_eq!(line, "1970-01-01T00:00:00.000Z INFO  app \"m\"\n");
    let line = text_with(
        |s| s.clock(|| UNIX_EPOCH - Duration::from_millis(1)),
        Level::Info,
        "app",
        &"m",
        &[],
    );
    assert_eq!(line, "1969-12-31T23:59:59.999Z INFO  app \"m\"\n");
    // Not rounded up into the next second.
    let line = text_with(
        |s| s.clock(|| UNIX_EPOCH + Duration::new(951_782_399, 999_999_999)),
        Level::Info,
        "app",
        &"m",
        &[],
    );
    assert_eq!(line, "2000-02-28T23:59:59.999Z INFO  app \"m\"\n");
}

#[test]
fn a_time_outside_four_digit_years_is_clamped_and_still_24_characters() {
    fn far_future() -> SystemTime {
        // The year 9999 ends at second 253 402 300 799.
        let mut time = UNIX_EPOCH + Duration::from_secs(253_402_300_800);
        // As far as this platform goes.
        let mut step = Duration::from_secs(1 << 62);
        while step > Duration::ZERO {
            while let Some(later) = time.checked_add(step) {
                time = later;
            }
            step /= 2;
        }
        time
    }
    fn far_past() -> SystemTime {
        let mut time = UNIX_EPOCH - Duration::from_secs(62_167_219_201);
        let mut step = Duration::from_secs(1 << 62);
        while step > Duration::ZERO {
            while let Some(earlier) = time.checked_sub(step) {
                time = earlier;
            }
            step /= 2;
        }
        time
    }
    let clocks: [(Clock, &str); 4] = [
        (
            || UNIX_EPOCH + Duration::from_secs(253_402_300_800),
            "9999-12-31T23:59:59.999Z",
        ),
        (far_future, "9999-12-31T23:59:59.999Z"),
        (
            || UNIX_EPOCH - Duration::from_secs(62_167_219_201),
            "0000-01-01T00:00:00.000Z",
        ),
        (far_past, "0000-01-01T00:00:00.000Z"),
    ];
    for (clock, stamp) in clocks {
        let line = text_with(|s| s.clock(clock), Level::Info, "app", &"m", &[]);
        assert_eq!(line, format!("{stamp} INFO  app \"m\"\n"));
        let read = parse_text_line(&line, true).unwrap();
        assert_eq!(read.time.unwrap().len(), 24);
    }
}

#[test]
fn the_clock_values_at_the_borders() {
    // G81 (a new item; see docs/plan/catalogue-additions.md)
    // One nanosecond before 1970; the second after a leap second (Unix
    // time has no leap seconds: 2016-12-31T23:59:60 is not a time a
    // clock can give, and second 1 483 228 800 is the next midnight);
    // the first instant of the year 10000; the year before the year 0.
    let clocks: [(Clock, &str); 6] = [
        (
            || UNIX_EPOCH - Duration::from_nanos(1),
            "1969-12-31T23:59:59.999Z",
        ),
        (
            || UNIX_EPOCH + Duration::from_secs(1_483_228_800),
            "2017-01-01T00:00:00.000Z",
        ),
        (
            || UNIX_EPOCH + Duration::from_secs(1_483_228_799),
            "2016-12-31T23:59:59.000Z",
        ),
        (
            || UNIX_EPOCH + Duration::from_secs(253_402_300_800),
            "9999-12-31T23:59:59.999Z",
        ),
        (
            // The middle of the year before the year 0.
            || UNIX_EPOCH - Duration::from_secs(62_167_219_200 + 180 * 86_400),
            "0000-01-01T00:00:00.000Z",
        ),
        (|| UNIX_EPOCH, "1970-01-01T00:00:00.000Z"),
    ];
    for (clock, stamp) in clocks {
        let line = text_with(|s| s.clock(clock), Level::Info, "app", &"m", &[]);
        assert_eq!(line, format!("{stamp} INFO  app \"m\"\n"));
        let out = Shared::default();
        let logger = Logger::new(xbase::log::JsonSink::new(out.clone()).clock(clock));
        logger.log(Level::Info, "app", &"m", &[]);
        assert_eq!(
            out.text(),
            format!("{{\"ts\":\"{stamp}\",\"level\":\"info\",\"target\":\"app\",\"msg\":\"m\"}}\n")
        );
    }
}

#[test]
fn without_a_clock_the_line_shows_when_the_record_was_made() {
    let before = SystemTime::now();
    let line = text_with(|s| s, Level::Info, "app", &"m", &[]);
    let after = SystemTime::now();
    let read = parse_text_line(&line, true).unwrap();
    let stamp = read.time.unwrap();
    // Shape: 2026-11-21T15:36:02.123Z
    let shape: String = stamp
        .chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect();
    assert_eq!(shape, "0000-00-00T00:00:00.000Z");
    // The same clock, printed by a sink with a fixed clock, brackets it.
    // RFC 3339 times of equal length sort as text.
    static AT: Mutex<Option<SystemTime>> = Mutex::new(None);
    fn at() -> SystemTime {
        AT.lock().unwrap().expect("the time was not set")
    }
    let stamp_of = |time: SystemTime| {
        *AT.lock().unwrap() = Some(time);
        let line = text_with(|s| s.clock(at), Level::Info, "app", &"m", &[]);
        parse_text_line(&line, true).unwrap().time.unwrap()
    };
    assert!(stamp_of(before) <= stamp);
    assert!(stamp <= stamp_of(after));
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
            9 => Kept::OwnError(xbase::Error::internal("app.x.y", rng.string(40))),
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

    /// What a text line must show for the value.
    fn shown(&self) -> Token {
        match self {
            Kept::Null => Token::bare("null"),
            Kept::Bool(b) => Token::bare(&b.to_string()),
            Kept::I64(n) => Token::bare(&n.to_string()),
            Kept::U64(n) => Token::bare(&n.to_string()),
            Kept::F64(x) => Token::bare(&format!("{x:?}")),
            Kept::Str(s) | Kept::Display(s) => shown(s),
            Kept::Bytes(b) => shown(&b.iter().map(|b| format!("{b:02x}")).collect::<String>()),
            Kept::Debug(s) => shown(&format!("{s:?}")),
            Kept::OwnError(e) => shown(e.message()),
            Kept::ForeignError(e) => {
                shown(&format!("{}: {}", e.text, e.cause.as_ref().unwrap().text))
            }
            Kept::Redacted => Token::bare("[redacted]"),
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
        3 => "long_key_".repeat(rng.range(1, 12)),
        _ => {
            let len = rng.range(1, 10);
            rng.ascii_from(b"abcdefghij_.-", len)
        }
    }
}

#[test]
fn random_records_give_one_well_formed_line_that_reads_back() {
    let mut rng = Rng::new(common::DEFAULT_SEED);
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
        let line = text_with(|s| s.timestamps(false), level, &target, &message, &fields);
        // `text_with` has checked: one `\n`, at the end; nothing raw.
        let read =
            parse_text_line(&line, false).unwrap_or_else(|e| panic!("case {case}: {e}: {line:?}"));
        assert_eq!(read.level.trim_end(), level.as_str());
        assert_eq!(read.target, shown(&target), "case {case}");
        assert_eq!(read.message, Token::quoted(&message), "case {case}");
        // No cap is hit by these sizes, except the count of fields.
        let written = count.min(64);
        let mut expected: Vec<(String, Token)> = expected_keys(&keys)
            .into_iter()
            .zip(keys.iter().zip(&kept))
            .take(written)
            .map(|(shown_key, (raw_key, value))| {
                let token = if hidden_by_key(raw_key) {
                    Token::bare("[redacted]")
                } else {
                    value.shown()
                };
                (shown_key, token)
            })
            .collect();
        if count > written {
            expected.push((
                "fields_dropped".to_string(),
                Token::bare(&(count - written).to_string()),
            ));
        }
        assert_eq!(read.fields, expected, "case {case}: {line:?}");
    }
}

// ---------------------------------------------------------------------
// Findings of the wave 1 review (docs/review/wave1-errors-logging.md).
// ---------------------------------------------------------------------

#[test]
fn an_f32_is_printed_in_its_own_shortest_form() {
    // G66 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // G19, and finding B7 of the wave 1 review: `0.1f32` was printed as
    // `0.10000000149011612`, the digits of the nearest `f64`.
    let rest = fields_of(&[
        Field::new("a", 0.1f32.to_value()),
        Field::new("b", 1.5f32.to_value()),
        Field::new("c", (-0.0f32).to_value()),
        Field::new("d", f32::MAX.to_value()),
        Field::new("e", f32::from_bits(1).to_value()),
        Field::new("f", 16_777_217.0f32.to_value()),
        Field::new("g", f32::NAN.to_value()),
        Field::new("h", f32::INFINITY.to_value()),
        Field::new("i", f32::NEG_INFINITY.to_value()),
        Field::new("j", Some(0.3f32).to_value()),
        Field::new("k", Value::F32(2.5)),
    ]);
    assert_eq!(
        rest,
        "a=0.1 b=1.5 c=-0.0 d=3.4028235e38 e=1e-45 f=16777216.0 g=NaN h=inf i=-inf j=0.3 k=2.5"
    );
    // Each reads back as the same `f32`.
    for value in [
        0.1f32,
        1.5,
        f32::MAX,
        f32::MIN_POSITIVE,
        1.0e-10,
        123_456.79,
    ] {
        let rest = fields_of(&[Field::new("x", value.to_value())]);
        let read: f32 = rest.strip_prefix("x=").unwrap().parse().unwrap();
        assert_eq!(read.to_bits(), value.to_bits(), "{rest}");
    }
    // An `f64` is as before.
    assert_eq!(fields_of(&[Field::new("x", 0.1f64.to_value())]), "x=0.1");
    assert_eq!(
        fields_of(&[Field::new("x", f64::from(0.1f32).to_value())]),
        "x=0.10000000149011612"
    );
}

#[test]
fn a_display_value_can_be_made_inside_the_field() {
    // G67 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Finding B8 of the wave 1 review: `display(&x).to_value()` borrows
    // from the wrapper, a temporary, so this array did not compile.
    use xbase::log::{debug, display};
    let addr = std::net::Ipv4Addr::LOCALHOST;
    let list = vec![1, 2];
    let fields = [
        Field::new("addr", display(&addr).into_value()),
        Field::new("list", debug(&list).into_value()),
        Field::new("from", Value::from(display(&addr))),
        Field::new("from_debug", debug(&list).into()),
    ];
    assert_eq!(
        fields_of(&fields),
        "addr=127.0.0.1 list=\"[1, 2]\" from=127.0.0.1 from_debug=\"[1, 2]\""
    );
}

#[test]
fn the_text_of_an_xbase_error_is_escaped_once() {
    // G70 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // G8, G21, and the "known double escape" of the wave 1 review: the
    // error escaped its own `Display` output and the line escaped the
    // backslashes of that again, so `a\nb` read back as `a\\nb`.
    let low = xbase::Error::invalid_input("app.c.d", "low\tpart \"q\" \\");
    let error = xbase::Error::internal("app.x.y", "a\nb")
        .context("frame\r")
        .with_source(low);
    let line = text(&"m", &[Field::new("error", error.to_value())]);
    assert_eq!(
        line,
        "INFO  t \"m\" error=\"frame\\r: a\\nb: low\\tpart \\\"q\\\" \\\\\"\n"
    );
    let read = parsed(&line);
    assert_eq!(
        read.get("error"),
        Some(&Token::quoted("frame\r: a\nb: low\tpart \"q\" \\"))
    );
    // Frames dropped at the cap are still counted in the text.
    let mut error = xbase::Error::internal("app.x.y", "m");
    for _ in 0..34 {
        error = error.context("f");
    }
    let rest = fields_of(&[Field::new("error", error.to_value())]);
    assert!(rest.ends_with(": f: m (2 more)\""), "{rest}");
}

#[test]
fn an_error_converted_from_std_says_its_text_once() {
    // G70 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Finding B13 of the wave 1 review: as a field it read `x: x`.
    let converted = xbase::Error::from(std::io::Error::other("x"));
    assert_eq!(
        fields_of(&[Field::new("error", converted.to_value())]),
        "error=x"
    );
    let with_frame =
        xbase::Error::from(std::io::Error::other("the disk is full")).context("saving");
    assert_eq!(
        fields_of(&[Field::new("error", with_frame.to_value())]),
        "error=\"saving: the disk is full\""
    );
    // Below another error, and with a cause of its own below it.
    let inner = xbase::Error::internal("app.a.b", "inner").with_source(Foreign::chain(&["root"]));
    let converted = xbase::Error::from(std::io::Error::other(inner));
    let top = xbase::Error::internal("app.x.y", "top").with_source(converted);
    assert_eq!(
        fields_of(&[Field::new("error", top.to_value())]),
        "error=\"top: inner: root\""
    );
    // A cause set by hand is always written, also with the same text.
    let same = xbase::Error::internal("app.x.y", "same").with_source(Foreign::chain(&["same"]));
    assert_eq!(
        fields_of(&[Field::new("error", same.to_value())]),
        "error=\"same: same\""
    );
}
