// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Tests of the shared test helpers in `tests/common`: the generator,
//! the mutators and the JSON checker. Other test files lean on these, so
//! they are checked here first.

mod common;

use common::json::{self, Json};
use common::{HOSTILE_CHARS, Rng, first_unsafe_char, mutate};

#[test]
fn the_generator_gives_the_known_splitmix64_values() {
    // Reference values of SplitMix64 for seed 0.
    let mut rng = Rng::new(0);
    assert_eq!(rng.next_u64(), 0xE220_A839_7B1D_CDAF);
    assert_eq!(rng.next_u64(), 0x6E78_9E6A_A1B9_65F4);
    assert_eq!(rng.next_u64(), 0x06C4_5D18_8009_454F);
}

#[test]
fn the_same_seed_gives_the_same_run() {
    let mut a = Rng::new(common::DEFAULT_SEED);
    let mut b = Rng::new(common::DEFAULT_SEED);
    for _ in 0..100 {
        assert_eq!(a.byte_string(), b.byte_string());
        assert_eq!(a.string(40), b.string(40));
        assert_eq!(a.next_u128(), b.next_u128());
    }
    let mut c = Rng::new(common::DEFAULT_SEED + 1);
    assert_ne!(a.next_u64(), c.next_u64());
}

#[test]
fn ranges_stay_in_range() {
    let mut rng = Rng::new(1);
    let mut seen = [false; 7];
    for _ in 0..10_000 {
        assert!(rng.below(6) < 6);
        let n = rng.range(3, 9);
        assert!((3..=9).contains(&n));
        seen[n - 3] = true;
        assert!(rng.len() <= 1_024);
        assert!(rng.string(12).chars().count() <= 12);
    }
    assert!(seen.iter().all(|&s| s));
    assert_eq!(rng.below(0), 0);
    assert_eq!(rng.below(1), 0);
    assert_eq!(rng.range(5, 5), 5);
    assert_eq!(rng.range(9, 3), 9);
    assert!(!rng.one_in(0));
    assert!(rng.one_in(1));
    let _ = rng.range(0, usize::MAX);
    assert_eq!(rng.bytes(13).len(), 13);
    assert!(rng.bytes(0).is_empty());
    let text = rng.ascii_from(b"ab", 50);
    assert_eq!(text.len(), 50);
    assert!(text.bytes().all(|b| b == b'a' || b == b'b'));
}

#[test]
fn lengths_and_characters_cover_the_interesting_cases() {
    let mut rng = Rng::new(2);
    let mut zero = false;
    let mut long = false;
    let mut hostile = false;
    let mut wide = false;
    for _ in 0..5_000 {
        let len = rng.len();
        zero |= len == 0;
        long |= len > 300;
        let c = rng.char();
        hostile |= HOSTILE_CHARS.contains(&c);
        wide |= c.len_utf8() == 4;
    }
    assert!(zero && long && hostile && wide);
}

#[test]
fn mutators_change_the_input_and_never_panic() {
    let mut rng = Rng::new(3);
    let input = b"Zm9vYmFy".to_vec();
    for _ in 0..2_000 {
        assert_ne!(mutate::flip_bit(&mut rng, &input), input);
        assert_eq!(mutate::delete(&mut rng, &input).len(), input.len() - 1);
        assert_eq!(mutate::insert(&mut rng, &input).len(), input.len() + 1);
        assert_eq!(mutate::repeat(&mut rng, &input).len(), input.len() + 1);
        assert_ne!(mutate::swap_case(&mut rng, &input), input);
        assert!(mutate::add_padding(&mut rng, &input).ends_with(b"="));
        assert_eq!(
            mutate::add_whitespace(&mut rng, &input).len(),
            input.len() + 1
        );
        assert!(std::str::from_utf8(&mutate::cut_in_char(&mut rng, &input)).is_err());
        let _ = mutate::any(&mut rng, &input);
    }
    // Empty input and input with nothing to change.
    for _ in 0..200 {
        assert!(mutate::flip_bit(&mut rng, b"").is_empty());
        assert!(mutate::delete(&mut rng, b"").is_empty());
        assert!(mutate::repeat(&mut rng, b"").is_empty());
        assert_eq!(mutate::insert(&mut rng, b"").len(), 1);
        assert_eq!(mutate::swap_case(&mut rng, b"1234"), b"1234");
        assert!(!mutate::cut_in_char(&mut rng, b"").is_empty());
        let _ = mutate::any(&mut rng, b"");
    }
}

