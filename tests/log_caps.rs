// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Size caps, and sinks whose writer misbehaves. Catalogue 7.9 of the
//! proposal: G23, G31 to G37, G40, G42.
//!
//! The rules the caps follow are written at the top of
//! `src/log/line.rs`. In short: a cap counts bytes after escaping; a
//! text is cut on a character border and `…[cut]` follows it; a field
//! that does not fit into its line is set aside, the fields after it
//! are written, and then it is written cut to the room that is left;
//! `fields_dropped` says how many found no room at all.
//!
//! Also here: what a sink does when its writer fails part of the way
//! (finding S3 of the security review), and the writers of items G73 to
//! G76 and G80 of the edge-case audit.

mod common;

use std::error::Error as StdError;
use std::fmt;
use std::io::{self, Write};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::first_unsafe_char;
use common::json::{self, Json};
use xbase::log::{
    Field, JsonSink, Level, LevelFilter, Logger, MemorySink, TextSink, ToValue, Value, stats,
};

const CUT: &str = "…[cut]";

/// The longest line, its line break counted.
const LINE_MAX: usize = 65_536;

/// How long a line may be after its last field: the rest is kept free
/// for `fields_dropped`.
const FIELD_LIMIT: usize = 65_472;

// ---------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------

/// A writer whose bytes can be read back.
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

/// What every line must be, in either format.
fn check_line(line: &str) {
    assert!(line.ends_with('\n'), "no line break at the end");
    assert_eq!(line.matches('\n').count(), 1, "more than one line");
    assert_eq!(first_unsafe_char(line.strip_suffix('\n').unwrap()), None);
    assert!(line.len() <= LINE_MAX, "line of {} bytes", line.len());
}

/// One record through a `TextSink` with value cap `cap` (`None`: the
/// default) and no time: the raw output.
fn text_line(
    cap: Option<usize>,
    target: &str,
    message: &dyn fmt::Display,
    fields: &[Field<'_>],
) -> String {
    let out = Shared::default();
    let mut sink = TextSink::new(out.clone()).timestamps(false);
    if let Some(cap) = cap {
        sink = sink.max_value_bytes(cap);
    }
    Logger::new(sink).log(Level::Info, target, message, fields);
    let line = out.text();
    check_line(&line);
    line
}

/// The same through a `JsonSink`: the raw output and what it parses to.
fn json_line(
    cap: Option<usize>,
    target: &str,
    message: &dyn fmt::Display,
    fields: &[Field<'_>],
) -> (String, Json) {
    let out = Shared::default();
    let mut sink = JsonSink::new(out.clone()).timestamps(false);
    if let Some(cap) = cap {
        sink = sink.max_value_bytes(cap);
    }
    Logger::new(sink).log(Level::Info, target, message, fields);
    let line = out.text();
    check_line(&line);
    let parsed = json::parse_line(&line).unwrap_or_else(|e| panic!("{e}: {} bytes", line.len()));
    (line, parsed)
}

/// What the two sinks show for one value under the key `k`, with value
/// cap `cap`: the text after `k=`, and the JSON value.
fn value_of(cap: Option<usize>, value: Value<'_>) -> (String, Json) {
    let fields = [Field::new("k", value)];
    let line = text_line(cap, "t", &"m", &fields);
    let shown = line
        .strip_prefix("INFO  t \"m\" k=")
        .unwrap_or_else(|| panic!("unexpected start: {:?}", &line[..line.len().min(80)]))
        .strip_suffix('\n')
        .unwrap()
        .to_string();
    let (_, parsed) = json_line(cap, "t", &"m", &fields);
    (shown, parsed.get("k").expect("no member k").clone())
}

/// What a text value must look like when it was cut to `kept`.
fn cut_text(kept: &str) -> (String, Json) {
    (
        format!("\"{kept}{CUT}\""),
        Json::String(format!("{kept}{CUT}")),
    )
}

/// What a text value must look like when it is whole (and needs quotes
/// in a text line only if `quoted`).
fn whole_text(text: &str, quoted: bool) -> (String, Json) {
    let shown = if quoted {
        format!("\"{text}\"")
    } else {
        text.to_string()
    };
    (shown, Json::String(text.to_string()))
}

/// Writes its text in pieces of `step` bytes (cut on character borders).
struct Pieces<'a> {
    text: &'a str,
    step: usize,
}

impl fmt::Display for Pieces<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut rest = self.text;
        while !rest.is_empty() {
            let mut at = self.step.min(rest.len());
            while !rest.is_char_boundary(at) {
                at += 1;
            }
            f.write_str(&rest[..at])?;
            rest = &rest[at..];
        }
        Ok(())
    }
}

impl fmt::Debug for Pieces<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// A value that tries to write `pieces` times `piece`, and counts the
/// bytes the sink took.
struct Flood<'a> {
    piece: &'a str,
    /// `None`: go on until a write is refused.
    pieces: Option<u64>,
    /// Stop at the first refused write, as `write!` would.
    obedient: bool,
    taken: &'a AtomicU64,
    calls: &'a AtomicU64,
}

impl fmt::Display for Flood<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut written = 0u64;
        loop {
            if self.pieces.is_some_and(|max| written >= max) {
                return Ok(());
            }
            written += 1;
            self.calls.fetch_add(1, Ordering::Relaxed);
            match f.write_str(self.piece) {
                Ok(()) => {
                    self.taken
                        .fetch_add(self.piece.len() as u64, Ordering::Relaxed);
                }
                Err(error) if self.obedient || self.pieces.is_none() => return Err(error),
                // A hostile value: it does not care and goes on.
                Err(_) => {}
            }
        }
    }
}

impl fmt::Debug for Flood<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

// ---------------------------------------------------------------------
// The message
// ---------------------------------------------------------------------

#[test]
fn a_message_is_whole_up_to_8192_bytes_and_cut_past_that() {
    // G31
    for len in [0usize, 1, 8_191, 8_192] {
        let message = "x".repeat(len);
        assert_eq!(
            text_line(None, "t", &message, &[]),
            format!("INFO  t \"{message}\"\n")
        );
        let (_, parsed) = json_line(None, "t", &message, &[]);
        assert_eq!(parsed.get("msg"), Some(&Json::String(message.clone())));
    }
    let kept = "x".repeat(8_192);
    for len in [8_193usize, 8_194, 20_000, 1_000_000] {
        let message = "x".repeat(len);
        assert_eq!(
            text_line(None, "t", &message, &[]),
            format!("INFO  t \"{kept}{CUT}\"\n")
        );
        let (_, parsed) = json_line(None, "t", &message, &[]);
        assert_eq!(
            parsed.get("msg"),
            Some(&Json::String(format!("{kept}{CUT}")))
        );
    }
    // Characters of four bytes: the cut is on a character border.
    let emoji = "\u{1f600}";
    let exact = emoji.repeat(2_048);
    assert_eq!(exact.len(), 8_192);
    assert_eq!(
        text_line(None, "t", &exact, &[]),
        format!("INFO  t \"{exact}\"\n")
    );
    let over = emoji.repeat(2_049);
    assert_eq!(
        text_line(None, "t", &over, &[]),
        format!("INFO  t \"{exact}{CUT}\"\n")
    );
    for lead in 1..4usize {
        // The character that straddles byte 8 192 goes whole.
        let message = format!("{}{}", "a".repeat(lead), emoji.repeat(2_048));
        let kept = format!("{}{}", "a".repeat(lead), emoji.repeat(2_047));
        assert_eq!(kept.len(), 8_188 + lead);
        assert_eq!(
            text_line(None, "t", &message, &[]),
            format!("INFO  t \"{kept}{CUT}\"\n")
        );
        let (_, parsed) = json_line(None, "t", &message, &[]);
        assert_eq!(
            parsed.get("msg"),
            Some(&Json::String(format!("{kept}{CUT}")))
        );
    }
}

#[test]
fn the_message_cap_counts_bytes_after_escaping() {
    // G65 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // The rule changed with finding B9 of the wave 1 review: a cap
    // counts the bytes the text takes in the line. A line feed is two
    // bytes there, so 4 096 of them are a whole message ...
    let message = "\n".repeat(4_096);
    let line = text_line(None, "t", &message, &[]);
    assert_eq!(line, format!("INFO  t \"{}\"\n", "\\n".repeat(4_096)));
    // ... and one more is cut.
    let message = "\n".repeat(4_097);
    let line = text_line(None, "t", &message, &[]);
    assert_eq!(line, format!("INFO  t \"{}{CUT}\"\n", "\\n".repeat(4_096)));
    // The worst case for the length of a line used to be six bytes for
    // each of 8 192. Now the escaped text is what is capped: 1 365
    // characters of six bytes are 8 190 bytes, and one more does not fit.
    let message = "\u{1}".repeat(9_000);
    let (line, parsed) = json_line(None, "t", &message, &[Field::new("after", 1.to_value())]);
    assert!(line.len() < 8_192 + 100, "{}", line.len());
    assert_eq!(
        parsed.get("msg"),
        Some(&Json::String(format!("{}{CUT}", "\u{1}".repeat(1_365))))
    );
    assert_eq!(parsed.get("after").and_then(Json::as_u64), Some(1));
    // In a text line the same character is five bytes (`\u{1}`): 1 638.
    let line = text_line(None, "t", &message, &[]);
    assert_eq!(
        line,
        format!("INFO  t \"{}{CUT}\"\n", "\\u{1}".repeat(1_638))
    );
    // A cut never leaves half an escape: a text of 8 191 plain bytes
    // and then a line feed loses the line feed whole.
    let message = format!("{}\n", "a".repeat(8_191));
    let line = text_line(None, "t", &message, &[]);
    assert_eq!(line, format!("INFO  t \"{}{CUT}\"\n", "a".repeat(8_191)));
}

#[test]
fn a_message_written_in_pieces_is_cut_at_the_same_place() {
    let text = format!("ab{}", "\u{1f600}é中x".repeat(2_000));
    let whole = text_line(None, "t", &text, &[]);
    for step in [1usize, 2, 3, 5, 7, 4_096, 8_191, 8_192, 8_193] {
        let pieces = Pieces { text: &text, step };
        assert_eq!(text_line(None, "t", &pieces, &[]), whole, "step {step}");
    }
    assert!(whole.ends_with(&format!("{CUT}\"\n")));
}

