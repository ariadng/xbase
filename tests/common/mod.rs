// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Shared helpers for the integration tests. No dependencies.
//!
//! Use from a test file with:
//!
//! ```ignore
//! mod common;
//! use common::{Rng, json};
//! ```
//!
//! What is here:
//!
//! - [`Rng`]: a SplitMix64 generator with a fixed seed, for
//!   property-style tests. The same seed gives the same values on every
//!   run and every machine, so a failure can be repeated. It is test
//!   code only; it is **not** the random source of the library.
//! - [`mutate`]: small changes to a byte string (flip a bit, delete,
//!   insert, repeat, swap case, add padding, add white space, cut inside
//!   a multi-byte character), for feeding broken input to parsers.
//! - [`json`]: a small strict JSON checker. It refuses everything RFC
//!   8259 refuses, and also duplicate keys. The log tests run every JSON
//!   line through it.
//! - [`text_line`]: a strict reader for the text log line, so that "a
//!   field cannot be forged" is tested by reading the line back.
//! - [`first_unsafe_char`]: finds a raw control, direction or invisible
//!   character in output. It holds its own copy of the escape set, on
//!   purpose: a test must not ask the library what the library should
//!   have escaped.
//!
//! A property test usually looks like this:
//!
//! ```ignore
//! let mut rng = Rng::new(common::DEFAULT_SEED);
//! for case in 0..common::DEFAULT_CASES {
//!     let data = rng.byte_string();
//!     let text = xbase::hex::encode(&data).unwrap();
//!     assert_eq!(xbase::hex::decode(&text).unwrap(), data, "case {case}");
//! }
//! ```
#![allow(dead_code)]

/// The seed to use unless a test wants its own.
pub const DEFAULT_SEED: u64 = 0x5EED_2026_1100_0001;

/// The number of cases of a property test, unless the plan says otherwise.
pub const DEFAULT_CASES: usize = 10_000;

/// Characters that must never show up raw in an error text or a log
/// line, one or more from each group of the escape set, plus `"` and `\`.
pub const HOSTILE_CHARS: &[char] = &[
    '\n',
    '\r',
    '\t',
    '\0',
    '\u{1b}',
    '\u{07}',
    '\u{08}',
    '\u{0c}',
    '\u{7f}',
    '\u{85}',
    '\u{9b}',
    '\u{61c}',
    '\u{200b}',
    '\u{200d}',
    '\u{200e}',
    '\u{200f}',
    '\u{2028}',
    '\u{2029}',
    '\u{202a}',
    '\u{202e}',
    '\u{2060}',
    '\u{2066}',
    '\u{2069}',
    '\u{feff}',
    '\u{fff9}',
    '\u{fffb}',
    '\u{e0001}',
    '\u{e007f}',
    '"',
    '\\',
];

/// The first character of `text` that belongs to the escape set of the
/// library, or `None` when there is none.
///
/// The set (ranges of Unicode 16.0): the controls; the format
/// characters; the line and paragraph separators; every space but
/// U+0020; the variation selectors and every other code point that is
/// "default ignorable"; the non-characters; the blank Braille pattern
/// U+2800. `src/util/escape.rs` lists them one by one.
///
/// This is a copy of the set in `src/util/escape.rs`, kept by hand and
/// written in another way (as tests on the code point, not as one
/// `matches!`). A test in `tests/common_check.rs` compares it, for
/// every scalar value, with the ranges written out a third time.
pub fn first_unsafe_char(text: &str) -> Option<char> {
    text.chars().find(|&c| {
        let cp = u32::from(c);
        // Controls.
        cp <= 0x1F
            || (0x7F..=0x9F).contains(&cp)
            // Line and paragraph separators.
            || cp == 0x2028
            || cp == 0x2029
            // Spaces that are not U+0020.
            || cp == 0x00A0
            || cp == 0x1680
            || (0x2000..=0x200A).contains(&cp)
            || cp == 0x202F
            || cp == 0x205F
            || cp == 0x3000
            // Format characters.
            || cp == 0x00AD
            || (0x0600..=0x0605).contains(&cp)
            || cp == 0x061C
            || cp == 0x06DD
            || cp == 0x070F
            || cp == 0x0890
            || cp == 0x0891
            || cp == 0x08E2
            || (0x200B..=0x200F).contains(&cp)
            || (0x202A..=0x202E).contains(&cp)
            || (0x2060..=0x206F).contains(&cp)
            || cp == 0xFEFF
            || (0xFFF9..=0xFFFB).contains(&cp)
            || cp == 0x110BD
            || cp == 0x110CD
            || (0x13430..=0x1343F).contains(&cp)
            || (0x1BCA0..=0x1BCA3).contains(&cp)
            || (0x1D173..=0x1D17A).contains(&cp)
            // Variation selectors, fillers and the rest of what a
            // renderer leaves out.
            || cp == 0x034F
            || cp == 0x115F
            || cp == 0x1160
            || cp == 0x17B4
            || cp == 0x17B5
            || (0x180B..=0x180F).contains(&cp)
            || cp == 0x2800
            || cp == 0x3164
            || (0xFE00..=0xFE0F).contains(&cp)
            || cp == 0xFFA0
            || (0xFFF0..=0xFFF8).contains(&cp)
            || (0xE0000..=0xE0FFF).contains(&cp)
            // Non-characters.
            || (0xFDD0..=0xFDEF).contains(&cp)
            || cp % 0x1_0000 >= 0xFFFE
    })
}

