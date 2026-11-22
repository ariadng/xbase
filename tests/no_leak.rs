// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Errors made by xbase never repeat their input, and a `Secret` never
//! shows (proposal 4.7; threats T16 and T17; promises 5 and 6 of the
//! plan).
//!
//! **The marker test.** A marker is a byte or a character that no error
//! text of xbase holds by itself. Markers are put into the input of
//! every parser and decoder, at every position, by replacing a byte and
//! by inserting. Every error that comes back is then searched in all the
//! places a program could print: `Display`, `Debug` (plain and pretty),
//! the report, the message, the code, the context frames, the attribute
//! keys and values, every cause of the chain, and the line each of the
//! two log formats writes for the error. A marker must be in none of
//! them: not raw, not escaped (`\u{7e}`, `\x7e`, `0x7e`), not as a
//! number (`126`).
//!
//! The inputs are all shorter than 100 bytes and the numeric forms that
//! are searched for are all 126 or more, so a position or a length in an
//! error can never be mistaken for a marker.
//!
//! **One place repeats text on purpose,** and the last test of the first
//! part pins exactly how much: `Error::new` with a malformed *code*
//! keeps the first 64 bytes of that code, escaped, in the attribute
//! `bad_code`. A code is a constant written in a program, not input.
//!
//! **Secrets.** A `Secret` with a marker inside is formatted, put into
//! errors and logged by every route a field can take, through both log
//! formats and both kinds of sink.

mod common;

use std::collections::HashSet;
use std::fmt::Write as _;
use std::io;
use std::sync::{Arc, Mutex};

use xbase::log::{
    Field, JsonSink, Level, LevelFilter, Logger, MemorySink, TextSink, ToValue, Value,
};
use xbase::ulid::UlidGenerator;
use xbase::uuid::UuidV7Generator;
use xbase::{Attr, Error, ErrorKind, Secret, Ulid, Uuid, base32, base64, hex};

// ---------------------------------------------------------------------
// Markers
// ---------------------------------------------------------------------

/// One marker: the bytes that go into the input, and every text that
/// must not be found afterwards.
#[derive(Debug, Clone)]
struct Marker {
    bytes: Vec<u8>,
    needles: Vec<String>,
}

/// The ways one byte could be written into a text, in lower case.
fn byte_forms(byte: u8, needles: &mut Vec<String>) {
    if byte.is_ascii() {
        needles.push(char::from(byte).to_string());
    }
    if byte >= 126 {
        needles.push(byte.to_string());
    }
    needles.push(format!("\\x{byte:02x}"));
    needles.push(format!("0x{byte:02x}"));
    needles.push(format!("\\u{{{byte:x}}}"));
    needles.push(format!("\\u{byte:04x}"));
    needles.push(format!("%{byte:02x}"));
}

fn byte_marker(byte: u8) -> Marker {
    let mut needles = Vec::new();
    byte_forms(byte, &mut needles);
    Marker {
        bytes: vec![byte],
        needles,
    }
}

fn text_marker(text: &str) -> Marker {
    let mut needles = vec![text.to_lowercase()];
    for c in text.chars() {
        needles.push(c.to_lowercase().to_string());
        let code = u32::from(c);
        needles.push(format!("\\u{{{code:x}}}"));
        needles.push(format!("\\u{code:04x}"));
        needles.push(format!("u+{code:04x}"));
        if code > 0xFF {
            needles.push(format!("{code:x}"));
            needles.push(code.to_string());
        }
    }
    for byte in text.bytes() {
        byte_forms(byte, &mut needles);
    }
    needles.sort();
    needles.dedup();
    Marker {
        bytes: text.as_bytes().to_vec(),
        needles,
    }
}

/// Markers for input that is text.
fn text_markers() -> Vec<Marker> {
    vec![
        text_marker("~"),
        text_marker("\u{1}"),
        text_marker("\u{7f}"),
        text_marker("§"),
        text_marker("☃"),
        text_marker("\u{2067}"),
        text_marker("☃~§~☃"),
    ]
}

/// Markers for input that is bytes: the ones above, and bytes that are
/// not UTF-8.
fn byte_markers() -> Vec<Marker> {
    let mut markers = text_markers();
    markers.extend([byte_marker(0x81), byte_marker(0xFE), byte_marker(0xFF)]);
    markers
}

/// Every input made from `sample` and one marker: the marker in place
/// of each byte, and before each byte, and at the end.
fn marked(sample: &[u8], marker: &Marker) -> Vec<Vec<u8>> {
    let mut inputs = Vec::new();
    for position in 0..sample.len() {
        let mut replaced = sample[..position].to_vec();
        replaced.extend_from_slice(&marker.bytes);
        replaced.extend_from_slice(&sample[position + 1..]);
        inputs.push(replaced);
    }
    for position in 0..=sample.len() {
        let mut inserted = sample[..position].to_vec();
        inserted.extend_from_slice(&marker.bytes);
        inserted.extend_from_slice(&sample[position..]);
        inputs.push(inserted);
    }
    inputs.push(marker.bytes.clone());
    inputs.push(marker.bytes.repeat(3));
    inputs
}