#[test]
fn the_target_is_cut_at_2048_bytes() {
    let exact = "t".repeat(2_048);
    assert_eq!(
        text_line(None, &exact, &"m", &[]),
        format!("INFO  {exact} \"m\"\n")
    );
    let over = "t".repeat(2_049);
    assert_eq!(
        text_line(None, &over, &"m", &[]),
        format!("INFO  \"{exact}{CUT}\" \"m\"\n")
    );
    let (_, parsed) = json_line(None, &over, &"m", &[]);
    assert_eq!(
        parsed.get("target"),
        Some(&Json::String(format!("{exact}{CUT}")))
    );
    // The value cap of the sink does not move the cap of the target.
    assert_eq!(
        text_line(Some(0), &exact, &"m", &[]),
        format!("INFO  {exact} \"m\"\n")
    );
    assert_eq!(
        text_line(Some(65_536), &over, &"m", &[]),
        format!("INFO  \"{exact}{CUT}\" \"m\"\n")
    );
    // A huge target and a huge message together still fit.
    let target = "\u{1}".repeat(100_000);
    let message = "\u{1}".repeat(100_000);
    let (line, parsed) = json_line(None, &target, &message, &[Field::new("a", 1.to_value())]);
    assert!(line.len() <= FIELD_LIMIT + 2);
    assert_eq!(parsed.get("a").and_then(Json::as_u64), Some(1));
}

// ---------------------------------------------------------------------
// One value
// ---------------------------------------------------------------------

#[test]
fn a_text_value_is_whole_up_to_the_cap_and_cut_past_it() {
    for len in [0usize, 1, 2_047, 2_048] {
        let value = "x".repeat(len);
        assert_eq!(
            value_of(None, Value::Str(&value)),
            whole_text(&value, len == 0)
        );
    }
    let kept = "x".repeat(2_048);
    for len in [2_049usize, 2_050, 100_000] {
        let value = "x".repeat(len);
        assert_eq!(value_of(None, Value::Str(&value)), cut_text(&kept));
    }
    // The same borders with other caps.
    for cap in [1usize, 2, 3, 100, 4_096, 60_000] {
        for len in [cap - 1, cap] {
            let value = "x".repeat(len);
            assert_eq!(
                value_of(Some(cap), Value::Str(&value)),
                whole_text(&value, len == 0),
                "cap {cap}, {len} bytes"
            );
        }
        let value = "x".repeat(cap + 1);
        assert_eq!(
            value_of(Some(cap), Value::Str(&value)),
            cut_text(&"x".repeat(cap))
        );
    }
}

#[test]
fn a_cut_never_splits_a_character() {
    let samples = [("é", 2usize), ("中", 3), ("\u{1f600}", 4)];
    for (c, width) in samples {
        for lead in 0..width {
            // The cap of 2 048 falls inside a character for most leads.
            let value = format!("{}{}", "a".repeat(lead), c.repeat(2_048));
            let fit = (2_048 - lead) / width;
            let kept = format!("{}{}", "a".repeat(lead), c.repeat(fit));
            assert!(kept.len() <= 2_048 && kept.len() + width > 2_048);
            assert_eq!(
                value_of(None, Value::Str(&value)),
                cut_text(&kept),
                "{c} lead {lead}"
            );
            // A value that ends exactly at the cap is whole.
            if kept.len() == 2_048 {
                assert_eq!(value_of(None, Value::Str(&kept)), whole_text(&kept, true));
            }
        }
        // A cap smaller than one character keeps nothing of it.
        for cap in 0..width {
            assert_eq!(
                value_of(Some(cap), Value::Str(c)),
                cut_text(""),
                "{c} cap {cap}"
            );
        }
        assert_eq!(value_of(Some(width), Value::Str(c)), whole_text(c, true));
    }
}

#[test]
fn the_value_cap_counts_bytes_after_escaping() {
    // G65 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Finding B9 of the wave 1 review: 2 048 bytes of the line, not of
    // the input. A quote is two bytes in the line.
    let value = "\"".repeat(1_024);
    let (shown, parsed) = value_of(None, Value::Str(&value));
    assert_eq!(shown, format!("\"{}\"", "\\\"".repeat(1_024)));
    assert_eq!(parsed, Json::String(value));
    let value = "\"".repeat(1_025);
    let (shown, parsed) = value_of(None, Value::Str(&value));
    assert_eq!(shown, format!("\"{}{CUT}\"", "\\\"".repeat(1_024)));
    assert_eq!(parsed, Json::String(format!("{}{CUT}", "\"".repeat(1_024))));
    // ESC is six bytes in both forms (`\u{1b}`, `\u001b`): 341 fit.
    let value = "\u{1b}".repeat(2_049);
    let (shown, parsed) = value_of(None, Value::Str(&value));
    assert_eq!(shown, format!("\"{}{CUT}\"", "\\u{1b}".repeat(341)));
    assert_eq!(
        parsed,
        Json::String(format!("{}{CUT}", "\u{1b}".repeat(341)))
    );
    // So a value never takes more of a line than its cap, the mark and
    // two quotes, whatever it is made of.
    let mut rng = common::Rng::new(common::DEFAULT_SEED);
    for _ in 0..300 {
        let value = rng.string(3_000);
        for cap in [0, 1, 7, 100, 2_048] {
            let (shown, _) = value_of(Some(cap), Value::Str(&value));
            assert!(
                shown.len() <= cap + CUT.len() + 2,
                "{} > {cap}",
                shown.len()
            );
            let fields = [Field::new("k", Value::Str(&value))];
            let (line, _) = json_line(Some(cap), "t", &"m", &fields);
            let head = "{\"level\":\"info\",\"target\":\"t\",\"msg\":\"m\",\"k\":}\n".len();
            assert!(line.len() <= head + cap + CUT.len() + 2);
        }
    }
}

#[test]
fn display_and_debug_values_are_cut_like_text() {
    let text = format!("ab{}", "\u{1f600}é中x".repeat(1_000));
    let expected = value_of(None, Value::Str(&text));
    assert!(expected.0.ends_with(&format!("{CUT}\"")));
    for step in [1usize, 2, 3, 5, 7, 1_024, 2_047, 2_048, 2_049, 100_000] {
        let pieces = Pieces { text: &text, step };
        assert_eq!(
            value_of(None, Value::Display(&pieces)),
            expected,
            "step {step}"
        );
        assert_eq!(
            value_of(None, Value::Debug(&pieces)),
            expected,
            "step {step}"
        );
    }
    // Exactly at the cap, written in two halves: whole, and bare.
    let exact = "y".repeat(2_048);
    let pieces = Pieces {
        text: &exact,
        step: 1_024,
    };
    assert_eq!(
        value_of(None, Value::Display(&pieces)),
        whole_text(&exact, false)
    );
    // A value that was cut is never bare in a text line.
    let over = "y".repeat(2_049);
    assert_eq!(value_of(None, Value::Display(&over)), cut_text(&exact));
}

#[test]
fn bytes_are_cut_between_two_bytes() {
    // G20
    let bytes = vec![0xABu8; 10_000];
    assert_eq!(
        value_of(None, Value::Bytes(&bytes)),
        cut_text(&"ab".repeat(1_024))
    );
    // 1 024 bytes are 2 048 hex digits: whole.
    let exact = vec![0x01u8; 1_024];
    assert_eq!(
        value_of(None, Value::Bytes(&exact)),
        whole_text(&"01".repeat(1_024), false)
    );
    let over = vec![0x01u8; 1_025];
    assert_eq!(
        value_of(None, Value::Bytes(&over)),
        cut_text(&"01".repeat(1_024))
    );
    // An odd cap: half a byte is not written.
    assert_eq!(
        value_of(Some(5), Value::Bytes(&[1, 2, 3])),
        cut_text("0102")
    );
    assert_eq!(
        value_of(Some(6), Value::Bytes(&[1, 2, 3])),
        whole_text("010203", false)
    );
    assert_eq!(value_of(Some(1), Value::Bytes(&[1])), cut_text(""));
    assert_eq!(value_of(Some(0), Value::Bytes(&[])), whole_text("", true));
}

#[test]
fn a_value_cap_of_zero_and_one_past_any_limit() {
    // G34
    let raw = Pieces {
        text: "abc",
        step: 1,
    };
    let error = io::Error::other("abc");
    // With 0, every value that is not empty is just the cut mark.
    assert_eq!(value_of(Some(0), Value::Str("abc")), cut_text(""));
    assert_eq!(value_of(Some(0), Value::Str("é")), cut_text(""));
    assert_eq!(value_of(Some(0), Value::Bytes(&[1, 2])), cut_text(""));
    assert_eq!(value_of(Some(0), Value::Display(&raw)), cut_text(""));
    assert_eq!(value_of(Some(0), Value::Debug(&raw)), cut_text(""));
    let (shown, parsed) = value_of(Some(0), Value::Error(&error));
    assert_eq!(shown, format!("\"{CUT}\""));
    assert_eq!(
        parsed,
        Json::Object(vec![
            ("message".to_string(), Json::String(CUT.to_string())),
            ("causes".to_string(), Json::Array(Vec::new())),
        ])
    );
    // Empty values stay empty.
    assert_eq!(value_of(Some(0), Value::Str("")), whole_text("", true));
    assert_eq!(value_of(Some(0), Value::Bytes(&[])), whole_text("", true));
    // What is not text is never cut.
    let line = text_line(
        Some(0),
        "t",
        &"the message is not a value",
        &[
            Field::new("a", Value::Null),
            Field::new("b", true.to_value()),
            Field::new("c", i64::MIN.to_value()),
            Field::new("d", u64::MAX.to_value()),
            Field::new("e", f64::MIN.to_value()),
            Field::new("f", xbase::log::redacted()),
            Field::new("password", "x".to_value()),
        ],
    );
    assert_eq!(
        line,
        "INFO  t \"the message is not a value\" a=null b=true c=-9223372036854775808 \
         d=18446744073709551615 e=-1.7976931348623157e308 f=[redacted] password=[redacted]\n"
    );

    // `usize::MAX` is taken as 65 536, the largest cap there is. A value
    // far past the default cap is whole ...
    let big = "x".repeat(60_000);
    assert_eq!(
        value_of(Some(usize::MAX), Value::Str(&big)),
        whole_text(&big, false)
    );
    assert_eq!(
        value_of(Some(65_537), Value::Str(&big)),
        whole_text(&big, false)
    );
    // ... and a value past 65 536 bytes is not: the sink takes 65 536
    // bytes of it and no more.
    let taken = AtomicU64::new(0);
    let calls = AtomicU64::new(0);
    let flood = Flood {
        piece: "x",
        pieces: Some(70_000),
        obedient: false,
        taken: &taken,
        calls: &calls,
    };
    let fields = [Field::new("k", Value::Display(&flood))];
    let line = text_line(Some(usize::MAX), "t", &"m", &fields);
    // About 65 500 bytes fill the line; the writer stops there, below
    // the cap. The value is asked for its text twice: once to see
    // whether it fits whole, once to write it cut.
    assert!(taken.load(Ordering::Relaxed) <= 2 * 65_536);
    assert_eq!(calls.load(Ordering::Relaxed), 2 * 70_000);
    // Such a value is longer than a line can be. It is cut to the room
    // the line has (G76, defect D2 of the edge-case audit; it used to
    // be left out with its key).
    let head = "INFO  t \"m\" k=\"";
    let kept = FIELD_LIMIT - head.len() - 1 - "[format error]".len();
    assert_eq!(line, format!("{head}{}{CUT}\"\n", "x".repeat(kept)));
    assert!(line.len() <= FIELD_LIMIT + 1);
}