/// A SplitMix64 generator. Deterministic: the same seed gives the same
/// run. For tests only.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    /// A generator that starts from `seed`.
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    /// The next 64 bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// The next 128 bits.
    pub fn next_u128(&mut self) -> u128 {
        (u128::from(self.next_u64()) << 64) | u128::from(self.next_u64())
    }

    /// The next byte.
    pub fn next_u8(&mut self) -> u8 {
        (self.next_u64() >> 56) as u8
    }

    /// True or false, each half of the time.
    pub fn bool(&mut self) -> bool {
        self.next_u64() >> 63 == 1
    }

    /// True about once in `n` calls. Always false for `n == 0`.
    pub fn one_in(&mut self, n: u64) -> bool {
        n != 0 && self.below(n) == 0
    }

    /// A number in `[0, end)`. Gives 0 when `end` is 0. Good enough for
    /// tests; it is not exactly uniform.
    pub fn below(&mut self, end: u64) -> u64 {
        if end == 0 { 0 } else { self.next_u64() % end }
    }

    /// A number in `[low, high]`, both ends included. Gives `low` when
    /// `high < low`.
    pub fn range(&mut self, low: usize, high: usize) -> usize {
        if high <= low {
            return low;
        }
        let span = (high - low) as u64;
        if span == u64::MAX {
            return self.next_u64() as usize;
        }
        low + self.below(span + 1) as usize
    }

    /// One item of a slice that is not empty.
    ///
    /// # Panics
    ///
    /// Panics when the slice is empty.
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        assert!(!items.is_empty(), "Rng::pick on an empty slice");
        &items[self.below(items.len() as u64) as usize]
    }

    /// Fills a buffer.
    pub fn fill(&mut self, buf: &mut [u8]) {
        for chunk in buf.chunks_mut(8) {
            let bytes = self.next_u64().to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
    }

    /// `len` bytes.
    pub fn bytes(&mut self, len: usize) -> Vec<u8> {
        let mut out = vec![0u8; len];
        self.fill(&mut out);
        out
    }

    /// A length for test data: mostly 0 to 64, often right at or next to
    /// a block border (multiples of 3, 4, 5 and 8), sometimes up to 1 024.
    pub fn len(&mut self) -> usize {
        match self.below(10) {
            0 => self.range(0, 4),
            1..=5 => self.range(0, 64),
            6 | 7 => {
                let block = *self.pick(&[3usize, 4, 5, 8, 16, 32]);
                let count = self.range(0, 12);
                (block * count + self.range(0, 2)).saturating_sub(1)
            }
            8 => self.range(64, 300),
            _ => self.range(300, 1_024),
        }
    }

    /// A byte string with a length from [`Rng::len`]. One time in eight
    /// it is a pattern (all zero, all `0xFF`, or counting up) and not
    /// random bytes.
    pub fn byte_string(&mut self) -> Vec<u8> {
        let len = self.len();
        match self.below(24) {
            0 => vec![0x00; len],
            1 => vec![0xFF; len],
            2 => (0..len).map(|i| i as u8).collect(),
            _ => self.bytes(len),
        }
    }

    /// A string of `len` characters taken from `alphabet`, which must be
    /// ASCII and not empty.
    pub fn ascii_from(&mut self, alphabet: &[u8], len: usize) -> String {
        (0..len).map(|_| char::from(*self.pick(alphabet))).collect()
    }

    /// One character: plain ASCII half of the time, else one of
    /// [`HOSTILE_CHARS`], a multi-byte letter, an emoji, or any scalar
    /// value at all.
    pub fn char(&mut self) -> char {
        match self.below(8) {
            0..=3 => char::from(self.range(0x20, 0x7E) as u8),
            4 => *self.pick(HOSTILE_CHARS),
            5 => *self.pick(&['é', 'ß', 'Ω', '中', '語', '\u{a0}', '\u{fffd}', '１']),
            6 => *self.pick(&['\u{1f600}', '\u{1f512}', '\u{10000}', '\u{10ffff}']),
            _ => loop {
                if let Some(c) = char::from_u32(self.below(0x11_0000) as u32) {
                    break c;
                }
            },
        }
    }

    /// A string of 0 to `max_chars` characters from [`Rng::char`].
    pub fn string(&mut self, max_chars: usize) -> String {
        let len = self.range(0, max_chars);
        (0..len).map(|_| self.char()).collect()
    }
}