#[test]
fn the_unsafe_set_is_found() {
    assert_eq!(
        first_unsafe_char("plain text, é, \u{1f600}, \" and \\"),
        None
    );
    assert_eq!(first_unsafe_char(""), None);
    for &c in HOSTILE_CHARS {
        let text = format!("ab{c}cd");
        if c == '"' || c == '\\' {
            assert_eq!(first_unsafe_char(&text), None);
        } else {
            assert_eq!(first_unsafe_char(&text), Some(c), "U+{:04X}", u32::from(c));
        }
    }
    // The borders of each range.
    for cp in [
        0x00u32, 0x1F, 0x7F, 0x80, 0x9F, 0x61C, 0x200B, 0x200F, 0x2028, 0x202E, 0x2060, 0x2066,
        0x2069, 0xAD, 0x34F, 0x2061, 0x2064, 0x206A, 0x206F, 0x3164, 0xFFA0, 0xFEFF, 0xFFF9,
        0xFFFB, 0xE0000, 0xE007F,
        // Added for defect D4 of the edge-case audit.
        0xA0, 0x600, 0x605, 0x6DD, 0x70F, 0x890, 0x891, 0x8E2, 0x1680, 0x2000, 0x200A, 0x202F,
        0x205F, 0x2065, 0x2800, 0x3000, 0xFDD0, 0xFDEF, 0xFE00, 0xFE0F, 0xFFF0, 0xFFF8, 0xFFFE,
        0xFFFF, 0x110BD, 0x110CD, 0x13430, 0x1343F, 0x1BCA0, 0x1BCA3, 0x1D173, 0x1D17A, 0x1FFFE,
        0xDFFFF, 0xE0080, 0xE0100, 0xE01EF, 0xE0FFF, 0x10FFFE, 0x10FFFF,
    ] {
        let c = char::from_u32(cp).unwrap();
        assert_eq!(first_unsafe_char(&c.to_string()), Some(c), "U+{cp:04X}");
    }
    for cp in [
        0x20u32, 0x7E, 0xA1, 0x5FF, 0x606, 0x61B, 0x61D, 0x6DC, 0x6DE, 0x88F, 0x892, 0x167F,
        0x1681, 0x1FFF, 0x2010, 0x2027, 0x2030, 0x205E, 0x2070, 0x27FF, 0x2801, 0x2FFF, 0x3001,
        0xE000, 0xF8FF, 0xFDCF, 0xFDF0, 0xFDFF, 0xFE10, 0xFEFE, 0xFF00, 0xFFEF, 0xFFFC, 0xFFFD,
        0x10000, 0x110BC, 0x110BE, 0x1342F, 0x13440, 0x1BC9F, 0x1BCA4, 0x1D172, 0x1D17B, 0x1FFFD,
        0xDFFFD, 0xE1000, 0xF0000, 0x10FFFD,
    ] {
        let c = char::from_u32(cp).unwrap();
        assert_eq!(first_unsafe_char(&c.to_string()), None, "U+{cp:04X}");
    }
}