// ---------------------------------------------------------------------
// A value that never stops
// ---------------------------------------------------------------------

#[test]
fn a_display_value_of_a_gibibyte_is_stopped_at_the_cap() {
    // G23
    let kilobyte = "z".repeat(1_024);
    for obedient in [true, false] {
        // As a value: 1 048 576 pieces of 1 KiB.
        let taken = AtomicU64::new(0);
        let calls = AtomicU64::new(0);
        let flood = Flood {
            piece: &kilobyte,
            pieces: Some(1 << 20),
            obedient,
            taken: &taken,
            calls: &calls,
        };
        let line = text_line(
            None,
            "t",
            &"m",
            &[
                Field::new("k", Value::Display(&flood)),
                Field::new("after", 1.to_value()),
            ],
        );
        assert_eq!(
            line,
            format!("INFO  t \"m\" k=\"{}{CUT}\" after=1\n", "z".repeat(2_048))
        );
        // The sink took the cap and not one byte more, whatever the
        // value went on to do: nothing else was stored anywhere.
        assert_eq!(taken.load(Ordering::Relaxed), 2_048);
        if obedient {
            assert_eq!(calls.load(Ordering::Relaxed), 3);
        } else {
            assert_eq!(calls.load(Ordering::Relaxed), 1 << 20);
        }

        // As a `Debug` value in a JSON line.
        taken.store(0, Ordering::Relaxed);
        let (line, parsed) = json_line(None, "t", &"m", &[Field::new("k", Value::Debug(&flood))]);
        assert_eq!(taken.load(Ordering::Relaxed), 2_048);
        assert!(line.len() < 2_200);
        assert_eq!(
            parsed.get("k"),
            Some(&Json::String(format!("{}{CUT}", "z".repeat(2_048))))
        );

        // As the message.
        taken.store(0, Ordering::Relaxed);
        let line = text_line(None, "t", &flood, &[Field::new("after", 1.to_value())]);
        assert_eq!(
            line,
            format!("INFO  t \"{}{CUT}\" after=1\n", "z".repeat(8_192))
        );
        assert_eq!(taken.load(Ordering::Relaxed), 8_192);
    }
}

#[test]
fn a_value_that_writes_until_it_is_refused_does_end() {
    let taken = AtomicU64::new(0);
    let calls = AtomicU64::new(0);
    for piece in ["a", "é", "\u{1f600}", "\u{1}", "seven77"] {
        taken.store(0, Ordering::Relaxed);
        let flood = Flood {
            piece,
            pieces: None,
            obedient: true,
            taken: &taken,
            calls: &calls,
        };
        let (shown, _) = value_of(None, Value::Display(&flood));
        // The cap counts escaped bytes: U+0001 is five bytes in a text
        // line and six in a JSON line; the others are as long as they
        // are. `value_of` logs twice: once for each format.
        let (in_text, in_json) = match piece {
            "\u{1}" => (5, 6),
            other => (other.len(), other.len()),
        };
        let fit = 2_048 / in_text + 2_048 / in_json;
        assert_eq!(taken.load(Ordering::Relaxed), (fit * piece.len()) as u64);
        assert!(shown.ends_with(&format!("{CUT}\"")));
    }
}

#[test]
fn a_value_that_would_fill_the_line_is_stopped_early_and_cut() {
    // With the largest value cap, a value of control characters grows
    // past the line before it reaches its own cap. The writer stops
    // taking text as soon as the line is too long.
    let taken = AtomicU64::new(0);
    let calls = AtomicU64::new(0);
    for (piece, growth) in [
        ("\u{1}", 6u64),
        ("\u{1}\u{1}\u{1}\u{1}\u{1}\u{1}\u{1}\u{1}", 6),
        ("\"", 2),
    ] {
        for obedient in [true, false] {
            taken.store(0, Ordering::Relaxed);
            let flood = Flood {
                piece,
                pieces: Some(200_000),
                obedient,
                taken: &taken,
                calls: &calls,
            };
            let fields = [
                Field::new("first", "kept".to_value()),
                Field::new("k", Value::Display(&flood)),
                Field::new("after", 1.to_value()),
            ];
            let (line, parsed) = json_line(Some(65_536), "t", &"m", &fields);
            // The field that does not fit is set aside; the one after
            // it is written first (finding B9 of the wave 1 review), and
            // then the long one, cut to the room that is left (G76,
            // defect D2 of the edge-case audit).
            assert!(line.starts_with(
                "{\"level\":\"info\",\"target\":\"t\",\"msg\":\"m\",\"first\":\"kept\",\
                 \"after\":1,\"k\":\""
            ));
            assert!(line.ends_with(&format!("{CUT}\"}}\n")));
            assert!(line.len() <= FIELD_LIMIT + 2);
            assert!(line.len() > FIELD_LIMIT - 40);
            assert_eq!(parsed.get("fields_dropped"), None);
            let shown = parsed.get("k").and_then(Json::as_str).unwrap();
            let shown = shown.strip_suffix(CUT).unwrap();
            assert!(shown.chars().all(|c| piece.contains(c)));
            // Bytes taken, as escaped text, are about one line for each
            // of the two times the value is asked: not 200 000 pieces,
            // and not the 65 536 bytes of the cap times six.
            let escaped = taken.load(Ordering::Relaxed) * growth;
            assert!(escaped <= 2 * (LINE_MAX as u64 + 64), "{escaped}");
            assert!(escaped >= 2 * (FIELD_LIMIT as u64 - 200), "{escaped}");
        }
    }
}

// ---------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------

/// An error with a fixed text and, maybe, a cause.
#[derive(Debug)]
struct Link {
    text: String,
    cause: Option<Box<Link>>,
}