/// Small changes to a byte string, for feeding broken input to parsers.
///
/// Every function takes the input by reference and returns a changed
/// copy. On an empty input each returns something sensible (often the
/// empty input again) and never panics.
pub mod mutate {
    use super::Rng;

    /// Flips one bit of one byte.
    pub fn flip_bit(rng: &mut Rng, input: &[u8]) -> Vec<u8> {
        let mut out = input.to_vec();
        if !out.is_empty() {
            let index = rng.range(0, out.len() - 1);
            out[index] ^= 1 << rng.below(8);
        }
        out
    }

    /// Removes one byte.
    pub fn delete(rng: &mut Rng, input: &[u8]) -> Vec<u8> {
        let mut out = input.to_vec();
        if !out.is_empty() {
            out.remove(rng.range(0, out.len() - 1));
        }
        out
    }

    /// Inserts one byte, any value, at any place.
    pub fn insert(rng: &mut Rng, input: &[u8]) -> Vec<u8> {
        let mut out = input.to_vec();
        out.insert(rng.range(0, out.len()), rng.next_u8());
        out
    }

    /// Writes one byte twice.
    pub fn repeat(rng: &mut Rng, input: &[u8]) -> Vec<u8> {
        let mut out = input.to_vec();
        if !out.is_empty() {
            let index = rng.range(0, out.len() - 1);
            out.insert(index, out[index]);
        }
        out
    }

    /// Changes the case of one ASCII letter, when there is one.
    pub fn swap_case(rng: &mut Rng, input: &[u8]) -> Vec<u8> {
        let mut out = input.to_vec();
        let letters: Vec<usize> = (0..out.len())
            .filter(|&i| out[i].is_ascii_alphabetic())
            .collect();
        if !letters.is_empty() {
            let index = *rng.pick(&letters);
            out[index] ^= 0x20;
        }
        out
    }

    /// Adds one to three `=` at the end.
    pub fn add_padding(rng: &mut Rng, input: &[u8]) -> Vec<u8> {
        let mut out = input.to_vec();
        let count = rng.range(1, 3);
        out.resize(out.len() + count, b'=');
        out
    }

    /// Inserts a space, a tab, a CR or an LF at any place.
    pub fn add_whitespace(rng: &mut Rng, input: &[u8]) -> Vec<u8> {
        let mut out = input.to_vec();
        out.insert(rng.range(0, out.len()), *rng.pick(b" \t\r\n"));
        out
    }

    /// Inserts a multi-byte character and cuts the input in the middle
    /// of it, so the result is not valid UTF-8.
    pub fn cut_in_char(rng: &mut Rng, input: &[u8]) -> Vec<u8> {
        let mut out = input.to_vec();
        let at = rng.range(0, out.len());
        out.truncate(at);
        let wide = *rng.pick(&["é", "中", "\u{1f600}"]);
        let keep = rng.range(1, wide.len() - 1);
        out.extend_from_slice(&wide.as_bytes()[..keep]);
        out
    }