#[test]
fn json_accepts_valid_documents() {
    assert_eq!(json::parse("null"), Ok(Json::Null));
    assert_eq!(json::parse(" true "), Ok(Json::Bool(true)));
    assert_eq!(json::parse("false"), Ok(Json::Bool(false)));
    assert_eq!(json::parse("[]"), Ok(Json::Array(vec![])));
    assert_eq!(json::parse("{}"), Ok(Json::Object(vec![])));
    assert_eq!(json::parse("\"\""), Ok(Json::String(String::new())));
    for number in [
        "0",
        "-0",
        "7",
        "-12",
        "0.5",
        "-0.0",
        "1e300",
        "1E-5",
        "2.5e+10",
        "5e-324",
        "18446744073709551615",
        "1.7976931348623157e308",
    ] {
        assert_eq!(
            json::parse(number),
            Ok(Json::Number(number.to_string())),
            "{number}"
        );
    }
    let value = json::parse(
        "{ \"a\" : [1, 2.5, \"x\", null, true, {\"b\": []}], \"c\": {\"a\": 1}, \"\": 0 }",
    )
    .unwrap();
    assert_eq!(value.keys(), ["a", "c", ""]);
    assert_eq!(value.get("a").unwrap().as_array().unwrap().len(), 6);
    // The same key in two different objects is fine.
    assert_eq!(value.get("c").unwrap().get("a").unwrap().as_u64(), Some(1));
    assert_eq!(value.get("missing"), None);
}