impl Link {
    fn chain(texts: &[&str]) -> Link {
        let mut error: Option<Link> = None;
        for text in texts.iter().rev() {
            error = Some(Link {
                text: text.to_string(),
                cause: error.map(Box::new),
            });
        }
        error.expect("an empty chain")
    }
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl StdError for Link {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.cause
            .as_deref()
            .map(|c| c as &(dyn StdError + 'static))
    }
}

fn error_object(message: &str, causes: &[&str]) -> Json {
    Json::Object(vec![
        ("message".to_string(), Json::String(message.to_string())),
        (
            "causes".to_string(),
            Json::Array(causes.iter().map(|c| Json::String(c.to_string())).collect()),
        ),
    ])
}

#[test]
fn an_error_has_one_budget_for_its_message_and_its_causes() {
    // 10 bytes: `aaaa` and `bbbb` fit, `cccc` is cut after two bytes,
    // `dddd` is left out.
    let error = Link::chain(&["aaaa", "bbbb", "cccc", "dddd"]);
    let (shown, parsed) = value_of(Some(10), Value::Error(&error));
    // In a text line the separators count: `aaaa: bbbb` is 10 bytes.
    assert_eq!(shown, format!("\"aaaa: bbbb{CUT}\""));
    assert_eq!(parsed, error_object("aaaa", &["bbbb", &format!("cc{CUT}")]));
    // The budget ends exactly at the end of a text: the next one is
    // only the mark.
    let (shown, parsed) = value_of(Some(8), Value::Error(&error));
    assert_eq!(shown, format!("\"aaaa: bb{CUT}\""));
    assert_eq!(parsed, error_object("aaaa", &["bbbb", CUT]));
    // The message alone is too long.
    let (_, parsed) = value_of(Some(3), Value::Error(&error));
    assert_eq!(parsed, error_object(&format!("aaa{CUT}"), &[]));
    // Everything fits.
    // In JSON the four texts are 16 bytes; in a text line the three
    // separators make it 22.
    let (shown, parsed) = value_of(Some(16), Value::Error(&error));
    assert_eq!(shown, format!("\"aaaa: bbbb: cccc{CUT}\""));
    assert_eq!(parsed, error_object("aaaa", &["bbbb", "cccc", "dddd"]));
    let (shown, _) = value_of(Some(22), Value::Error(&error));
    assert_eq!(shown, "\"aaaa: bbbb: cccc: dddd\"");
    let (shown, _) = value_of(Some(21), Value::Error(&error));
    assert_eq!(shown, format!("\"aaaa: bbbb: cccc: ddd{CUT}\""));
}

#[test]
fn a_long_chain_of_long_causes_stays_inside_the_value_cap() {
    let long = "e".repeat(1_000);
    let texts = vec![long.as_str(); 100];
    let error = Link::chain(&texts);
    let (shown, parsed) = value_of(None, Value::Error(&error));
    // 2 048 bytes of text and separators, the mark, two quotes.
    assert_eq!(shown.len(), 2_048 + CUT.len() + 2);
    assert!(shown.ends_with(&format!("{CUT}\"")));
    let tail = format!("{}{CUT}", "e".repeat(48));
    assert_eq!(parsed, error_object(&long, &[&long, &tail]));
    // With room for all the text, the walk still ends after 32 causes.
    let short = vec!["e"; 100];
    let error = Link::chain(&short);
    let (_, parsed) = value_of(None, Value::Error(&error));
    assert_eq!(parsed, error_object("e", &["e"; 32]));
}

#[test]
fn the_code_and_kind_of_an_error_are_written_even_when_its_text_is_cut() {
    let error = xbase::Error::invalid_input("app.request.bad", "x".repeat(5_000))
        .with_source(io::Error::other("cause"));
    let (_, parsed) = value_of(None, error.to_value());
    assert_eq!(
        parsed,
        Json::Object(vec![
            (
                "message".to_string(),
                Json::String(format!("{}{CUT}", "x".repeat(2_048)))
            ),
            (
                "code".to_string(),
                Json::String("app.request.bad".to_string())
            ),
            (
                "kind".to_string(),
                Json::String("invalid_input".to_string())
            ),
            ("causes".to_string(), Json::Array(Vec::new())),
        ])
    );
}

// ---------------------------------------------------------------------
// The fields of one record, and the line
// ---------------------------------------------------------------------

#[test]
fn sixty_four_fields_are_written_and_more_are_counted() {
    // G32
    let names: Vec<String> = (0..1_000).map(|n| format!("k{n}")).collect();
    for count in [0usize, 1, 63, 64, 65, 66, 1_000] {
        let fields: Vec<Field<'_>> = names[..count]
            .iter()
            .enumerate()
            .map(|(n, name)| Field::new(name, Value::U64(n as u64)))
            .collect();
        let written = count.min(64);
        let mut text = String::from("INFO  t \"m\"");
        let mut json = String::from("{\"level\":\"info\",\"target\":\"t\",\"msg\":\"m\"");
        for n in 0..written {
            text.push_str(&format!(" k{n}={n}"));
            json.push_str(&format!(",\"k{n}\":{n}"));
        }
        if count > 64 {
            text.push_str(&format!(" fields_dropped={}", count - 64));
            json.push_str(&format!(",\"fields_dropped\":{}", count - 64));
        }
        text.push('\n');
        json.push_str("}\n");
        assert_eq!(text_line(None, "t", &"m", &fields), text, "{count} fields");
        assert_eq!(
            json_line(None, "t", &"m", &fields).0,
            json,
            "{count} fields"
        );
    }
}

#[test]
fn a_field_named_like_the_count_cannot_take_its_place() {
    let mut fields = vec![Field::new("fields_dropped", "fake".to_value())];
    fields.extend((0..64).map(|_| Field::new("x", Value::Null)));
    let line = text_line(None, "t", &"m", &fields);
    assert!(line.starts_with("INFO  t \"m\" fields_dropped_2=fake x=null x_2=null "));
    assert!(line.ends_with(" x_63=null fields_dropped=1\n"));
    let (_, parsed) = json_line(None, "t", &"m", &fields);
    assert_eq!(parsed.get("fields_dropped").and_then(Json::as_u64), Some(1));
    assert_eq!(
        parsed.get("fields_dropped_2"),
        Some(&Json::String("fake".to_string()))
    );
    assert_eq!(parsed.keys().len(), 3 + 64 + 1);
}

#[test]
fn a_record_longer_than_a_line_keeps_whole_fields_and_cuts_one() {
    // G33
    // All 64 fields are of one size here, so the ones that fit whole
    // are the first ones. The first that does not is written after
    // them, cut to the room that is left (defect D2 of the edge-case
    // audit; before, it was left out whole). The rest find no room and
    // are counted. What happens to a small field after a large one is
    // in `later_fields_survive_hostile_earlier_values`.
    let names: Vec<String> = (0..64).map(|n| format!("k{n:02}")).collect();
    // Sixty-four values of 2 048 bytes are twice a line.
    let samples = [
        "x".repeat(2_048),
        "x y ".repeat(512),
        "\u{1}".repeat(2_048),
        "\"\\".repeat(1_024),
        "\u{1f600}".repeat(512),
        "\u{e0001}".repeat(512),
    ];
    for value in &samples {
        let fields: Vec<Field<'_>> = names
            .iter()
            .map(|n| Field::new(n, Value::Str(value)))
            .collect();

        // What one such value looks like in a line (cut at the value
        // cap when its escaped form is longer than that).
        let (_, alone) = json_line(None, "t", &"m", &[Field::new("k", Value::Str(value))]);
        let expected = alone.get("k").unwrap().clone();
        let whole_text = expected.as_str().unwrap();
        let whole_text = whole_text.strip_suffix(CUT).unwrap_or(whole_text);
        let (line, parsed) = json_line(None, "t", &"m", &fields);
        assert!(line.len() <= LINE_MAX);
        let keys = parsed.keys();
        // The fields that are whole are the first ones.
        assert_eq!(keys[..3], ["level", "target", "msg"]);
        let whole = keys[3..]
            .iter()
            .take_while(|key| parsed.get(key) == Some(&expected))
            .count();
        assert!(whole > 0 && whole < 63, "{whole}");
        for (n, key) in keys[3..3 + whole].iter().enumerate() {
            assert_eq!(*key, names[n]);
        }
        // Then the next field, cut to what was left: a shorter start of
        // the same text, and the mark.
        assert_eq!(keys[3 + whole], names[whole]);
        let cut = parsed.get(&names[whole]).and_then(Json::as_str).unwrap();
        let cut = cut.strip_suffix(CUT).expect("the cut field has no mark");
        assert!(cut.len() < whole_text.len());
        assert!(whole_text.starts_with(cut));
        assert_eq!(keys[3 + whole + 1], "fields_dropped");
        assert_eq!(keys.len(), 3 + whole + 2);
        assert_eq!(
            parsed.get("fields_dropped").and_then(Json::as_u64),
            Some(64 - whole as u64 - 1)
        );
        // The line is full: no room was given away.
        let tail = format!(",\"fields_dropped\":{}}}\n", 64 - whole - 1);
        let used = line.len() - tail.len();
        assert!(used <= FIELD_LIMIT);
        assert!(used > FIELD_LIMIT - 40, "{used}");

        let line = text_line(None, "t", &"m", &fields);
        assert!(line.len() <= LINE_MAX);
        let (body, count) = line
            .strip_suffix('\n')
            .unwrap()
            .rsplit_once(" fields_dropped=")
            .expect("no count of dropped fields");
        let dropped: usize = count.parse().unwrap();
        let written = 64 - dropped;
        assert!(written > 1 && written < 64);
        assert!(body.len() <= FIELD_LIMIT);
        assert!(body.len() > FIELD_LIMIT - 40, "{}", body.len());
        // The last field that is there is the cut one: it ends with the
        // mark and a quote. The one before it is whole: it ends as a
        // value ends.
        assert!(body.ends_with(&format!("{CUT}\"")));
        let last = format!(" {}=", names[written - 1]);
        let (before, _) = body.rsplit_once(&last).expect("the last field is missing");
        let last_whole = format!(" {}=", names[written - 2]);
        let (_, whole_value) = before
            .rsplit_once(&last_whole)
            .expect("the last whole field is missing");
        let full = text_line(None, "t", &"m", &[Field::new("k", Value::Str(value))]);
        assert_eq!(
            whole_value,
            full.strip_prefix("INFO  t \"m\" k=")
                .unwrap()
                .trim_end_matches('\n')
        );
        assert!(!body.contains(&format!(" {}=", names[written])));
    }
}

#[test]
fn the_line_limit_to_the_byte() {
    // One bare value fills the line exactly up to where the room for
    // `fields_dropped` begins.
    let head = "INFO  t \"m\" k=";
    let fits = "v".repeat(FIELD_LIMIT - head.len());
    let line = text_line(
        Some(65_536),
        "t",
        &"m",
        &[Field::new("k", Value::Str(&fits))],
    );
    assert_eq!(line.len(), FIELD_LIMIT + 1);
    assert_eq!(line, format!("{head}{fits}\n"));
    // One byte more and the field does not fit whole. It is cut to the
    // room there is: two quotes and the longest mark (14 bytes) must
    // fit after what is kept (G76, defect D2 of the edge-case audit;
    // before, the field was left out with its key).
    let reserve = 2 + "[format error]".len();
    let over = "v".repeat(FIELD_LIMIT - head.len() + 1);
    let line = text_line(
        Some(65_536),
        "t",
        &"m",
        &[Field::new("k", Value::Str(&over))],
    );
    let kept = "v".repeat(FIELD_LIMIT - head.len() - reserve);
    assert_eq!(line, format!("{head}\"{kept}{CUT}\"\n"));
    // The fields before it stay, the fields after it are written
    // first (finding B9 of the wave 1 review; before that, every field
    // after it was lost), and then the long one, cut.
    let fields = [
        Field::new("a", 1.to_value()),
        Field::new("k", Value::Str(&over)),
        Field::new("b", 2.to_value()),
        Field::new("c", 3.to_value()),
    ];
    let line = text_line(Some(65_536), "t", &"m", &fields);
    let head_abc = "INFO  t \"m\" a=1 b=2 c=3 k=";
    let kept = "v".repeat(FIELD_LIMIT - head_abc.len() - reserve);
    assert_eq!(line, format!("{head_abc}\"{kept}{CUT}\"\n"));

    // The same for JSON.
    let head = "{\"level\":\"info\",\"target\":\"t\",\"msg\":\"m\",\"k\":\"";
    let fits = "v".repeat(FIELD_LIMIT - head.len() - 1);
    let (line, _) = json_line(
        Some(65_536),
        "t",
        &"m",
        &[Field::new("k", Value::Str(&fits))],
    );
    assert_eq!(line.len(), FIELD_LIMIT + 2);
    assert_eq!(line, format!("{head}{fits}\"}}\n"));
    let over = "v".repeat(FIELD_LIMIT - head.len());
    let (line, _) = json_line(Some(65_536), "t", &"m", &fields_with(&over));
    let head_abc =
        "{\"level\":\"info\",\"target\":\"t\",\"msg\":\"m\",\"a\":1,\"b\":2,\"c\":3,\"k\":\"";
    let kept = "v".repeat(FIELD_LIMIT - head_abc.len() - 1 - "[format error]".len());
    assert_eq!(line, format!("{head_abc}{kept}{CUT}\"}}\n"));
    assert!(line.len() <= FIELD_LIMIT + 2);

    // Room that a large field could not use is there for a later one:
    // a value one byte too long is set aside, and a value that fits to
    // the byte, after it, is written. Then nothing is left for the
    // first one, not even for its key and a mark, so it is lost, and so
    // is the number after it.
    let head = "INFO  t \"m\" b=";
    let exact = "v".repeat(FIELD_LIMIT - head.len());
    let over = "v".repeat(FIELD_LIMIT - head.len() + 1);
    let fields = [
        Field::new("k", Value::Str(&over)),
        Field::new("b", Value::Str(&exact)),
        Field::new("c", 3.to_value()),
    ];
    let line = text_line(Some(65_536), "t", &"m", &fields);
    assert_eq!(line, format!("{head}{exact} fields_dropped=2\n"));
    assert!(line.len() <= LINE_MAX);
}

fn fields_with(big: &str) -> [Field<'_>; 4] {
    [
        Field::new("a", 1.to_value()),
        Field::new("k", Value::Str(big)),
        Field::new("b", 2.to_value()),
        Field::new("c", 3.to_value()),
    ]
}

#[test]
fn both_reasons_to_drop_fields_are_counted_together() {
    // 100 fields; the third is too long for the line. 36 are left out,
    // the ones past the 64th. The third is written last, cut. (Before
    // finding B9 of the wave 1 review was fixed, every field from the
    // third on was lost: 98. Before defect D2 of the edge-case audit
    // was fixed, the third was lost too: 37.)
    let big = "v".repeat(65_536);
    let names: Vec<String> = (0..100).map(|n| format!("k{n}")).collect();
    let fields: Vec<Field<'_>> = names
        .iter()
        .enumerate()
        .map(|(n, name)| {
            let value = if n == 2 {
                Value::Str(&big)
            } else {
                Value::Bool(true)
            };
            Field::new(name, value)
        })
        .collect();
    let kept: Vec<usize> = (0..64).filter(|n| *n != 2).collect();
    let line = text_line(Some(65_536), "t", &"m", &fields);
    let shown: String = kept.iter().map(|n| format!(" k{n}=true")).collect();
    let start = format!("INFO  t \"m\"{shown} k2=\"vvv");
    assert!(line.starts_with(&start), "{}", &line[..start.len()]);
    assert!(line.ends_with(&format!("vvv{CUT}\" fields_dropped=36\n")));
    assert_eq!(
        line.matches('v').count() + start.len() - 3,
        FIELD_LIMIT - 15
    );
    let (line, parsed) = json_line(Some(65_536), "t", &"m", &fields);
    let shown: String = kept.iter().map(|n| format!(",\"k{n}\":true")).collect();
    let start = format!("{{\"level\":\"info\",\"target\":\"t\",\"msg\":\"m\"{shown},\"k2\":\"vvv");
    assert!(line.starts_with(&start));
    assert!(line.ends_with(&format!("vvv{CUT}\",\"fields_dropped\":36}}\n")));
    assert_eq!(parsed.keys().len(), 3 + 64 + 1);
}

#[test]
fn later_fields_survive_hostile_earlier_values() {
    // G65 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Finding B9 of the wave 1 review, with the record of the review: a
    // request whose headers are made of control characters, and after
    // them the two fields an audit needs. With the old rules six such
    // values were enough to push `user` and `ip` out of a JSON line.
    let hostile = "\u{1}".repeat(2_048);
    let hostile_message = "\u{1}".repeat(8_192);
    for early in [0usize, 1, 6, 7, 8, 18] {
        let names: Vec<String> = (0..early).map(|n| format!("header{n}")).collect();
        let mut fields: Vec<Field<'_>> = names
            .iter()
            .map(|name| Field::new(name, Value::Str(&hostile)))
            .collect();
        fields.push(Field::new("user", "mallory".to_value()));
        fields.push(Field::new("ip", "203.0.113.9".to_value()));
        for message in ["login failed", hostile_message.as_str()] {
            let (line, parsed) = json_line(None, "audit", &message, &fields);
            assert_eq!(parsed.get("user").and_then(Json::as_str), Some("mallory"));
            assert_eq!(parsed.get("ip").and_then(Json::as_str), Some("203.0.113.9"));
            assert_eq!(parsed.get("fields_dropped"), None, "{early}");
            assert!(line.ends_with(",\"user\":\"mallory\",\"ip\":\"203.0.113.9\"}\n"));
            let line = text_line(None, "audit", &message, &fields);
            assert!(line.ends_with(" user=mallory ip=203.0.113.9\n"), "{early}");
        }
    }

    // With the largest value cap one value can be longer than a line.
    // It is set aside; what comes after it is written first. Then the
    // first of the long ones fills what is left, cut, and the count
    // says that the two others found no room.
    let huge = "\u{1}".repeat(65_536);
    let fields = [
        Field::new("ua", Value::Str(&huge)),
        Field::new("referer", Value::Str(&huge)),
        Field::new("user", "mallory".to_value()),
        Field::new("path", Value::Str(&huge)),
        Field::new("ip", "203.0.113.9".to_value()),
    ];
    let (line, parsed) = json_line(Some(65_536), "audit", &"login failed", &fields);
    assert!(line.starts_with(
        "{\"level\":\"info\",\"target\":\"audit\",\"msg\":\"login failed\",\
         \"user\":\"mallory\",\"ip\":\"203.0.113.9\",\"ua\":\"\\u0001"
    ));
    assert!(line.ends_with(&format!("\\u0001{CUT}\",\"fields_dropped\":2}}\n")));
    assert_eq!(parsed.get("fields_dropped").and_then(Json::as_u64), Some(2));
    assert_eq!(parsed.get("user").and_then(Json::as_str), Some("mallory"));
    assert_eq!(parsed.get("ip").and_then(Json::as_str), Some("203.0.113.9"));
    assert_eq!(parsed.get("referer"), None);
    assert_eq!(parsed.get("path"), None);
    let line = text_line(Some(65_536), "audit", &"login failed", &fields);
    assert!(
        line.starts_with("INFO  audit \"login failed\" user=mallory ip=203.0.113.9 ua=\"\\u{1}")
    );
    assert!(line.ends_with(&format!("\\u{{1}}{CUT}\" fields_dropped=2\n")));
    assert!(line.len() <= LINE_MAX);
}

#[test]
fn the_count_of_dropped_fields_always_fits() {
    // G65 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Finding B9, part (c): a line filled to the last byte that fields
    // may use still has room for the count, and is one valid line.
    let names: Vec<String> = (0..64).map(|n| format!("k{n}")).collect();
    for size in [1_100usize, 2_047, 2_048, 30_000, 65_400, 65_536] {
        let value = "v".repeat(size);
        let fields: Vec<Field<'_>> = names
            .iter()
            .map(|n| Field::new(n, Value::Str(&value)))
            .collect();
        let line = text_line(Some(65_536), "t", &"m", &fields);
        assert!(line.len() <= LINE_MAX);
        let (body, count) = line.trim_end().rsplit_once(" fields_dropped=").unwrap();
        assert!(body.len() <= FIELD_LIMIT);
        assert!(count.parse::<usize>().unwrap() >= 1);
        let (line, parsed) = json_line(Some(65_536), "t", &"m", &fields);
        assert!(line.len() <= LINE_MAX);
        assert!(parsed.get("fields_dropped").and_then(Json::as_u64).unwrap() >= 1);
        assert_eq!(parsed.keys().last().copied(), Some("fields_dropped"));
    }
}

#[test]
fn the_worst_record_still_gives_a_line_inside_the_limit() {
    // Everything at its cap or past it, all of it text that grows most
    // when escaped.
    let nasty = "\u{1}".repeat(70_000);
    let names: Vec<String> = (0..80)
        .map(|n| format!("{}{n}", "\u{1}".repeat(70)))
        .collect();
    let error = Link::chain(&[&nasty, &nasty, &nasty]);
    let pieces = Pieces {
        text: &nasty,
        step: 999,
    };
    for cap in [None, Some(0), Some(1), Some(10_922), Some(65_536)] {
        let fields: Vec<Field<'_>> = names
            .iter()
            .enumerate()
            .map(|(n, name)| {
                let value = match n % 5 {
                    0 => Value::Str(&nasty),
                    1 => Value::Display(&pieces),
                    2 => Value::Debug(&pieces),
                    3 => Value::Error(&error),
                    _ => Value::Bytes(nasty.as_bytes()),
                };
                Field::new(name, value)
            })
            .collect();
        let line = text_line(cap, &nasty, &nasty, &fields);
        assert!(line.len() <= LINE_MAX);
        assert!(line.contains(" fields_dropped="));
        let (line, parsed) = json_line(cap, &nasty, &nasty, &fields);
        assert!(line.len() <= LINE_MAX);
        assert!(parsed.get("fields_dropped").and_then(Json::as_u64).unwrap() >= 16);
    }
}

// ---------------------------------------------------------------------
// Writers that fail
// ---------------------------------------------------------------------

/// Fails every write.
struct Broken;

impl Write for Broken {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::BrokenPipe,
            "the pipe is closed",
        ))
    }

    fn flush(&mut self) -> io::Result<()> {
        Err(io::Error::other("cannot flush"))
    }
}