    /// One of the changes above, picked at random.
    pub fn any(rng: &mut Rng, input: &[u8]) -> Vec<u8> {
        match rng.below(8) {
            0 => flip_bit(rng, input),
            1 => delete(rng, input),
            2 => insert(rng, input),
            3 => repeat(rng, input),
            4 => swap_case(rng, input),
            5 => add_padding(rng, input),
            6 => add_whitespace(rng, input),
            _ => cut_in_char(rng, input),
        }
    }
}

/// A small strict JSON checker.
///
/// [`parse`](json::parse) accepts exactly the JSON of RFC 8259, with one
/// rule added: an object with the same key twice is an error. That
/// covers: no trailing commas, no comments, no single quotes, no leading
/// zeros or plus signs, no bare `NaN`, no raw control characters inside
/// strings, no bad escapes, no lone surrogates, nothing after the value.
///
/// ```ignore
/// use common::json;
///
/// let line = "{\"level\":\"info\",\"msg\":\"done\",\"count\":2}\n";
/// let value = json::parse_line(line).unwrap();
/// assert_eq!(value.get("msg").and_then(|v| v.as_str()), Some("done"));
/// assert_eq!(value.get("count").and_then(|v| v.as_u64()), Some(2));
/// assert_eq!(value.keys(), ["level", "msg", "count"]);
/// assert!(json::parse("{\"a\":1,\"a\":2}").is_err());
/// ```
pub mod json {
    /// The deepest nesting the checker follows.
    pub const MAX_DEPTH: usize = 64;

    /// A parsed JSON value.
    #[derive(Debug, Clone, PartialEq)]
    pub enum Json {
        /// `null`
        Null,
        /// `true` or `false`
        Bool(bool),
        /// A number, kept as the text it had in the source.
        Number(String),
        /// A string, with its escapes read.
        String(String),
        /// An array.
        Array(Vec<Json>),
        /// An object: the members in source order. No key is there twice.
        Object(Vec<(String, Json)>),
    }

    impl Json {
        /// The member of an object with this key.
        pub fn get(&self, key: &str) -> Option<&Json> {
            match self {
                Json::Object(members) => members.iter().find(|(k, _)| k == key).map(|(_, v)| v),
                _ => None,
            }
        }

        /// The keys of an object, in source order. Empty for anything else.
        pub fn keys(&self) -> Vec<&str> {
            match self {
                Json::Object(members) => members.iter().map(|(k, _)| k.as_str()).collect(),
                _ => Vec::new(),
            }
        }

        /// The text of a string value.
        pub fn as_str(&self) -> Option<&str> {
            match self {
                Json::String(text) => Some(text),
                _ => None,
            }
        }

        /// The items of an array.
        pub fn as_array(&self) -> Option<&[Json]> {
            match self {
                Json::Array(items) => Some(items),
                _ => None,
            }
        }

        /// The value of `true` or `false`.
        pub fn as_bool(&self) -> Option<bool> {
            match self {
                Json::Bool(value) => Some(*value),
                _ => None,
            }
        }

        /// The source text of a number.
        pub fn as_number(&self) -> Option<&str> {
            match self {
                Json::Number(text) => Some(text),
                _ => None,
            }
        }

        /// A number that is a whole `u64`.
        pub fn as_u64(&self) -> Option<u64> {
            self.as_number()?.parse().ok()
        }

        /// A number that is a whole `i64`.
        pub fn as_i64(&self) -> Option<i64> {
            self.as_number()?.parse().ok()
        }

        /// A number as `f64`.
        pub fn as_f64(&self) -> Option<f64> {
            self.as_number()?.parse().ok()
        }

        /// True for `null`.
        pub fn is_null(&self) -> bool {
            matches!(self, Json::Null)
        }
    }

    /// Parses one JSON document. The error says what is wrong and at
    /// which byte.
    pub fn parse(text: &str) -> Result<Json, String> {
        let mut parser = Parser {
            bytes: text.as_bytes(),
            text,
            at: 0,
        };
        parser.skip_space();
        let value = parser.value(0)?;
        parser.skip_space();
        if parser.at != parser.bytes.len() {
            return Err(parser.error("something follows the value"));
        }
        Ok(value)
    }