// ---------------------------------------------------------------------
// Everything an error can show
// ---------------------------------------------------------------------

/// The line each log format writes for a record with this error as a
/// field, with redaction off so that nothing is hidden by a key.
fn log_lines(error: &Error) -> Vec<String> {
    let mut lines = Vec::new();
    for json in [false, true] {
        let buffer = Shared::default();
        let logger = if json {
            Logger::new(
                JsonSink::new(buffer.clone())
                    .timestamps(false)
                    .default_redaction(false)
                    .max_value_bytes(65_536),
            )
        } else {
            Logger::new(
                TextSink::new(buffer.clone())
                    .timestamps(false)
                    .default_redaction(false)
                    .max_value_bytes(65_536),
            )
        };
        logger.log(
            Level::Error,
            "no_leak",
            &"an error",
            &[
                Field::new("error", error.to_value()),
                Field::new("same", Value::Error(error)),
                Field::new("shown", xbase::log::display(error).into_value()),
                Field::new("debugged", xbase::log::debug(error).into_value()),
            ],
        );
        logger.flush();
        let line = buffer.text();
        assert!(line.ends_with('\n'), "one record, one line");
        lines.push(line.trim_end_matches('\n').to_string());
    }
    lines
}

/// Every text a program could get out of an error.
fn surfaces(error: &Error) -> Vec<String> {
    let mut texts = vec![
        error.to_string(),
        format!("{error:?}"),
        format!("{error:#?}"),
        format!("{error:#}"),
        error.report().to_string(),
        format!("{:?}", error.report()),
        format!("{:#?}", error.report()),
        error.message().to_string(),
        error.code().to_string(),
        error.kind().to_string(),
        format!("{:?}", error.kind()),
        format!("{:?}", error.chain()),
        error.root_cause().to_string(),
        format!("{:?}", error.root_cause()),
        xbase::error::echo(&error.to_string()),
    ];
    texts.extend(error.contexts().map(str::to_string));
    for (key, value) in error.attrs() {
        texts.push(key.to_string());
        texts.push(format!("{value:?}"));
        texts.push(match value {
            Attr::Str(text) => text.to_string(),
            Attr::U64(n) => n.to_string(),
            Attr::I64(n) => n.to_string(),
            Attr::Bool(b) => b.to_string(),
            _ => String::new(),
        });
    }
    for cause in error.chain() {
        texts.push(cause.to_string());
        texts.push(format!("{cause:?}"));
    }
    // The same again with a frame and through a clone: nothing is
    // added by the way an error is passed on.
    let framed = error.clone().context("outer frame");
    texts.push(framed.to_string());
    texts.push(format!("{framed:?}"));
    texts
}

/// [`surfaces`], and the two log lines.
fn all_surfaces(error: &Error) -> Vec<String> {
    let mut texts = surfaces(error);
    texts.extend(log_lines(error));
    texts
}

/// Fails when any of the texts holds any form of the marker.
fn assert_no_needle(texts: &[String], marker: &Marker, what: &str, input: &[u8]) {
    for text in texts {
        let lower = text.to_lowercase();
        for needle in &marker.needles {
            assert!(
                !lower.contains(needle.as_str()),
                "{what}: the error for input {input:?} holds {needle:?} of the marker\n{text}"
            );
        }
    }
}

/// Fails when any surface of the error, the log lines included, holds
/// any form of the marker.
fn assert_clean(error: &Error, marker: &Marker, what: &str, input: &[u8]) {
    assert_no_needle(&all_surfaces(error), marker, what, input);
}

/// A writer that keeps what is written, for the two sinks that write.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Shared {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).expect("a log line is UTF-8")
    }
}

impl io::Write for Shared {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Counts what the tests looked at, so that a test that silently checks
/// nothing fails.
///
/// The parsers make the same few hundred errors over and over (a code
/// and a position), and writing one through every surface, the two log
/// sinks included, costs far more than making it. So for every single
/// error the one line (`Display`) and the pretty report (`{:#?}`) are
/// searched; the report prints everything an error holds: frames,
/// message, code, kind, attributes and causes. All the other surfaces
/// are searched once for each distinct report and marker.
#[derive(Default)]
struct Tally {
    errors: usize,
    seen: HashSet<(Vec<u8>, String)>,
}

impl Tally {
    /// A text decoder: every marked input must be refused, and cleanly.
    fn refused<T>(&mut self, what: &str, marker: &Marker, input: &[u8], result: xbase::Result<T>) {
        match result {
            Ok(_) => panic!("{what}: input {input:?} with a marker was accepted"),
            Err(error) => self.look(what, marker, input, &error),
        }
    }