#[test]
fn a_writer_that_always_fails_is_counted_and_the_caller_goes_on() {
    // G35
    let before = stats();
    let text = Logger::new(TextSink::new(Broken));
    let json = Logger::new(JsonSink::new(Broken));
    for n in 0..5 {
        text.log(Level::Error, "t", &"lost", &[Field::new("n", n.to_value())]);
        json.log(Level::Error, "t", &"lost", &[Field::new("n", n.to_value())]);
    }
    text.flush();
    json.flush();
    let after = stats();
    // Other tests of this file add to the same counters at the same
    // time, so the count can be higher, never lower.
    assert!(
        after.write_errors >= before.write_errors + 12,
        "{before:?} {after:?}"
    );
}

/// Takes one byte for each call.
#[derive(Clone, Default)]
struct OneByte {
    bytes: Arc<Mutex<Vec<u8>>>,
    calls: Arc<AtomicUsize>,
}

impl Write for OneByte {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        match bytes.first() {
            Some(first) => {
                self.bytes.lock().unwrap().push(*first);
                Ok(1)
            }
            None => Ok(0),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_writer_that_takes_one_byte_at_a_time_gets_the_whole_line() {
    // G36
    let writer = OneByte::default();
    let logger = Logger::new(TextSink::new(writer.clone()).timestamps(false));
    logger.log(
        Level::Info,
        "t",
        &"slow \u{1f600}",
        &[Field::new("n", 1.to_value())],
    );
    logger.log(Level::Info, "t", &"second", &[]);
    let expected = "INFO  t \"slow \u{1f600}\" n=1\nINFO  t \"second\"\n";
    assert_eq!(
        String::from_utf8(writer.bytes.lock().unwrap().clone()).unwrap(),
        expected
    );
    assert_eq!(writer.calls.load(Ordering::Relaxed), expected.len());

    let writer = OneByte::default();
    let logger = Logger::new(JsonSink::new(writer.clone()).timestamps(false));
    logger.log(Level::Info, "t", &"slow", &[]);
    assert_eq!(
        String::from_utf8(writer.bytes.lock().unwrap().clone()).unwrap(),
        "{\"level\":\"info\",\"target\":\"t\",\"msg\":\"slow\"}\n"
    );
}

/// Misbehaves in the way its script says, one entry for each call.
#[derive(Clone)]
struct Scripted {
    script: Arc<Mutex<Vec<Act>>>,
    bytes: Arc<Mutex<Vec<u8>>>,
    writes: Arc<Mutex<Vec<Vec<u8>>>>,
    flushes: Arc<AtomicUsize>,
}

#[derive(Clone, Copy)]
enum Act {
    Panic,
    Interrupted,
    Zero,
    Fail,
    /// Takes at most this many bytes.
    Take(usize),
}

impl Scripted {
    /// The acts are played in order; after them every call works.
    fn new(acts: &[Act]) -> Scripted {
        Scripted {
            script: Arc::new(Mutex::new(acts.iter().rev().copied().collect())),
            bytes: Arc::default(),
            writes: Arc::default(),
            flushes: Arc::default(),
        }
    }