    /// Parses one log line: it must be one JSON object followed by
    /// exactly one line feed, with no other line break anywhere (also not
    /// between tokens, where JSON alone would allow one).
    pub fn parse_line(line: &str) -> Result<Json, String> {
        let Some(body) = line.strip_suffix('\n') else {
            return Err("the line does not end in a line feed".to_string());
        };
        if body.contains('\n') || body.contains('\r') {
            return Err("the line holds a line break before its end".to_string());
        }
        let value = parse(body)?;
        match value {
            Json::Object(_) => Ok(value),
            _ => Err("the line is not a JSON object".to_string()),
        }
    }

    struct Parser<'a> {
        bytes: &'a [u8],
        text: &'a str,
        at: usize,
    }

    impl Parser<'_> {
        fn error(&self, what: &str) -> String {
            format!("{what} at byte {}", self.at)
        }

        fn peek(&self) -> Option<u8> {
            self.bytes.get(self.at).copied()
        }

        fn skip_space(&mut self) {
            while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                self.at += 1;
            }
        }

        fn eat(&mut self, byte: u8) -> bool {
            if self.peek() == Some(byte) {
                self.at += 1;
                true
            } else {
                false
            }
        }

        fn literal(&mut self, word: &str, value: Json) -> Result<Json, String> {
            if self.bytes[self.at..].starts_with(word.as_bytes()) {
                self.at += word.len();
                Ok(value)
            } else {
                Err(self.error("not a JSON value"))
            }
        }

        fn value(&mut self, depth: usize) -> Result<Json, String> {
            if depth > MAX_DEPTH {
                return Err(self.error("nested too deep"));
            }
            match self.peek() {
                None => Err(self.error("the text ends where a value should be")),
                Some(b'{') => self.object(depth),
                Some(b'[') => self.array(depth),
                Some(b'"') => Ok(Json::String(self.string()?)),
                Some(b't') => self.literal("true", Json::Bool(true)),
                Some(b'f') => self.literal("false", Json::Bool(false)),
                Some(b'n') => self.literal("null", Json::Null),
                Some(b'-' | b'0'..=b'9') => self.number(),
                Some(_) => Err(self.error("not a JSON value")),
            }
        }

        fn object(&mut self, depth: usize) -> Result<Json, String> {
            self.at += 1;
            let mut members: Vec<(String, Json)> = Vec::new();
            self.skip_space();
            if self.eat(b'}') {
                return Ok(Json::Object(members));
            }
            loop {
                self.skip_space();
                if self.peek() != Some(b'"') {
                    return Err(self.error("an object key must be a string"));
                }
                let key = self.string()?;
                if members.iter().any(|(k, _)| *k == key) {
                    return Err(self.error(&format!("duplicate key {key:?}")));
                }
                self.skip_space();
                if !self.eat(b':') {
                    return Err(self.error("no colon after an object key"));
                }
                self.skip_space();
                let value = self.value(depth + 1)?;
                members.push((key, value));
                self.skip_space();
                if self.eat(b',') {
                    continue;
                }
                if self.eat(b'}') {
                    return Ok(Json::Object(members));
                }
                return Err(self.error("no comma or closing brace in an object"));
            }
        }

        fn array(&mut self, depth: usize) -> Result<Json, String> {
            self.at += 1;
            let mut items = Vec::new();
            self.skip_space();
            if self.eat(b']') {
                return Ok(Json::Array(items));
            }
            loop {
                self.skip_space();
                items.push(self.value(depth + 1)?);
                self.skip_space();
                if self.eat(b',') {
                    continue;
                }
                if self.eat(b']') {
                    return Ok(Json::Array(items));
                }
                return Err(self.error("no comma or closing bracket in an array"));
            }
        }

        fn digits(&mut self) -> usize {
            let start = self.at;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.at += 1;
            }
            self.at - start
        }

        fn number(&mut self) -> Result<Json, String> {
            let start = self.at;
            self.eat(b'-');
            if self.eat(b'0') {
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(self.error("a number has a leading zero"));
                }
            } else if self.digits() == 0 {
                return Err(self.error("a number has no digits"));
            }
            if self.eat(b'.') && self.digits() == 0 {
                return Err(self.error("no digits after the decimal point"));
            }
            if matches!(self.peek(), Some(b'e' | b'E')) {
                self.at += 1;
                if !self.eat(b'+') {
                    self.eat(b'-');
                }
                if self.digits() == 0 {
                    return Err(self.error("no digits in the exponent"));
                }
            }
            Ok(Json::Number(self.text[start..self.at].to_string()))
        }

        fn hex4(&mut self) -> Result<u32, String> {
            let mut value = 0u32;
            for _ in 0..4 {
                let digit = match self.peek() {
                    Some(b @ b'0'..=b'9') => b - b'0',
                    Some(b @ b'a'..=b'f') => b - b'a' + 10,
                    Some(b @ b'A'..=b'F') => b - b'A' + 10,
                    _ => return Err(self.error("a \\u escape needs four hex digits")),
                };
                value = value * 16 + u32::from(digit);
                self.at += 1;
            }
            Ok(value)
        }

        fn string(&mut self) -> Result<String, String> {
            self.at += 1;
            let mut out = String::new();
            loop {
                let run_start = self.at;
                while let Some(byte) = self.peek() {
                    if byte == b'"' || byte == b'\\' || byte < 0x20 {
                        break;
                    }
                    self.at += 1;
                }
                // The run ends at an ASCII byte or at the end, so it is
                // on a character border.
                out.push_str(&self.text[run_start..self.at]);
                match self.peek() {
                    None => return Err(self.error("the text ends inside a string")),
                    Some(b'"') => {
                        self.at += 1;
                        return Ok(out);
                    }
                    Some(b'\\') => {
                        self.at += 1;
                        self.escape(&mut out)?;
                    }
                    Some(_) => return Err(self.error("a raw control character in a string")),
                }
            }
        }

        fn escape(&mut self, out: &mut String) -> Result<(), String> {
            let Some(byte) = self.peek() else {
                return Err(self.error("the text ends inside an escape"));
            };
            self.at += 1;
            match byte {
                b'"' => out.push('"'),
                b'\\' => out.push('\\'),
                b'/' => out.push('/'),
                b'b' => out.push('\u{08}'),
                b'f' => out.push('\u{0c}'),
                b'n' => out.push('\n'),
                b'r' => out.push('\r'),
                b't' => out.push('\t'),
                b'u' => {
                    let first = self.hex4()?;
                    let code = match first {
                        0xD800..=0xDBFF => {
                            if !(self.eat(b'\\') && self.eat(b'u')) {
                                return Err(self.error("a high surrogate with no low one"));
                            }
                            let second = self.hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&second) {
                                return Err(self.error("a high surrogate with no low one"));
                            }
                            0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
                        }
                        0xDC00..=0xDFFF => {
                            return Err(self.error("a low surrogate with no high one"));
                        }
                        other => other,
                    };
                    match char::from_u32(code) {
                        Some(c) => out.push(c),
                        None => return Err(self.error("an escape that is no character")),
                    }
                }
                _ => {
                    self.at -= 1;
                    return Err(self.error("an unknown escape"));
                }
            }
            Ok(())
        }
    }
}