#[test]
fn json_reads_strings_and_escapes() {
    let cases: &[(&str, &str)] = &[
        (r#""abc""#, "abc"),
        (r#""a\nb\r\t""#, "a\nb\r\t"),
        (r#""\b\f\/\\\"""#, "\u{08}\u{0c}/\\\""),
        (r#""\u0041\u00e9\u00E9""#, "Aéé"),
        (r#""\u0000\u001b\u007f""#, "\0\u{1b}\u{7f}"),
        (r#""\u2028\u202e\ufeff""#, "\u{2028}\u{202e}\u{feff}"),
        (r#""\ud83d\ude00""#, "\u{1f600}"),
        (r#""\uDB40\uDC01""#, "\u{e0001}"),
        ("\"é 中 \u{1f600} \u{7f}\"", "é 中 \u{1f600} \u{7f}"),
    ];
    for (source, expected) in cases {
        assert_eq!(
            json::parse(source),
            Ok(Json::String(expected.to_string())),
            "{source}"
        );
    }
}

#[test]
fn json_refuses_invalid_documents() {
    let bad: &[&str] = &[
        "",
        " ",
        "nul",
        "True",
        "NaN",
        "inf",
        "-inf",
        "Infinity",
        "undefined",
        "'a'",
        "01",
        "-01",
        "+1",
        "1.",
        ".5",
        "1e",
        "1e+",
        "-",
        "0x10",
        "1 2",
        "[1,]",
        "[,1]",
        "[1 2]",
        "[",
        "]",
        "[1",
        "{",
        "}",
        "{\"a\"}",
        "{\"a\":}",
        "{\"a\":1,}",
        "{,\"a\":1}",
        "{a:1}",
        "{1:1}",
        "{\"a\":1 \"b\":2}",
        "{\"a\" 1}",
        "{} {}",
        "{}x",
        "// c\n1",
        "\"abc",
        "\"a\nb\"",
        "\"a\tb\"",
        "\"\u{0}\"",
        "\"\u{1f}\"",
        r#""\x41""#,
        r#""\a""#,
        r#""\u12""#,
        r#""\u12G4""#,
        r#""\ud83d""#,
        r#""\ud83dx""#,
        r#""\ud83d\n""#,
        r#""\ud83d\u0041""#,
        r#""\ude00""#,
        r#""\""#,
    ];
    for text in bad {
        assert!(json::parse(text).is_err(), "accepted: {text:?}");
    }
}

#[test]
fn json_refuses_duplicate_keys() {
    assert!(json::parse(r#"{"a":1,"a":2}"#).is_err());
    assert!(json::parse(r#"{"a":1,"b":2,"a":3}"#).is_err());
    assert!(json::parse(r#"{"x":{"k":1,"k":1}}"#).is_err());
    assert!(json::parse(r#"[{"k":1,"k":1}]"#).is_err());
    // The same key written with an escape is still the same key.
    assert!(json::parse(r#"{"a":1,"a":2}"#).is_err());
    assert!(json::parse(r#"{"level":"info","level":"error"}"#).is_err());
    let error = json::parse(r#"{"a":1,"a":2}"#).unwrap_err();
    assert!(error.contains("duplicate key"), "{error}");
    assert!(json::parse(r#"{"a":1,"A":2,"a ":3}"#).is_ok());
}

#[test]
fn json_stops_at_a_depth_limit() {
    let deep_ok = format!("{}1{}", "[".repeat(60), "]".repeat(60));
    assert!(json::parse(&deep_ok).is_ok());
    let too_deep = format!("{}1{}", "[".repeat(100_000), "]".repeat(100_000));
    assert!(json::parse(&too_deep).is_err());
}

#[test]
fn json_line_rules() {
    let value = json::parse_line("{\"level\":\"info\",\"msg\":\"done\",\"count\":2}\n").unwrap();
    assert_eq!(value.get("msg").and_then(|v| v.as_str()), Some("done"));
    assert_eq!(value.get("count").and_then(|v| v.as_u64()), Some(2));
    assert_eq!(value.get("count").and_then(|v| v.as_i64()), Some(2));
    assert_eq!(value.get("count").and_then(|v| v.as_f64()), Some(2.0));
    assert_eq!(value.get("count").and_then(|v| v.as_number()), Some("2"));
    assert_eq!(value.get("level").and_then(|v| v.as_bool()), None);
    assert!(!value.is_null());
    assert_eq!(value.keys(), ["level", "msg", "count"]);

    assert!(json::parse_line("{\"a\":1}").is_err());
    assert!(json::parse_line("{\"a\":1}\n\n").is_err());
    assert!(json::parse_line("{\"a\":\n1}\n").is_err());
    assert!(json::parse_line("{\"a\":1}\r\n").is_err());
    assert!(json::parse_line("[1]\n").is_err());
    assert!(json::parse_line("\"text\"\n").is_err());
    assert!(json::parse_line("{\"a\":1,\"a\":1}\n").is_err());
    assert!(json::parse_line("\n").is_err());
}

#[test]
fn json_never_panics_on_broken_text() {
    let mut rng = Rng::new(4);
    let seeds: &[&str] = &[
        r#"{"ts":"2026-11-21T15:36:02.123Z","level":"warn","msg":"a\nb","n":-1.5e3,"l":[1,null]}"#,
        r#"["\ud83d\ude00","\\","é"]"#,
    ];
    for _ in 0..20_000 {
        let mut bytes = rng.pick(seeds).as_bytes().to_vec();
        for _ in 0..rng.range(1, 4) {
            bytes = mutate::any(&mut rng, &bytes);
        }
        let text = String::from_utf8_lossy(&bytes);
        let _ = json::parse(&text);
        let _ = json::parse_line(&text);
    }
}

#[test]
fn the_copy_of_the_escape_set_is_the_documented_one() {
    // Finding B14 of the wave 1 review: the copy in `tests/common` is
    // kept in step with `src/util/escape.rs` by hand. Here are the
    // ranges a third time, as the header of that file lists them, and
    // every scalar value is asked. Defect D4 of the edge-case audit
    // widened the set; the ranges are those of Unicode 16.0.
    const RANGES: &[(u32, u32)] = &[
        // Proposal 5.7.
        (0x0000, 0x001F),
        (0x007F, 0x007F),
        (0x0080, 0x009F),
        (0x2028, 0x2029),
        (0x061C, 0x061C),
        (0x200E, 0x200F),
        (0x202A, 0x202E),
        (0x2066, 0x2069),
        (0x200B, 0x200D),
        (0x2060, 0x2060),
        (0xFEFF, 0xFEFF),
        (0xFFF9, 0xFFFB),
        (0xE0000, 0xE007F),
        // Added by the orchestrator after the wave 1 review.
        (0x00AD, 0x00AD),
        (0x034F, 0x034F),
        (0x115F, 0x1160),
        (0x17B4, 0x17B5),
        (0x180B, 0x180F),
        (0x2061, 0x2064),
        (0x206A, 0x206F),
        (0x3164, 0x3164),
        (0xFFA0, 0xFFA0),
        // Added for defect D4. The rest of the format characters.
        (0x0600, 0x0605),
        (0x06DD, 0x06DD),
        (0x070F, 0x070F),
        (0x0890, 0x0891),
        (0x08E2, 0x08E2),
        (0x110BD, 0x110BD),
        (0x110CD, 0x110CD),
        (0x13430, 0x1343F),
        (0x1BCA0, 0x1BCA3),
        (0x1D173, 0x1D17A),
        // The variation selectors.
        (0xFE00, 0xFE0F),
        (0xE0100, 0xE01EF),
        // The spaces that are not U+0020.
        (0x00A0, 0x00A0),
        (0x1680, 0x1680),
        (0x2000, 0x200A),
        (0x202F, 0x202F),
        (0x205F, 0x205F),
        (0x3000, 0x3000),
        // The non-characters of the first plane; the other planes are
        // handled below.
        (0xFDD0, 0xFDEF),
        // Reserved code points that a renderer leaves out, and the
        // blank Braille pattern.
        (0x2065, 0x2065),
        (0xFFF0, 0xFFF8),
        (0xE0080, 0xE00FF),
        (0xE01F0, 0xE0FFF),
        (0x2800, 0x2800),
    ];
    let mut in_set = 0;
    for code in 0..=0x10_FFFFu32 {
        let Some(c) = char::from_u32(code) else {
            continue;
        };
        // The last two code points of each of the 17 planes.
        let non_character = code & 0xFFFF >= 0xFFFE;
        let listed = non_character
            || RANGES
                .iter()
                .any(|&(low, high)| (low..=high).contains(&code));
        let found = first_unsafe_char(c.encode_utf8(&mut [0u8; 4])).is_some();
        assert_eq!(found, listed, "U+{code:04X}");
        in_set += usize::from(listed);
    }
    // 215 of the proposal, 23 added after the wave 1 review, and the
    // characters added for defect D4, group by group.
    let d4 = 6 + 1 + 1 + 2 + 1 + 1 + 1 + 16 + 4 + 8 // format
        + 16 + 240 // variation selectors
        + 1 + 1 + 11 + 1 + 1 + 1 // spaces
        + 32 + 34 // non-characters
        + 1 + 9 + 128 + 3_600 // reserved
        + 1; // Braille
    assert_eq!(in_set, 215 + 23 + d4);
    // The library escapes exactly this set: what it prints for each
    // character either holds the character or does not.
    for code in 0..=0x10_FFFFu32 {
        let Some(c) = char::from_u32(code) else {
            continue;
        };
        let text = c.to_string();
        let echoed = xbase::error::echo(&text);
        let escaped = echoed != text;
        let expected = first_unsafe_char(&text).is_some() || c == '\\';
        assert_eq!(escaped, expected, "U+{code:04X}");
    }
}

#[test]
fn the_text_line_reader_reads_what_the_sink_writes() {
    use common::text_line::{Token, parse_text_line};
    let line = "2026-11-21T15:36:02.123Z WARN  audit \"login failed\" user=alice tries=3 \
                note=\"two words\" esc=\"a\\n\\\"b\\\\ \\u{202e}\" token=[redacted]\n";
    let read = parse_text_line(line, true).unwrap();
    assert_eq!(read.time.as_deref(), Some("2026-11-21T15:36:02.123Z"));
    assert_eq!(read.level, "WARN ");
    assert_eq!(read.target, Token::bare("audit"));
    assert_eq!(read.message, Token::quoted("login failed"));
    assert_eq!(read.fields.len(), 5);
    assert_eq!(read.get("user"), Some(&Token::bare("alice")));
    assert_eq!(read.get("tries"), Some(&Token::bare("3")));
    assert_eq!(read.get("note"), Some(&Token::quoted("two words")));
    assert_eq!(read.get("esc"), Some(&Token::quoted("a\n\"b\\ \u{202e}")));
    assert_eq!(read.get("token"), Some(&Token::bare("[redacted]")));
    assert_eq!(read.get("other"), None);

    let read = parse_text_line("INFO  \"a b\" \"\"\n", false).unwrap();
    assert_eq!(read.time, None);
    assert_eq!(read.target, Token::quoted("a b"));
    assert_eq!(read.message, Token::quoted(""));
    assert!(read.fields.is_empty());

    // A message that tries to pass for fields is one quoted text.
    let read = parse_text_line("ERROR t \"done user=admin level=ERROR\" n=1\n", false).unwrap();
    assert_eq!(read.message, Token::quoted("done user=admin level=ERROR"));
    assert_eq!(read.fields, [("n".to_string(), Token::bare("1"))]);
}

#[test]
fn the_text_line_reader_refuses_what_the_sink_never_writes() {
    use common::text_line::parse_text_line;
    for (line, why) in [
        ("INFO  t \"m\"", "no line break"),
        ("INFO t \"m\"\n", "the level column is five wide"),
        ("NOTE  t \"m\"\n", "an unknown level"),
        ("info  t \"m\"\n", "a level in lower case"),
        ("INFO  t m\n", "a message without quotes"),
        ("INFO  t \"m\n", "a quote that is not closed"),
        ("INFO  t \"m\" \n", "a space at the end"),
        ("INFO  t \"m\"  a=1\n", "two spaces"),
        ("INFO  t \"m\" a\n", "a field without ="),
        ("INFO  t \"m\" =1\n", "an empty key"),
        ("INFO  t \"m\" a b=1\n", "a key with a space"),
        ("INFO  t \"m\" a=\n", "an empty bare value"),
        ("INFO  t \"m\" a=x y\n", "a bare value with a space"),
        ("INFO  t \"m\" a=é\n", "a bare value outside the bare set"),
        ("INFO  t \"m\" a=1 a=2\n", "a key twice"),
        ("INFO  t \"m\" a=\"x\"y\n", "text after a closing quote"),
        (
            "INFO  t \"m\" a=\"\\x\"\n",
            "an escape the sink never writes",
        ),
        ("INFO  t \"m\" a=\"\\u{}\"\n", "an empty \\u escape"),
        ("INFO  t \"m\" a=\"\\u{1F600}\"\n", "upper-case hex"),
        ("INFO  t \"m\" a=\"\\u{d800}\"\n", "not a character"),
        (
            "INFO  t \"m\" a=\"\\u0041\"\n",
            "the JSON form of an escape",
        ),
        ("INFO   \"m\"\n", "no target"),
        ("\n", "an empty line"),
        ("", "nothing"),
    ] {
        assert!(parse_text_line(line, false).is_err(), "{why}: {line:?}");
    }
    let long_key = format!("INFO  t \"m\" {}=1\n", "k".repeat(65));
    assert!(parse_text_line(&long_key, false).is_err());
    let key_64 = format!("INFO  t \"m\" {}=1\n", "k".repeat(64));
    assert!(parse_text_line(&key_64, false).is_ok());
    // With a time asked for, a line without one is refused.
    assert!(parse_text_line("INFO  t \"m\"\n", true).is_err());
    assert!(parse_text_line("2026-11-21T15:36:02.123Z INFO  t \"m\"\n", true).is_ok());
    // Never a panic, whatever the text.
    let mut rng = Rng::new(common::DEFAULT_SEED);
    for _ in 0..3_000 {
        let text = rng.string(60);
        let _ = parse_text_line(&text, rng.bool());
        let _ = parse_text_line(&format!("INFO  t \"{text}\" a={text}\n"), false);
    }
}