    fn look(&mut self, what: &str, marker: &Marker, input: &[u8], error: &Error) {
        self.errors += 1;
        let report = format!("{error:#?}");
        assert_no_needle(&[error.to_string()], marker, what, input);
        assert_no_needle(std::slice::from_ref(&report), marker, what, input);
        if self.seen.insert((marker.bytes.clone(), report)) {
            assert_no_needle(&all_surfaces(error), marker, what, input);
        }
    }

    /// An entry point that may accept the input (16 bytes of anything
    /// are a UUID): only an error is looked at.
    fn checked<T>(&mut self, what: &str, marker: &Marker, input: &[u8], result: xbase::Result<T>) {
        if let Err(error) = result {
            self.look(what, marker, input, &error);
        }
    }
}

// ---------------------------------------------------------------------
// The needles themselves
// ---------------------------------------------------------------------

#[test]
fn no_error_text_of_xbase_holds_a_marker_by_itself() {
    // If a fixed message held a `~` or the digits `126`, the tests below
    // could not tell a leak from the message. Every kind of error the
    // parsers make, from input without a marker:
    let errors = [
        hex::decode("abc").unwrap_err(),
        hex::decode("zz").unwrap_err(),
        hex::LOWER.decode_into(b"00", &mut []).unwrap_err(),
        base64::decode("Zg=").unwrap_err(),
        base64::decode("Zh==").unwrap_err(),
        base64::decode("Z").unwrap_err(),
        base64::decode("Z!==").unwrap_err(),
        base32::decode("MY").unwrap_err(),
        base32::decode("M").unwrap_err(),
        base32::decode("MZ======").unwrap_err(),
        base32::decode("M!======").unwrap_err(),
        Uuid::parse("x").unwrap_err(),
        Uuid::parse("017f22e2+79b0-7cc3-98c4-dc0c0c07398f").unwrap_err(),
        Uuid::parse("017f22e2-79b0-7cc3-98c4-dc0c0c07398g").unwrap_err(),
        Uuid::parse_lenient("{017f22e2-79b0-7cc3-98c4-dc0c0c07398f").unwrap_err(),
        Uuid::from_slice(&[0; 15]).unwrap_err(),
        Ulid::parse("x").unwrap_err(),
        Ulid::parse("01ARZ3NDEKTSV4RRFFQ69G5FAU").unwrap_err(),
        Ulid::parse("8ZZZZZZZZZZZZZZZZZZZZZZZZZ").unwrap_err(),
        "warning".parse::<Level>().unwrap_err(),
        "none".parse::<LevelFilter>().unwrap_err(),
    ];
    let all = byte_markers();
    for error in &errors {
        for marker in &all {
            assert_clean(error, marker, "a plain error", b"");
        }
    }
    // And the search does find what is there, in each form.
    let marker = text_marker("~");
    for leaking in ["a~b", "byte 126", "\\u{7e}", "\\x7E", "0x7e", "\\u007E"] {
        let error = Error::invalid_input("app.a.b", leaking);
        let found = all_surfaces(&error).iter().any(|text| {
            let lower = text.to_lowercase();
            marker.needles.iter().any(|n| lower.contains(n.as_str()))
        });
        assert!(found, "{leaking:?} was not found");
    }
    let marker = text_marker("☃");
    let error = Error::invalid_input("app.a.b", "m").with_attr("at", "x\u{2603}");
    assert!(all_surfaces(&error).iter().any(|t| t.contains('☃')));
    assert!(marker.needles.contains(&String::from("2603")));
}

// ---------------------------------------------------------------------
// hex, base64, base32
// ---------------------------------------------------------------------

#[test]
fn hex_errors_hold_no_input() {
    let samples: [&[u8]; 5] = [b"", b"00", b"deadBEEF", b"0123456789abcdefABCDEF", b"abc"];
    let mut tally = Tally::default();
    for marker in byte_markers() {
        for sample in samples {
            for input in marked(sample, &marker) {
                let m = &marker;
                tally.refused("hex::decode", m, &input, hex::decode(&input));
                for (name, codec) in [
                    ("hex::LOWER", hex::LOWER),
                    ("hex::UPPER", hex::UPPER),
                    ("hex::ANY_CASE", hex::ANY_CASE),
                ] {
                    tally.refused(name, m, &input, codec.decode(&input));
                    for room in [0, input.len() / 2, input.len() + 4] {
                        let mut out = vec![0xA5u8; room];
                        let result = codec.decode_into(&input, &mut out).map(|_| ());
                        tally.refused(name, m, &input, result);
                        // T15: nothing half-decoded stays behind.
                        assert!(
                            out.iter().all(|&b| b == 0),
                            "{name}: the buffer is not zero"
                        );
                    }
                }
                if let Ok(text) = std::str::from_utf8(&input) {
                    tally.refused("hex::decode(&str)", m, &input, hex::decode(text));
                }
            }
        }
    }
    assert!(tally.errors > 5_000, "{}", tally.errors);
}

#[test]
fn base64_errors_hold_no_input() {
    let samples: [&[u8]; 8] = [
        b"",
        b"Zg==",
        b"Zm8=",
        b"Zm9v",
        b"Zm9vYmFy",
        b"Zm9vYg",
        b"-_-_",
        b"Zm9v\nYmFy\r\n \t",
    ];
    let mut codecs = Vec::new();
    for (name, preset) in [
        ("base64::STANDARD", base64::STANDARD),
        ("base64::STANDARD_NO_PAD", base64::STANDARD_NO_PAD),
        ("base64::URL_SAFE", base64::URL_SAFE),
        ("base64::URL_SAFE_NO_PAD", base64::URL_SAFE_NO_PAD),
    ] {
        codecs.push((name.to_string(), preset));
        for padding in [
            base64::Padding::Required,
            base64::Padding::Forbidden,
            base64::Padding::Optional,
        ] {
            for whitespace in [false, true] {
                codecs.push((
                    format!("{name} {padding:?} whitespace={whitespace}"),
                    preset.decode_padding(padding).ignore_whitespace(whitespace),
                ));
            }
        }
    }
    assert_eq!(codecs.len(), 28);
    let mut tally = Tally::default();
    for marker in byte_markers() {
        for sample in samples {
            for input in marked(sample, &marker) {
                let m = &marker;
                tally.refused("base64::decode", m, &input, base64::decode(&input));
                for (name, codec) in &codecs {
                    tally.refused(name, m, &input, codec.decode(&input));
                    for room in [0, input.len()] {
                        let mut out = vec![0xA5u8; room];
                        let result = codec.decode_into(&input, &mut out).map(|_| ());
                        tally.refused(name, m, &input, result);
                        assert!(
                            out.iter().all(|&b| b == 0),
                            "{name}: the buffer is not zero"
                        );
                    }
                }
            }
        }
    }
    assert!(tally.errors > 50_000, "{}", tally.errors);
}

#[test]
fn base32_errors_hold_no_input() {
    let samples: [&[u8]; 9] = [
        b"",
        b"MY======",
        b"MZXW6===",
        b"MZXW6YTBOI======",
        b"MZXW6YTBOI",
        b"CPNMUOJ1E8======",
        b"CSQPYRK1E8",
        b"csqpyrk1e8",
        b"MZXW 6YTB\nOI\t",
    ];
    let mut codecs = Vec::new();
    for (name, preset) in [
        ("base32::STANDARD", base32::STANDARD),
        ("base32::STANDARD_NO_PAD", base32::STANDARD_NO_PAD),
        ("base32::HEX", base32::HEX),
        ("base32::HEX_NO_PAD", base32::HEX_NO_PAD),
        ("base32::CROCKFORD", base32::CROCKFORD),
        ("base32::CROCKFORD_STRICT", base32::CROCKFORD_STRICT),
    ] {
        codecs.push((name.to_string(), preset));
        for padding in [
            base32::Padding::Required,
            base32::Padding::Forbidden,
            base32::Padding::Optional,
        ] {
            for case in [false, true] {
                for whitespace in [false, true] {
                    codecs.push((
                        format!("{name} {padding:?} case={case} whitespace={whitespace}"),
                        preset
                            .decode_padding(padding)
                            .ignore_case(case)
                            .ignore_whitespace(whitespace),
                    ));
                }
            }
        }
    }
    assert_eq!(codecs.len(), 78);
    let mut tally = Tally::default();
    // Fewer markers than for base64, because there are three times as
    // many option sets: one of each kind.
    let markers = [
        text_marker("~"),
        text_marker("\u{1}"),
        text_marker("☃~§~☃"),
        byte_marker(0xFF),
    ];
    for marker in markers {
        for sample in samples {
            for input in marked(sample, &marker) {
                let m = &marker;
                tally.refused("base32::decode", m, &input, base32::decode(&input));
                for (name, codec) in &codecs {
                    tally.refused(name, m, &input, codec.decode(&input));
                    let mut out = vec![0xA5u8; input.len()];
                    let result = codec.decode_into(&input, &mut out).map(|_| ());
                    tally.refused(name, m, &input, result);
                    assert!(
                        out.iter().all(|&b| b == 0),
                        "{name}: the buffer is not zero"
                    );
                }
            }
        }
    }
    assert!(tally.errors > 50_000, "{}", tally.errors);
}

// ---------------------------------------------------------------------
// UUID, ULID
// ---------------------------------------------------------------------

#[test]
fn uuid_errors_hold_no_input() {
    let samples: [&str; 8] = [
        "017f22e2-79b0-7cc3-98c4-dc0c0c07398f",
        "017F22E2-79B0-7CC3-98C4-DC0C0C07398F",
        "017f22e279b07cc398c4dc0c0c07398f",
        "urn:uuid:017f22e2-79b0-7cc3-98c4-dc0c0c07398f",
        "{017f22e2-79b0-7cc3-98c4-dc0c0c07398f}",
        "{017f22e279b07cc398c4dc0c0c07398f}",
        "URN:UUID:017f22e279b07cc398c4dc0c0c07398f",
        "",
    ];
    let mut tally = Tally::default();
    for marker in byte_markers() {
        for sample in samples {
            for input in marked(sample.as_bytes(), &marker) {
                let m = &marker;
                tally.refused("Uuid::parse_bytes", m, &input, Uuid::parse_bytes(&input));
                // As raw bytes, 16 of anything are a UUID; every other
                // length is an error.
                tally.checked("Uuid::from_slice", m, &input, Uuid::from_slice(&input));
                tally.checked(
                    "Uuid: TryFrom<&[u8]>",
                    m,
                    &input,
                    Uuid::try_from(&input[..]),
                );
                if let Ok(text) = std::str::from_utf8(&input) {
                    tally.refused("Uuid::parse", m, &input, Uuid::parse(text));
                    tally.refused("Uuid::parse_lenient", m, &input, Uuid::parse_lenient(text));
                    tally.refused("Uuid: FromStr", m, &input, text.parse::<Uuid>());
                    tally.refused("Uuid: TryFrom<&str>", m, &input, Uuid::try_from(text));
                }
            }
        }
        // Raw bytes of every wrong length, all of them the marker.
        for len in (0..40).filter(|&len| len != 16) {
            let input: Vec<u8> = marker.bytes.iter().copied().cycle().take(len).collect();
            let m = &marker;
            tally.refused("Uuid::from_slice", m, &input, Uuid::from_slice(&input));
            tally.refused(
                "Uuid: TryFrom<&[u8]>",
                m,
                &input,
                Uuid::try_from(&input[..]),
            );
        }
    }
    assert!(tally.errors > 20_000, "{}", tally.errors);
}

#[test]
fn ulid_errors_hold_no_input() {
    let samples: [&str; 6] = [
        "01ARZ3NDEKTSV4RRFFQ69G5FAV",
        "01arz3ndektsv4rrffq69g5fav",
        "7ZZZZZZZZZZZZZZZZZZZZZZZZZ",
        "0IARZ3NDEKTSV4RRFFQ69G5FAV",
        "8ZZZZZZZZZZZZZZZZZZZZZZZZZ",
        "",
    ];
    let mut tally = Tally::default();
    for marker in byte_markers() {
        for sample in samples {
            for input in marked(sample.as_bytes(), &marker) {
                let m = &marker;
                tally.refused("Ulid::parse_bytes", m, &input, Ulid::parse_bytes(&input));
                if let Ok(text) = std::str::from_utf8(&input) {
                    tally.refused("Ulid::parse", m, &input, Ulid::parse(text));
                    tally.refused("Ulid::parse_lenient", m, &input, Ulid::parse_lenient(text));
                    tally.refused("Ulid: FromStr", m, &input, text.parse::<Ulid>());
                    tally.refused("Ulid: TryFrom<&str>", m, &input, Ulid::try_from(text));
                }
            }
        }
    }
    assert!(tally.errors > 10_000, "{}", tally.errors);
}

#[test]
fn errors_for_bad_numbers_hold_no_number() {
    // The parts of an ID are arguments, not text, but they can be as
    // secret as text: a random part is what makes an ID hard to guess.
    // 0x7E7E... is the marker; its decimal and hex digits are searched.
    let random: u128 = 0x7E7E_7E7E_7E7E_7E7E_7E7E_7E7E;
    let millis: u64 = 0x7E7E_7E7E_7E7E_7E7E;
    let needles = [
        random.to_string(),
        format!("{random:x}"),
        millis.to_string(),
        format!("{millis:x}"),
        String::from("7e7e"),
    ];
    let clean = |what: &str, error: &Error| {
        for text in all_surfaces(error) {
            let lower = text.to_lowercase();
            for needle in &needles {
                assert!(
                    !lower.contains(needle.as_str()),
                    "{what}: {needle} in\n{text}"
                );
            }
        }
    };
    assert!(random >= 1 << 80 && millis >= 1 << 48);
    clean(
        "Ulid::from_parts, random",
        &Ulid::from_parts(1, random).unwrap_err(),
    );
    clean(
        "Ulid::from_parts, time",
        &Ulid::from_parts(millis, 1).unwrap_err(),
    );
    let bytes = [0x7E; 10];
    clean(
        "Uuid::v7_from_parts",
        &Uuid::v7_from_parts(millis, bytes).unwrap_err(),
    );
    let mut ulids = UlidGenerator::new();
    clean(
        "UlidGenerator, random",
        &ulids.next_from_parts(1, random).unwrap_err(),
    );
    clean(
        "UlidGenerator, time",
        &ulids.next_from_parts(millis, 1).unwrap_err(),
    );
    // Exhausted: the last ID is the largest of its millisecond.
    ulids.next_from_parts(0x7E7E, (1 << 80) - 1).unwrap();
    clean(
        "UlidGenerator, exhausted",
        &ulids.next_from_parts(0x7E7E, 1).unwrap_err(),
    );
    let mut uuids = UuidV7Generator::new();
    clean(
        "UuidV7Generator, time",
        &uuids.next_from_parts(millis, bytes).unwrap_err(),
    );
    clean("random::below", &xbase::random::below(0).unwrap_err());
    clean(
        "random::between",
        &xbase::random::between(millis, 0x7E7E).unwrap_err(),
    );
    clean(
        "random::between_i64",
        &xbase::random::between_i64(millis as i64, 0x7E7E).unwrap_err(),
    );
}

// ---------------------------------------------------------------------
// Levels, std conversions, codes
// ---------------------------------------------------------------------

#[test]
fn level_errors_hold_no_input() {
    let samples = ["trace", "DEBUG", "Info", "warn", "error", "off", ""];
    let mut tally = Tally::default();
    for marker in text_markers() {
        for sample in samples {
            for input in marked(sample.as_bytes(), &marker) {
                let text = std::str::from_utf8(&input).expect("text markers are UTF-8");
                let m = &marker;
                tally.refused("Level: FromStr", m, &input, text.parse::<Level>());
                tally.refused(
                    "LevelFilter: FromStr",
                    m,
                    &input,
                    text.parse::<LevelFilter>(),
                );
            }
        }
    }
    assert!(tally.errors > 500, "{}", tally.errors);
}

#[test]
fn converted_std_errors_hold_no_input() {
    // Proposal 4.7 point 4: the std errors that xbase converts carry no
    // input (`FromUtf8Error` holds the bytes; they are dropped). An
    // `io::Error` is the one conversion that keeps text, because that
    // text comes from the system or from the program, and it is not in
    // this test.
    let mut tally = Tally::default();
    for marker in byte_markers() {
        for input in marked(b"12", &marker) {
            let m = &marker;
            // Invalid UTF-8 around the marker.
            let mut broken = input.clone();
            broken.push(0xC3);
            let utf8 = std::str::from_utf8(&broken).map_err(Error::from);
            tally.refused("From<Utf8Error>", m, &broken, utf8.map(|_| ()));
            let owned = String::from_utf8(broken.clone()).map_err(Error::from);
            tally.refused("From<FromUtf8Error>", m, &broken, owned.map(|_| ()));
            if let Ok(text) = std::str::from_utf8(&input) {
                let int = text.parse::<i64>().map_err(Error::from);
                tally.refused("From<ParseIntError>", m, &input, int);
                let float = text.parse::<f64>().map_err(Error::from);
                tally.refused("From<ParseFloatError>", m, &input, float);
                let addr = text.parse::<std::net::IpAddr>().map_err(Error::from);
                tally.refused("From<AddrParseError>", m, &input, addr);
                let character = format!("{text}{text}").parse::<char>().map_err(Error::from);
                tally.refused("From<ParseCharError>", m, &input, character);
            }
        }
    }
    assert!(tally.errors > 100, "{}", tally.errors);
}

#[test]
fn a_bad_code_is_the_one_text_that_is_repeated_and_only_in_its_attribute() {
    // `is_valid_code` answers with a `bool`: nothing to leak.
    for marker in text_markers() {
        for input in marked(b"app.area.name", &marker) {
            let text = std::str::from_utf8(&input).unwrap();
            assert!(!xbase::error::is_valid_code(text), "{text:?}");
        }
    }
    // `Error::new` takes the code as `&'static str`: text of the
    // program. A malformed one is replaced, and what was given is kept,
    // cut and escaped, in one attribute, so that the mistake can be
    // found. It is nowhere else, and never raw.
    let codes: [&'static str; 6] = [
        "App.Area.~marker~",
        "app.area.\u{1}",
        "app.area.☃",
        "~",
        "app.\u{202e}area",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.~tail~",
    ];
    for code in codes {
        let error = Error::new(ErrorKind::Other, code, "the message");
        assert_eq!(error.code(), "xbase.error.bad_code");
        assert_eq!(error.message(), "the message");
        assert_eq!(error.to_string(), "the message");
        assert_eq!(error.contexts().count(), 0);
        let keys: Vec<&str> = error.attrs().map(|(key, _)| key).collect();
        assert_eq!(keys, ["bad_code"]);
        let Some(Attr::Str(kept)) = error.attr("bad_code") else {
            panic!("bad_code is a text attribute");
        };
        assert!(kept.len() <= 64 * 10, "cut before it is escaped");
        assert!(!kept.contains("tail"), "only the first 64 bytes are kept");
        // No raw control or direction character, in the attribute or in
        // any printed form.
        for text in all_surfaces(&error) {
            assert_eq!(common::first_unsafe_char(&text), None, "{text:?}");
        }
    }
    // A valid code is kept as it is and adds no attribute.
    let fine = Error::new(ErrorKind::Other, "app.area.name", "m");
    assert_eq!(fine.code(), "app.area.name");
    assert_eq!(fine.attrs().count(), 0);
}

// ---------------------------------------------------------------------
// Secrets
// ---------------------------------------------------------------------

/// The value inside every secret of this part. Nothing else in the
/// tests writes this text.
const SECRET: &str = "MARKER-zq9-SECRET";

fn assert_no_secret(what: &str, text: &str) {
    let lower = text.to_lowercase();
    for needle in ["marker", "zq9", &hex::encode(SECRET).unwrap()] {
        assert!(!lower.contains(needle), "{what}: {needle:?} in\n{text}");
    }
    // The bytes as a list of numbers, as a derived `Debug` would print
    // them: `[77, 65, 82, ...`.
    assert!(
        !text.contains("77, 65, 82"),
        "{what}: the bytes are in\n{text}"
    );
}

#[test]
fn a_secret_is_never_in_its_debug_form() {
    let text = Secret::new(String::from(SECRET));
    let bytes = Secret::new(SECRET.as_bytes().to_vec());
    let boxed: Secret<Box<[u8]>> = Secret::new(SECRET.as_bytes().into());
    let mut array = [0u8; 17];
    array.copy_from_slice(SECRET.as_bytes());
    let array = Secret::new(array);
    let number = Secret::new(0x4D41_524B_4552_u64);

    macro_rules! every_debug_form {
        ($value:expr) => {{
            let v = &$value;
            let forms = [
                format!("{v:?}"),
                format!("{v:#?}"),
                format!("{v:x?}"),
                format!("{v:#X?}"),
                format!("{v:+?}"),
                format!("{v:040?}"),
                format!("{v:>60.3?}"),
                format!("{:?}", Some(v)),
                format!("{:#?}", (v, v)),
                format!("{:?}", vec![v.clone(), v.clone()]),
            ];
            for form in &forms {
                assert_no_secret("Debug", form);
                assert!(
                    form.contains("[redacted]") || form.contains("Sec"),
                    "{form}"
                );
            }
            assert_eq!(forms[0], "Secret([redacted])");
            assert_eq!(forms[1], "Secret([redacted])");
        }};
    }
    every_debug_form!(text);
    every_debug_form!(bytes);
    every_debug_form!(boxed);
    every_debug_form!(array);
    let shown = format!("{number:?} {number:x?} {number:#?}");
    assert!(
        !shown.contains("4d41") && !shown.contains("84828"),
        "{shown}"
    );
    assert_eq!(format!("{number:?}"), "Secret([redacted])");

    // Inside a struct with a derived `Debug`.
    #[derive(Debug, Clone)]
    #[allow(dead_code)]
    struct Config {
        name: &'static str,
        key: Secret<String>,
        keys: Vec<Secret<Vec<u8>>>,
        maybe: Option<Secret<String>>,
    }
    let config = Config {
        name: "db",
        key: text.clone(),
        keys: vec![bytes.clone(), bytes.clone()],
        maybe: Some(text.clone()),
    };
    assert_no_secret("derived Debug", &format!("{config:?}"));
    assert_no_secret("derived Debug", &format!("{config:#?}"));
    assert!(format!("{config:?}").contains("key: Secret([redacted])"));
}

#[test]
fn a_secret_is_never_in_an_error_built_from_it() {
    let secret = Secret::new(String::from(SECRET));
    let bytes = Secret::new(SECRET.as_bytes().to_vec());
    // Every way to get a secret into an error without the word
    // `expose`: its `Debug` text as message, frame, attribute, and as
    // the text of a cause.
    let error = Error::invalid_input("app.auth.failed", format!("bad key {secret:?}"))
        .context(format!("checking {bytes:?}"))
        .with_attr("key", format!("{secret:?}"))
        .with_attr("keys", format!("{:?}", [&secret, &secret]))
        .with_source(io::Error::other(format!("{secret:#?}")))
        .context(format!("{:?}", Some(&bytes)));
    for text in all_surfaces(&error) {
        assert_no_secret("an error", &text);
    }
    assert!(error.to_string().contains("Secret([redacted])"));

    // Decoding a secret that is broken: the error of the decoder goes
    // up with `?` and holds nothing of it.
    let mut broken = hex::encode(SECRET).unwrap();
    broken.push('~');
    let key = Secret::new(broken);
    let error = hex::decode(key.expose())
        .unwrap_err()
        .context("decoding the key");
    for text in all_surfaces(&error) {
        assert_no_secret("a decode error", &text);
    }
    let error = base64::decode(format!("{SECRET}!")).unwrap_err();
    for text in all_surfaces(&error) {
        assert_no_secret("a decode error", &text);
    }
}

/// A name, a logger, and a function that gives what the logger wrote.
type Written = (String, Logger, Box<dyn Fn() -> String>);

/// A logger of each kind, with what it wrote: the two formats, each
/// into memory and through a writer, with the default settings and with
/// key redaction turned off (a `Secret` must not need it).
fn every_logger() -> Vec<Written> {
    let mut loggers: Vec<Written> = Vec::new();
    for json in [false, true] {
        let memory = if json {
            MemorySink::json()
        } else {
            MemorySink::text()
        };
        let reader = memory.clone();
        loggers.push((
            format!("MemorySink json={json}"),
            Logger::new(memory).with_level(LevelFilter::Trace),
            Box::new(move || reader.lines().join("\n")),
        ));
        for redaction in [true, false] {
            for cap in [2_048usize, 0, 65_536] {
                let buffer = Shared::default();
                let reader = buffer.clone();
                let logger = if json {
                    Logger::new(
                        JsonSink::new(buffer)
                            .default_redaction(redaction)
                            .max_value_bytes(cap),
                    )
                } else {
                    Logger::new(
                        TextSink::new(buffer)
                            .default_redaction(redaction)
                            .max_value_bytes(cap),
                    )
                };
                loggers.push((
                    format!("writer json={json} redaction={redaction} cap={cap}"),
                    logger.with_level(LevelFilter::Trace),
                    Box::new(move || reader.text()),
                ));
            }
        }
    }
    loggers
}

#[test]
fn a_secret_is_never_in_a_log_line_by_any_field_route() {
    let secret = Secret::new(String::from(SECRET));
    let bytes = Secret::new(SECRET.as_bytes().to_vec());
    let maybe = Some(Secret::new(String::from(SECRET)));
    let reference = &&secret;
    #[derive(Debug)]
    #[allow(dead_code)]
    struct Holder {
        key: Secret<String>,
    }
    let holder = Holder {
        key: secret.clone(),
    };
    let error = Error::internal("app.a.b", format!("failed with {secret:?}"))
        .with_attr("key", format!("{bytes:?}"));

    for (name, logger, written) in every_logger() {
        // Through `Logger::log`, with fields built by hand. The keys
        // are harmless on purpose: the type protects, not the key.
        let some = Some(&secret);
        let pair = [&bytes, &bytes];
        let debugged = xbase::log::debug(&holder);
        let fields = [
            Field::new("a", secret.to_value()),
            Field::new("b", bytes.to_value()),
            Field::new("c", maybe.to_value()),
            Field::new("d", reference.to_value()),
            Field::new("e", some.to_value()),
            Field::new("f", Value::Debug(&secret)),
            Field::new("g", Value::Debug(&holder)),
            Field::new("h", xbase::log::debug(&secret).into_value()),
            Field::new("i", debugged.to_value()),
            Field::new("j", xbase::log::debug(&pair).into()),
            Field::new("k", error.to_value()),
            Field::new("l", Value::Error(&error)),
            Field::new("m", Value::Redacted),
            Field::new("n", xbase::log::redacted()),
        ];
        logger.log(Level::Error, "auth", &"with fields", &fields);
        // As the message and as the target, through `Debug`.
        logger.log(Level::Warn, "auth", &format_args!("{secret:?}"), &[]);
        logger.log(Level::Info, &format!("{bytes:?}"), &"as the target", &[]);

        // Through the macros, on this thread.
        {
            let _scope = xbase::log::scoped(logger.clone());
            xbase::error!("macro", a = secret, b = bytes, c = maybe);
            xbase::warn!("macro", a = &secret, b = Some(&bytes), c = reference);
            xbase::info!(
                "macro",
                a = xbase::log::debug(&secret),
                b = xbase::log::debug(&holder),
                e = error
            );
            xbase::debug!(format_args!("{secret:?} {holder:?}"));
            xbase::trace!(target: "auth", "macro", r#type = secret, password = bytes);
            xbase::log!(Level::Error, "macro", secret = secret);
        }
        logger.flush();

        let text = written();
        assert_no_secret(&name, &text);
        // The records were written: this is not a test of nothing.
        assert_eq!(text.matches("macro").count(), 5, "{name}:\n{text}");
        assert!(text.contains("with fields"), "{name}");
        assert!(text.contains("[redacted]"), "{name}");
    }
}

#[test]
fn what_the_documents_say_is_not_hidden_is_pinned() {
    // The limits, so that a document cannot promise more than this:
    // the value of an exposed secret is ordinary data, and neither the
    // message nor the text of a `Display` value is searched.
    let secret = Secret::new(String::from(SECRET));
    let memory = MemorySink::text();
    let logger = Logger::new(memory.clone());
    let mut message = String::new();
    write!(message, "token {}", secret.expose()).unwrap();
    logger.log(Level::Info, "t", &message, &[]);
    logger.log(
        Level::Info,
        "t",
        &"m",
        &[Field::new("note", secret.expose().to_value())],
    );
    logger.log(
        Level::Info,
        "t",
        &"m",
        &[Field::new("token", secret.expose().to_value())],
    );
    let lines = memory.lines();
    assert!(lines[0].contains(SECRET), "the message is not searched");
    assert!(lines[1].contains(SECRET), "an exposed value is data");
    assert!(!lines[2].contains(SECRET), "a key of the list hides it");
}