/// A strict reader for the text log line of `TextSink`:
/// `[time ]LEVEL target "message" key=value ...`. It is written apart
/// from the library, so a test that says "a field cannot be forged"
/// can prove it by reading the line back, not by searching it.
///
/// Refused: a level that is not one of the five, a message without
/// quotes, a bare value with a character that is not a letter or digit
/// of ASCII or one of `_.:/@+-`, a key with a character that is not
/// one of those without `:/@+`, an empty key or one over 64 bytes, a
/// key that is there twice, an escape the sink never writes, a quote
/// that is not closed, two spaces in a row, and anything after the
/// last value.
pub mod text_line {
    /// One value of a text line as it was read back.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Token {
        pub text: String,
        pub quoted: bool,
    }

    impl Token {
        pub fn bare(text: &str) -> Token {
            Token {
                text: text.to_string(),
                quoted: false,
            }
        }

        pub fn quoted(text: &str) -> Token {
            Token {
                text: text.to_string(),
                quoted: true,
            }
        }
    }

    /// A text line read back.
    #[derive(Debug)]
    pub struct TextLine {
        pub time: Option<String>,
        pub level: String,
        pub target: Token,
        pub message: Token,
        pub fields: Vec<(String, Token)>,
    }

    impl TextLine {
        pub fn get(&self, key: &str) -> Option<&Token> {
            self.fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
        }
    }

    pub fn is_bare_char(c: char) -> bool {
        c.is_ascii_alphanumeric() || "_.:/@+-".contains(c)
    }

    pub fn is_key_char(c: char) -> bool {
        c.is_ascii_alphanumeric() || "_.-".contains(c)
    }

    /// Reads one value at the start of `rest`: quoted, or bare. Gives the
    /// value and what follows it.
    pub fn read_token(rest: &str) -> Result<(Token, &str), String> {
        if let Some(inner) = rest.strip_prefix('"') {
            let mut text = String::new();
            let mut chars = inner.char_indices();
            while let Some((at, c)) = chars.next() {
                match c {
                    '"' => {
                        let token = Token { text, quoted: true };
                        return Ok((token, &inner[at + 1..]));
                    }
                    '\\' => match chars.next().map(|(_, c)| c) {
                        Some('n') => text.push('\n'),
                        Some('r') => text.push('\r'),
                        Some('t') => text.push('\t'),
                        Some('\\') => text.push('\\'),
                        Some('"') => text.push('"'),
                        Some('u') => {
                            if chars.next().map(|(_, c)| c) != Some('{') {
                                return Err("\\u without {".to_string());
                            }
                            let mut hex = String::new();
                            loop {
                                match chars.next().map(|(_, c)| c) {
                                    Some('}') => break,
                                    Some(c) if c.is_ascii_hexdigit() && !c.is_ascii_uppercase() => {
                                        hex.push(c)
                                    }
                                    other => return Err(format!("bad \\u escape: {other:?}")),
                                }
                            }
                            let code = u32::from_str_radix(&hex, 16).map_err(|e| e.to_string())?;
                            text.push(char::from_u32(code).ok_or("not a character")?);
                        }
                        other => return Err(format!("unknown escape {other:?}")),
                    },
                    c => text.push(c),
                }
            }
            return Err("a quote is never closed".to_string());
        }
        if let Some(after) = rest.strip_prefix("[redacted]") {
            return Ok((Token::bare("[redacted]"), after));
        }
        let end = rest.find(|c| !is_bare_char(c)).unwrap_or(rest.len());
        if end == 0 {
            return Err(format!("no value at {rest:?}"));
        }
        Ok((Token::bare(&rest[..end]), &rest[end..]))
    }

    /// Reads a whole text line, strictly. Anything the format does not
    /// allow is an error.
    pub fn parse_text_line(line: &str, with_time: bool) -> Result<TextLine, String> {
        let mut rest = line.strip_suffix('\n').ok_or("no line break")?;
        let mut time = None;
        if with_time {
            let stamp = rest.get(..24).ok_or("too short for a time")?;
            rest = rest[24..]
                .strip_prefix(' ')
                .ok_or("no space after the time")?;
            time = Some(stamp.to_string());
        }
        let level = rest.get(..5).ok_or("too short for a level")?.to_string();
        if !["TRACE", "DEBUG", "INFO ", "WARN ", "ERROR"].contains(&level.as_str()) {
            return Err(format!("bad level {level:?}"));
        }
        rest = rest[5..]
            .strip_prefix(' ')
            .ok_or("no space after the level")?;
        let (target, after) = read_token(rest)?;
        rest = after.strip_prefix(' ').ok_or("no space after the target")?;
        let (message, after) = read_token(rest)?;
        if !message.quoted {
            return Err("the message is not quoted".to_string());
        }
        rest = after;
        let mut fields = Vec::new();
        let mut seen = std::collections::HashSet::new();
        while !rest.is_empty() {
            rest = rest.strip_prefix(' ').ok_or("no space before a field")?;
            let end = rest.find('=').ok_or("a field without =")?;
            let key = &rest[..end];
            if key.is_empty() || !key.chars().all(is_key_char) {
                return Err(format!("bad key {key:?}"));
            }
            if key.len() > 64 {
                return Err(format!("a key of {} bytes", key.len()));
            }
            if !seen.insert(key.to_string()) {
                return Err(format!("the key {key:?} is there twice"));
            }
            let (value, after) = read_token(&rest[end + 1..])?;
            fields.push((key.to_string(), value));
            rest = after;
        }
        Ok(TextLine {
            time,
            level,
            target,
            message,
            fields,
        })
    }
}