    fn text(&self) -> String {
        String::from_utf8(self.bytes.lock().unwrap().clone()).unwrap()
    }
}

impl Write for Scripted {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // The lock is given back before anything else happens, so the
        // script itself is never poisoned.
        let act = self.script.lock().unwrap().pop();
        match act {
            Some(Act::Panic) => panic!("the writer panics (this is a test)"),
            Some(Act::Interrupted) => Err(io::Error::from(io::ErrorKind::Interrupted)),
            Some(Act::Zero) => Ok(0),
            Some(Act::Take(most)) => {
                let taken = &bytes[..most.min(bytes.len())];
                self.bytes.lock().unwrap().extend_from_slice(taken);
                Ok(taken.len())
            }
            Some(Act::Fail) => Err(io::Error::other("the disk is full")),
            None => {
                self.bytes.lock().unwrap().extend_from_slice(bytes);
                self.writes.lock().unwrap().push(bytes.to_vec());
                Ok(bytes.len())
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flushes.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

#[test]
fn a_writer_that_panics_is_caught_and_the_next_record_is_written() {
    // G37
    for json in [false, true] {
        let writer = Scripted::new(&[Act::Panic]);
        let logger = if json {
            Logger::new(JsonSink::new(writer.clone()).timestamps(false))
        } else {
            Logger::new(TextSink::new(writer.clone()).timestamps(false))
        };
        let before = stats();
        // The writer panics while the sink holds its lock: the lock is
        // poisoned from here on.
        logger.log(Level::Info, "t", &"first", &[]);
        let middle = stats();
        assert!(
            middle.sink_panics > before.sink_panics,
            "{before:?} {middle:?}"
        );
        assert_eq!(writer.text(), "");
        // The caller is still here, and the next records go through.
        logger.log(Level::Info, "t", &"second", &[]);
        logger.log(Level::Info, "t", &"third", &[]);
        logger.flush();
        let text = writer.text();
        // Nobody can say how much a writer wrote before it panicked,
        // so the next record begins with a line break (finding S3 of
        // the security review). This writer had written nothing: the
        // price is one empty line.
        assert!(text.starts_with('\n'), "{text:?}");
        assert_eq!(text.lines().filter(|line| !line.is_empty()).count(), 2);
        assert_eq!(text.lines().count(), 3, "{text:?}");
        assert!(text.contains("second") && text.contains("third") && !text.contains("first"));
        assert_eq!(writer.flushes.load(Ordering::Relaxed), 1);
    }
}

#[test]
fn a_writer_that_is_interrupted_is_tried_again() {
    let writer = Scripted::new(&[Act::Interrupted, Act::Interrupted]);
    let logger = Logger::new(TextSink::new(writer.clone()).timestamps(false));
    logger.log(Level::Info, "t", &"again", &[]);
    assert_eq!(writer.text(), "INFO  t \"again\"\n");
}

/// Answers every write with `Interrupted`, and counts the calls.
#[derive(Clone, Default)]
struct AlwaysInterrupted(Arc<AtomicUsize>);

impl Write for AlwaysInterrupted {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(io::ErrorKind::Interrupted.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_writer_that_is_interrupted_for_ever_does_not_hold_the_log_call() {
    // G64 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Finding B5 of the wave 1 review: std's `write_all` retries an
    // interrupted write without a limit, so this call never came back,
    // with the lock of the sink held. Now an interrupted write is tried
    // again 1 024 times; the 1 025th interrupted write in a row is a
    // write error (defect D6 of the edge-case audit: the same count as
    // for the random source). The work runs on a thread of its own, so that a hang
    // fails the test and does not stop the run.
    for json in [false, true] {
        let writer = AlwaysInterrupted::default();
        let calls = Arc::clone(&writer.0);
        let logger = if json {
            Logger::new(JsonSink::new(writer).timestamps(false))
        } else {
            Logger::new(TextSink::new(writer).timestamps(false))
        };
        let (sender, receiver) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let before = stats();
            logger.log(Level::Info, "t", &"first", &[]);
            logger.log(Level::Info, "t", &"second", &[]);
            let _ = sender.send((before, stats()));
        });
        let (before, after) = receiver
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("the log call did not come back: it retries for ever");
        worker.join().unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2 * 1_025);
        assert!(
            after.write_errors >= before.write_errors + 2,
            "{before:?} {after:?}"
        );
    }
}

#[test]
fn interrupted_writes_in_the_middle_of_a_line_are_retried() {
    // G64 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // 1 023 interrupted writes before each piece are fine: the count
    // starts again after every write that took something.
    let mut acts = Vec::new();
    for _ in 0..3 {
        acts.extend(std::iter::repeat_n(Act::Interrupted, 1_023));
        acts.push(Act::Take(4));
    }
    let writer = Scripted::new(&acts);
    let logger = Logger::new(TextSink::new(writer.clone()).timestamps(false));
    logger.log(Level::Info, "t", &"again", &[]);
    assert_eq!(writer.text(), "INFO  t \"again\"\n");
}

#[test]
fn a_writer_that_takes_nothing_or_fails_once_loses_only_that_record() {
    let writer = Scripted::new(&[Act::Zero, Act::Fail]);
    let logger = Logger::new(TextSink::new(writer.clone()).timestamps(false));
    let before = stats();
    logger.log(Level::Info, "t", &"one", &[]);
    logger.log(Level::Info, "t", &"two", &[]);
    let after = stats();
    assert!(
        after.write_errors >= before.write_errors + 2,
        "{before:?} {after:?}"
    );
    logger.log(Level::Info, "t", &"three", &[]);
    assert_eq!(writer.text(), "INFO  t \"three\"\n");
}

#[test]
fn each_record_is_one_write_and_nothing_is_held_back() {
    let writer = Scripted::new(&[]);
    let sink = TextSink::new(writer.clone())
        .timestamps(false)
        .max_value_bytes(65_536);
    let logger = Logger::new(sink);
    let big = "v".repeat(60_000);
    logger.log(Level::Info, "t", &"one", &[]);
    // After each call the bytes are with the writer already.
    assert_eq!(writer.text(), "INFO  t \"one\"\n");
    logger.log(
        Level::Info,
        "t",
        &"two",
        &[Field::new("k", Value::Str(&big))],
    );
    logger.log(Level::Info, "t", &"three", &[]);
    let writes = writer.writes.lock().unwrap().clone();
    assert_eq!(writes.len(), 3);
    for write in &writes {
        assert_eq!(write.iter().filter(|&&b| b == b'\n').count(), 1);
        assert_eq!(write.last(), Some(&b'\n'));
    }
    assert_eq!(writes[1].len(), "INFO  t \"two\" k=\n".len() + 60_000);
    // The sink never flushes by itself; a flush of the logger reaches
    // the writer.
    assert_eq!(writer.flushes.load(Ordering::Relaxed), 0);
    logger.flush();
    assert_eq!(writer.flushes.load(Ordering::Relaxed), 1);

    let writer = Scripted::new(&[]);
    let logger = Logger::new(JsonSink::new(writer.clone()).timestamps(false));
    logger.log(Level::Info, "t", &"one", &[]);
    logger.log(Level::Info, "t", &"two", &[]);
    assert_eq!(writer.writes.lock().unwrap().len(), 2);
    assert_eq!(writer.flushes.load(Ordering::Relaxed), 0);
    logger.flush();
    assert_eq!(writer.flushes.load(Ordering::Relaxed), 1);
}

#[test]
fn a_level_below_the_one_of_the_logger_writes_nothing() {
    let writer = Scripted::new(&[]);
    let logger = Logger::new(TextSink::new(writer.clone())).with_level(LevelFilter::Warn);
    logger.log(Level::Info, "t", &"quiet", &[]);
    assert_eq!(writer.text(), "");
    logger.log(Level::Warn, "t", &"loud", &[]);
    assert_eq!(writer.writes.lock().unwrap().len(), 1);
}

// ---------------------------------------------------------------------
// Many threads
// ---------------------------------------------------------------------

const THREADS: usize = 8;
const RECORDS: usize = 2_000;

/// Logs `RECORDS` records from each of `THREADS` threads. The fields
/// make lines of very different lengths.
fn log_from_many_threads(logger: &Logger) {
    std::thread::scope(|scope| {
        for thread in 0..THREADS {
            let logger = logger.clone();
            scope.spawn(move || {
                for n in 0..RECORDS {
                    let filler = "abcdefghij".repeat(n % 97);
                    logger.log(
                        Level::Info,
                        "many",
                        &"a line",
                        &[
                            Field::new("thread", thread.to_value()),
                            Field::new("n", n.to_value()),
                            Field::new("filler", Value::Str(&filler)),
                            Field::new("end", "END".to_value()),
                        ],
                    );
                }
            });
        }
    });
}

/// Checks one line of `log_from_many_threads` and gives (thread, n).
fn check_threaded_line(line: &str) -> (usize, usize) {
    let parsed = json::parse_line(line).unwrap_or_else(|e| panic!("{e}: {line:?}"));
    assert_eq!(
        parsed.keys(),
        ["level", "target", "msg", "thread", "n", "filler", "end"]
    );
    let thread = parsed.get("thread").and_then(Json::as_u64).unwrap() as usize;
    let n = parsed.get("n").and_then(Json::as_u64).unwrap() as usize;
    assert_eq!(parsed.get("msg"), Some(&Json::String("a line".to_string())));
    assert_eq!(
        parsed.get("filler"),
        Some(&Json::String("abcdefghij".repeat(n % 97)))
    );
    assert_eq!(parsed.get("end"), Some(&Json::String("END".to_string())));
    (thread, n)
}

#[test]
fn lines_of_eight_threads_never_mix() {
    // G40
    // Through a writer: all 16 000 lines, each complete.
    let out = Shared::default();
    let logger = Logger::new(JsonSink::new(out.clone()).timestamps(false));
    log_from_many_threads(&logger);
    let text = out.text();
    assert!(text.ends_with('\n'));
    let mut seen = vec![vec![false; RECORDS]; THREADS];
    let mut next = [0usize; THREADS];
    let mut count = 0;
    for line in text.split_inclusive('\n') {
        let (thread, n) = check_threaded_line(line);
        assert!(!seen[thread][n], "line {thread}/{n} is there twice");
        seen[thread][n] = true;
        // The lines of one thread stay in their order.
        assert_eq!(n, next[thread]);
        next[thread] += 1;
        count += 1;
    }
    assert_eq!(count, THREADS * RECORDS);

    // The same through a text sink: every line has the full shape.
    let out = Shared::default();
    let logger = Logger::new(TextSink::new(out.clone()).timestamps(false));
    log_from_many_threads(&logger);
    let text = out.text();
    assert_eq!(text.lines().count(), THREADS * RECORDS);
    for line in text.lines() {
        assert!(
            line.starts_with("INFO  many \"a line\" thread="),
            "{line:?}"
        );
        assert!(line.ends_with(" end=END"), "{line:?}");
        assert_eq!(line.matches(" end=END").count(), 1, "{line:?}");
    }

    // Into a `MemorySink`. It keeps 10 000 lines (G42), so of the
    // 16 000 the newest 10 000 are there: complete, none mixed, none
    // twice, and for each thread a run without a gap up to its end.
    let sink = MemorySink::json();
    let logger = Logger::new(sink.clone());
    log_from_many_threads(&logger);
    let lines = sink.lines();
    assert_eq!(lines.len(), 10_000);
    let mut firsts: Vec<Option<usize>> = vec![None; THREADS];
    let mut lasts: Vec<Option<usize>> = vec![None; THREADS];
    for line in &lines {
        let (thread, n) = check_threaded_line(&format!("{line}\n"));
        match lasts[thread] {
            Some(last) => assert_eq!(n, last + 1, "a gap in thread {thread}"),
            None => firsts[thread] = Some(n),
        }
        lasts[thread] = Some(n);
    }
    for thread in 0..THREADS {
        if firsts[thread].is_some() {
            assert_eq!(lasts[thread], Some(RECORDS - 1));
        }
    }
}

// ---------------------------------------------------------------------
// The memory sink
// ---------------------------------------------------------------------

#[test]
fn a_memory_sink_keeps_the_newest_10_000_lines() {
    // G42
    for sink in [MemorySink::text(), MemorySink::json()] {
        let logger = Logger::new(sink.clone());
        for n in 0..9_999 {
            logger.log(Level::Info, "t", &n, &[]);
        }
        assert_eq!(sink.lines().len(), 9_999);
        logger.log(Level::Info, "t", &9_999, &[]);
        let lines = sink.lines();
        assert_eq!(lines.len(), 10_000);
        assert!(lines[0].contains("\"0\""), "{}", lines[0]);
        // One more: the oldest goes.
        logger.log(Level::Info, "t", &10_000, &[]);
        let lines = sink.lines();
        assert_eq!(lines.len(), 10_000);
        assert!(lines[0].contains("\"1\""), "{}", lines[0]);
        assert!(lines[9_999].contains("\"10000\""), "{}", lines[9_999]);
        for n in 10_001..10_005 {
            logger.log(Level::Info, "t", &n, &[]);
        }
        let lines = sink.lines();
        assert_eq!(lines.len(), 10_000);
        assert!(lines[0].contains("\"5\""), "{}", lines[0]);
        assert!(lines[9_999].contains("\"10004\""), "{}", lines[9_999]);
        // In order, without a gap.
        for (at, line) in lines.iter().enumerate() {
            assert!(line.contains(&format!("\"{}\"", at + 5)), "{line}");
        }
        // After `clear` it fills again from nothing.
        sink.clear();
        assert!(sink.lines().is_empty());
        logger.log(Level::Info, "t", &"again", &[]);
        assert_eq!(sink.lines().len(), 1);
    }
}

#[test]
fn a_clone_of_a_memory_sink_shares_its_lines() {
    let sink = MemorySink::text();
    let other = sink.clone();
    Logger::new(sink.clone()).log(Level::Info, "t", &"one", &[]);
    Logger::new(other.clone()).log(Level::Info, "t", &"two", &[]);
    assert_eq!(sink.lines(), ["INFO  t \"one\"", "INFO  t \"two\""]);
    assert_eq!(other.lines(), sink.lines());
    other.clear();
    assert!(sink.lines().is_empty());
    // Lines have no line break and no time.
    Logger::new(sink.clone()).log(Level::Info, "t", &"a\nb", &[]);
    assert_eq!(sink.lines(), ["INFO  t \"a\\nb\""]);
}

#[test]
fn a_memory_sink_applies_the_caps() {
    let sink = MemorySink::text();
    let logger = Logger::new(sink.clone());
    let value = "x".repeat(3_000);
    let message = "m".repeat(9_000);
    let fields: Vec<Field<'_>> = (0..70)
        .map(|_| Field::new("k", Value::Str(&value)))
        .collect();
    logger.log(Level::Info, "t", &message, &fields);
    let lines = sink.lines();
    assert_eq!(lines.len(), 1);
    let line = &lines[0];
    assert!(line.len() < LINE_MAX);
    assert!(line.starts_with(&format!(
        "INFO  t \"{}{CUT}\" k=\"{}{CUT}\" k_2=",
        "m".repeat(8_192),
        "x".repeat(2_048)
    )));
    assert!(line.contains(" fields_dropped="));
}

// ---------------------------------------------------------------------
// A writer that fails part of the way (finding S3 of the security review)
// ---------------------------------------------------------------------

/// Takes `take` bytes in all, then fails once with `kind`; after that
/// it takes everything. Every byte it took can be read back.
#[derive(Clone)]
struct TakesThenFails {
    state: Arc<Mutex<(usize, Option<io::ErrorKind>)>>,
    bytes: Arc<Mutex<Vec<u8>>>,
}

impl TakesThenFails {
    fn new(take: usize, kind: io::ErrorKind) -> TakesThenFails {
        TakesThenFails {
            state: Arc::new(Mutex::new((take, Some(kind)))),
            bytes: Arc::default(),
        }
    }

    fn text(&self) -> String {
        String::from_utf8(self.bytes.lock().unwrap().clone()).unwrap()
    }
}

impl Write for TakesThenFails {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut state = self.state.lock().unwrap();
        if state.0 > 0 {
            let count = state.0.min(bytes.len());
            state.0 -= count;
            self.bytes
                .lock()
                .unwrap()
                .extend_from_slice(&bytes[..count]);
            return Ok(count);
        }
        if let Some(kind) = state.1.take() {
            return Err(kind.into());
        }
        self.bytes.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_record_never_shares_a_line_with_the_half_of_another() {
    // G83 (a new item; see docs/plan/catalogue-additions.md)
    // Finding S3 of the security review (major). A writer took 20 bytes
    // of a line and then answered `WouldBlock` once. The next record
    // was written right after the half line:
    //
    //   INFO  web "request" WARN  audit "login failed" user=mallory
    //   {"level":"info","tar{"level":"warn","target":"audit",...}
    //
    // Now the sink remembers that the last write ended inside a line,
    // and the next record begins with a line break.
    let first_fields = [Field::new("path", "/a/long/path".to_value())];
    let second_fields = [Field::new("user", "mallory".to_value())];
    for json in [false, true] {
        // What the three records look like when nothing fails.
        let whole = Shared::default();
        let logger = if json {
            Logger::new(JsonSink::new(whole.clone()).timestamps(false))
        } else {
            Logger::new(TextSink::new(whole.clone()).timestamps(false))
        };
        logger.log(Level::Info, "web", &"request", &first_fields);
        logger.log(Level::Warn, "audit", &"login failed", &second_fields);
        logger.log(Level::Info, "web", &"third", &[]);
        let whole = whole.text();
        let lines: Vec<&str> = whole.lines().collect();
        assert_eq!(lines.len(), 3);
        let first_len = lines[0].len() + 1;

        for kind in [
            io::ErrorKind::WouldBlock,
            io::ErrorKind::Other,
            io::ErrorKind::BrokenPipe,
            io::ErrorKind::WriteZero,
        ] {
            // The writer fails after every possible number of bytes of
            // the first line: nothing, a part, all but the line break.
            for take in 0..first_len {
                let writer = TakesThenFails::new(take, kind);
                let logger = if json {
                    Logger::new(JsonSink::new(writer.clone()).timestamps(false))
                } else {
                    Logger::new(TextSink::new(writer.clone()).timestamps(false))
                };
                let before = stats();
                logger.log(Level::Info, "web", &"request", &first_fields);
                let after = stats();
                assert!(after.write_errors > before.write_errors, "take {take}");
                logger.log(Level::Warn, "audit", &"login failed", &second_fields);
                logger.log(Level::Info, "web", &"third", &[]);
                let text = writer.text();
                let got: Vec<&str> = text.split('\n').collect();
                let expected: Vec<&str> = if take == 0 {
                    // Nothing was taken: no half line and no empty line.
                    vec![lines[1], lines[2], ""]
                } else {
                    // The half line stands alone; the two records after
                    // it are whole and each on a line of its own.
                    vec![&lines[0][..take], lines[1], lines[2], ""]
                };
                assert_eq!(got, expected, "json {json} {kind:?} take {take}");
                // No line holds the start of two records.
                for line in &got {
                    let starts = line.matches("INFO").count()
                        + line.matches("WARN").count()
                        + line.matches("\"level\"").count();
                    assert!(starts <= 1, "{line:?}");
                }
                // In the JSON form every line but the broken one is a
                // valid object. Before the fix the whole line was lost
                // to a parser, the record without any error included.
                if json {
                    let from = usize::from(take != 0);
                    for line in &got[from..got.len() - 1] {
                        json::parse_line(&format!("{line}\n")).unwrap();
                    }
                }
            }
        }
    }
}

#[test]
fn a_half_line_is_ended_once_and_only_when_there_is_one() {
    // G83. The line break that ends a half line is written once. And a
    // writer that fails again and again never gets two records glued:
    // each failed record leaves at most its own half line.
    #[derive(Clone)]
    struct EverySecondWriteFails {
        calls: Arc<AtomicUsize>,
        bytes: Arc<Mutex<Vec<u8>>>,
    }
    impl Write for EverySecondWriteFails {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            // Odd calls take seven bytes at most, even calls fail.
            if self.calls.fetch_add(1, Ordering::SeqCst) % 2 == 1 {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            let count = bytes.len().min(7);
            self.bytes
                .lock()
                .unwrap()
                .extend_from_slice(&bytes[..count]);
            Ok(count)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    for json in [false, true] {
        let writer = EverySecondWriteFails {
            calls: Arc::default(),
            bytes: Arc::default(),
        };
        let logger = if json {
            Logger::new(JsonSink::new(writer.clone()).timestamps(false))
        } else {
            Logger::new(TextSink::new(writer.clone()).timestamps(false))
        };
        for n in 0..50 {
            logger.log(Level::Info, "t", &format_args!("record {n}"), &[]);
        }
        let text = String::from_utf8(writer.bytes.lock().unwrap().clone()).unwrap();
        // Every line is the first seven bytes of a record, or the one
        // byte that a line break needs and nothing else.
        let start = if json { "{\"level" } else { "INFO  t" };
        for line in text.lines() {
            assert!(line.is_empty() || line == start, "{line:?}");
        }
        assert!(text.lines().filter(|line| *line == start).count() >= 10);
    }

    // A sink whose writer never fails writes no line break of its own.
    let out = Shared::default();
    let logger = Logger::new(TextSink::new(out.clone()).timestamps(false));
    for _ in 0..3 {
        logger.log(Level::Info, "t", &"m", &[]);
    }
    assert_eq!(out.text(), "INFO  t \"m\"\n".repeat(3));
}

// ---------------------------------------------------------------------
// Writers that answer oddly (edge-case audit, G73, G74, G80)
// ---------------------------------------------------------------------

/// Runs `work` on a thread of its own and fails when it does not come
/// back: a log call that loops must fail the test, not hold the run.
fn must_return<T: Send + 'static>(what: &str, work: impl FnOnce() -> T + Send + 'static) -> T {
    let (sender, receiver) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let _ = sender.send(work());
    });
    let result = receiver
        .recv_timeout(std::time::Duration::from_secs(20))
        .unwrap_or_else(|_| panic!("{what}: the log call did not come back"));
    worker.join().unwrap();
    result
}

#[test]
fn a_writer_that_takes_nothing_does_not_hold_the_log_call() {
    // G73 (a new item; see docs/plan/catalogue-additions.md), G35.
    // The edge-case audit found no test that named a writer whose
    // `write` returns `Ok(0)`: with that arm of the loop taken out, the
    // named tests passed and another test hung.
    #[derive(Clone, Default)]
    struct TakesNothing(Arc<AtomicUsize>);
    impl Write for TakesNothing {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(0)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    for json in [false, true] {
        let writer = TakesNothing::default();
        let calls = Arc::clone(&writer.0);
        let (before, after) = must_return("Ok(0)", move || {
            let logger = if json {
                Logger::new(JsonSink::new(writer).timestamps(false))
            } else {
                Logger::new(TextSink::new(writer).timestamps(false))
            };
            let before = stats();
            for _ in 0..5 {
                logger.log(Level::Info, "t", &"m", &[]);
            }
            (before, stats())
        });
        // One call of `write` for each record, each counted as a write
        // error; no loop.
        assert_eq!(calls.load(Ordering::SeqCst), 5);
        assert!(after.write_errors >= before.write_errors + 5);
    }
}

#[test]
fn a_writer_that_claims_too_much_or_would_block() {
    // G74 (a new item; see docs/plan/catalogue-additions.md)
    #[derive(Clone, Default)]
    struct ClaimsMore(Arc<Mutex<Vec<u8>>>);
    impl Write for ClaimsMore {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len() + 10)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    #[derive(Clone, Default)]
    struct WouldBlock(Arc<AtomicUsize>);
    impl Write for WouldBlock {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(io::ErrorKind::WouldBlock.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    for json in [false, true] {
        // More than it was given: taken as written, no panic, no error.
        let writer = ClaimsMore::default();
        let seen = Arc::clone(&writer.0);
        let (before, after) = must_return("Ok(len + 10)", move || {
            let logger = if json {
                Logger::new(JsonSink::new(writer).timestamps(false))
            } else {
                Logger::new(TextSink::new(writer).timestamps(false))
            };
            let before = stats();
            logger.log(Level::Info, "t", &"one", &[]);
            logger.log(Level::Info, "t", &"two", &[]);
            (before, stats())
        });
        let text = String::from_utf8(seen.lock().unwrap().clone()).unwrap();
        assert_eq!(text.lines().count(), 2, "{text:?}");
        assert!(text.ends_with('\n'));
        // (Other tests of this file run at the same time and count
        // their own errors, so only "not fewer" can be said here; the
        // two lines above show that the records were written.)
        assert!(after.write_errors >= before.write_errors);

        // `WouldBlock`: one write error for each record, one call each.
        let writer = WouldBlock::default();
        let calls = Arc::clone(&writer.0);
        let (before, after) = must_return("WouldBlock", move || {
            let logger = if json {
                Logger::new(JsonSink::new(writer).timestamps(false))
            } else {
                Logger::new(TextSink::new(writer).timestamps(false))
            };
            let before = stats();
            for _ in 0..3 {
                logger.log(Level::Info, "t", &"m", &[]);
            }
            (before, stats())
        });
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert!(after.write_errors >= before.write_errors + 3);
    }
}

#[test]
fn the_number_of_interrupted_writes_that_is_borne() {
    // G80 (a new item; see docs/plan/catalogue-additions.md)
    // Defect D6 of the edge-case audit: the log line bore 1 023
    // interrupted writes in a row, the random source 1 024. Both now
    // bear 1 024: the 1 025th interrupted call in a row is the error.
    // (The pair for the random source is the unit test
    // `the_interrupt_count_is_for_reads_in_a_row` in
    // `src/random/os_unix.rs`.)
    #[derive(Clone)]
    struct InterruptedFirst {
        left: Arc<AtomicUsize>,
        calls: Arc<AtomicUsize>,
        bytes: Arc<Mutex<Vec<u8>>>,
    }
    impl Write for InterruptedFirst {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let left = self.left.load(Ordering::SeqCst);
            if left > 0 {
                self.left.store(left - 1, Ordering::SeqCst);
                return Err(io::ErrorKind::Interrupted.into());
            }
            self.bytes.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    for json in [false, true] {
        for (interrupts, written) in [(0usize, true), (1_023, true), (1_024, true), (1_025, false)]
        {
            let writer = InterruptedFirst {
                left: Arc::new(AtomicUsize::new(interrupts)),
                calls: Arc::default(),
                bytes: Arc::default(),
            };
            let logger = if json {
                Logger::new(JsonSink::new(writer.clone()).timestamps(false))
            } else {
                Logger::new(TextSink::new(writer.clone()).timestamps(false))
            };
            let before = stats();
            logger.log(Level::Info, "t", &"m", &[]);
            let after = stats();
            let text = String::from_utf8(writer.bytes.lock().unwrap().clone()).unwrap();
            if written {
                assert_eq!(text.lines().count(), 1, "{interrupts}");
                assert_eq!(writer.calls.load(Ordering::SeqCst), interrupts + 1);
            } else {
                // The 1 025th interrupted write in a row ends the try.
                assert_eq!(text, "", "{interrupts}");
                assert_eq!(writer.calls.load(Ordering::SeqCst), 1_025);
                assert!(after.write_errors > before.write_errors);
            }
        }
    }
}

// ---------------------------------------------------------------------
// A sink that hands its records on (edge-case audit, G75)
// ---------------------------------------------------------------------

#[test]
fn a_sink_that_forwards_records() {
    // G75 (a new item; see docs/plan/catalogue-additions.md)
    use xbase::log::{Record, Sink};
    // Forwarding with `Logger::log` is a log call inside a log call:
    // the inner record is dropped and counted, as for every sink that
    // logs (G39).
    struct ThroughTheLogger(Logger);
    impl Sink for ThroughTheLogger {
        fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
            self.0.log(
                record.level(),
                record.target(),
                record.message(),
                record.fields(),
            );
            Ok(())
        }
    }
    // Forwarding with `Sink::write` works: that is not a log call.
    struct ThroughTheSink(MemorySink);
    impl Sink for ThroughTheSink {
        fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
            self.0.write(record)
        }
    }
    let fields = [Field::new("k", 1.to_value())];

    let inner = MemorySink::text();
    let outer = Logger::new(ThroughTheLogger(Logger::new(inner.clone())));
    let before = stats();
    outer.log(Level::Warn, "t", &"forwarded", &fields);
    let after = stats();
    assert!(inner.lines().is_empty());
    assert!(after.reentrant_dropped > before.reentrant_dropped);

    let inner = MemorySink::text();
    let outer = Logger::new(ThroughTheSink(inner.clone()));
    outer.log(Level::Warn, "t", &"forwarded", &fields);
    assert_eq!(inner.lines(), ["WARN  t \"forwarded\" k=1"]);
}

// ---------------------------------------------------------------------
// The largest value cap (edge-case audit, G76, defect D2)
// ---------------------------------------------------------------------

// The two numbers of the audit stand on the two sides of what fits.
const _: () = assert!(65_400 < FIELD_LIMIT - 50 && 65_450 > FIELD_LIMIT - 50);

#[test]
fn a_value_at_the_largest_cap_is_cut_and_not_left_out() {
    // G76 (a new item; see docs/plan/catalogue-additions.md)
    // Defect D2 of the edge-case audit, with its numbers:
    // `max_value_bytes(65536)` and a string under the key `k`. At
    // 65 400 bytes the line had `k`. At 65 450 and 65 536 bytes the
    // line was `{"level":"info","target":"t","msg":"m","fields_dropped":1}`:
    // key and value were both gone. Now the value is cut to the room
    // the line has.
    for length in [60_000usize, 65_400, 65_450, 65_536, 70_000] {
        let value = "Q".repeat(length);
        let fields = [Field::new("k", Value::Str(&value))];
        let (line, parsed) = json_line(Some(65_536), "t", &"m", &fields);
        assert_eq!(parsed.get("fields_dropped"), None, "{length}");
        let shown = parsed.get("k").and_then(Json::as_str).expect("k is gone");
        let head = "{\"level\":\"info\",\"target\":\"t\",\"msg\":\"m\",\"k\":\"";
        let whole = FIELD_LIMIT - head.len() - 1;
        if length <= whole {
            assert_eq!(shown.len(), length, "{length}");
            assert_eq!(line.len(), head.len() + length + "\"}\n".len());
        } else {
            // Cut where two quotes and the longest mark (14 bytes) fit.
            let kept = whole - "[format error]".len();
            assert_eq!(shown, format!("{}{CUT}", "Q".repeat(kept)), "{length}");
        }
        assert!(line.len() <= FIELD_LIMIT + 2);

        let line = text_line(Some(65_536), "t", &"m", &fields);
        assert!(!line.contains("fields_dropped"), "{length}");
        assert!(line.starts_with("INFO  t \"m\" k="));
        assert!(line.matches('Q').count() >= length.min(65_400), "{length}");
        assert!(line.len() <= FIELD_LIMIT + 1);
    }
}
