// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `xbase::Ulid` and `UlidGenerator`: catalogue 7.8 of the proposal
//! (L1 to L22), the vectors of 8.3, and the cases found while the
//! package was written (L23 to L25). L31 was added after the wave 2
//! review; L26 to L30 (failing sources, the child of a `fork`, the
//! poisoned lock, the far ends of the clock) need a look inside and are
//! unit tests in `src/ulid/monotonic.rs`.
//!
//! The tests here have their own copy of the alphabet and their own
//! slow codec. A test must not ask the library what the library should
//! have written.

mod common;

use xbase::ulid::UlidGenerator;
use xbase::{Attr, Error, ErrorKind, Ulid, Uuid};

/// The alphabet, as the ULID spec prints it.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// The example of the ULID spec.
const SPEC: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";

const MAX_MILLIS: u64 = (1 << 48) - 1;
const MAX_RANDOM: u128 = (1 << 80) - 1;

/// The value of a symbol by a plain search of the table: `None` for
/// every byte that is not one of the 32 symbols in either case.
fn strict_value(byte: u8) -> Option<u8> {
    let upper = byte.to_ascii_uppercase();
    ALPHABET.iter().position(|&c| c == upper).map(|n| n as u8)
}

/// The same with Crockford's rule for text typed by hand.
fn lenient_value(byte: u8) -> Option<u8> {
    match byte {
        b'I' | b'i' | b'L' | b'l' => Some(1),
        b'O' | b'o' => Some(0),
        _ => strict_value(byte),
    }
}

/// What a parser must say for 26 bytes: the value, or the code and the
/// position. Written with multiplication, not shifts.
fn expected(
    text: &[u8],
    value_of: fn(u8) -> Option<u8>,
) -> Result<u128, (&'static str, Option<u64>)> {
    if text.len() != 26 {
        return Err(("xbase.ulid.invalid_length", None));
    }
    let mut digits = Vec::new();
    for (position, &byte) in text.iter().enumerate() {
        match value_of(byte) {
            Some(digit) => digits.push(digit),
            None => return Err(("xbase.ulid.invalid_char", Some(position as u64))),
        }
    }
    if digits[0] > 7 {
        return Err(("xbase.ulid.overflow", None));
    }
    let mut value = 0u128;
    for digit in digits {
        value = value * 32 + u128::from(digit);
    }
    Ok(value)
}

/// The text of a value, by division.
fn slow_text(mut value: u128) -> String {
    let mut out = [0u8; 26];
    for slot in out.iter_mut().rev() {
        *slot = ALPHABET[(value % 32) as usize];
        value /= 32;
    }
    String::from_utf8(out.to_vec()).unwrap()
}

fn check(result: xbase::Result<Ulid>, want: Result<u128, (&'static str, Option<u64>)>, what: &str) {
    match (result, want) {
        (Ok(id), Ok(value)) => assert_eq!(id.to_u128(), value, "{what}"),
        (Err(error), Err((code, position))) => {
            assert_eq!(error.code(), code, "{what}");
            assert_eq!(error.kind(), ErrorKind::InvalidInput, "{what}");
            assert_eq!(error.position(), position, "{what}");
        }
        (got, want) => panic!("{what}: got {got:?}, want {want:?}"),
    }
}

fn code(result: xbase::Result<Ulid>) -> &'static str {
    result.unwrap_err().code()
}

/// The spec text with one byte changed.
fn spec_with(position: usize, byte: u8) -> Vec<u8> {
    let mut text = SPEC.as_bytes().to_vec();
    text[position] = byte;
    text
}

/// Every piece of text an error can show.
fn all_text_of(error: &Error) -> String {
    let mut text = format!(
        "{error}\n{error:?}\n{}\n{}\n",
        error.report(),
        error.message()
    );
    for (key, value) in error.attrs() {
        text.push_str(&format!("{key}={value:?}\n"));
    }
    for context in error.contexts() {
        text.push_str(context);
    }
    text
}

// ---------------------------------------------------------------------
// Making ULIDs
// ---------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn new_has_the_time_of_the_clock_and_fresh_random_bits() {
    // L1
    use std::time::{SystemTime, UNIX_EPOCH};
    let clock = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
    };
    let before = clock();
    let id = Ulid::new().unwrap();
    let after = clock();
    // "A few seconds": five on each side, for a clock that is being set.
    assert!(id.unix_millis() + 5_000 >= before, "{id} is too early");
    assert!(id.unix_millis() <= after + 5_000, "{id} is too late");

    // 1 000 IDs with 80 fresh random bits each. Even if all were made
    // in one millisecond, two are equal with a chance below
    // 1000^2 / 2^81, which is about 2^-61.
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..1_000 {
        let id = Ulid::new().unwrap();
        let text = id.to_string();
        assert_eq!(text.len(), 26);
        assert!(text.bytes().all(|c| ALPHABET.contains(&c)), "{text}");
        assert!((b'0'..=b'7').contains(&text.as_bytes()[0]), "{text}");
        assert!(seen.insert(id), "{id} came twice");
    }
}

#[cfg(unix)]
#[test]
fn new_does_not_count_up() {
    // L1
    // `new` must not be the monotonic form: 64 pairs made one after the
    // other are never "the last plus 1". By chance that happens once in
    // 2^80 per pair.
    for _ in 0..64 {
        let a = Ulid::new().unwrap();
        let b = Ulid::new().unwrap();
        assert_ne!(b.to_u128(), a.to_u128().wrapping_add(1));
    }
}

#[cfg(not(unix))]
#[test]
fn without_a_random_source_generation_is_an_error() {
    assert_eq!(code(Ulid::new()), "xbase.random.unsupported");
    assert_eq!(code(Ulid::monotonic()), "xbase.random.unsupported");
    assert_eq!(
        code(UlidGenerator::new().next()),
        "xbase.random.unsupported"
    );
    assert!(Ulid::from_parts(1, 1).is_ok());
}

#[test]
fn from_parts_at_both_ends() {
    // L2
    let min = Ulid::from_parts(0, 0).unwrap();
    assert_eq!(min.to_string(), "00000000000000000000000000");
    assert_eq!(min, Ulid::MIN);
    assert_eq!(min, Ulid::default());
    let max = Ulid::from_parts(MAX_MILLIS, MAX_RANDOM).unwrap();
    assert_eq!(max.to_string(), "7ZZZZZZZZZZZZZZZZZZZZZZZZZ");
    assert_eq!(max, Ulid::MAX);
    assert_eq!(max.to_u128(), u128::MAX);
    assert_eq!(Ulid::MAX_UNIX_MILLIS, 281_474_976_710_655);
    assert_eq!(max.unix_millis(), Ulid::MAX_UNIX_MILLIS);
    assert_eq!(max.random(), MAX_RANDOM);

    // Each part alone at its limit.
    let id = Ulid::from_parts(MAX_MILLIS, 0).unwrap();
    assert_eq!(id.to_string(), "7ZZZZZZZZZ0000000000000000");
    assert_eq!((id.unix_millis(), id.random()), (MAX_MILLIS, 0));
    let id = Ulid::from_parts(0, MAX_RANDOM).unwrap();
    assert_eq!(id.to_string(), "0000000000ZZZZZZZZZZZZZZZZ");
    assert_eq!((id.unix_millis(), id.random()), (0, MAX_RANDOM));
}

#[test]
fn from_parts_refuses_parts_that_do_not_fit() {
    // L3
    let error = Ulid::from_parts(1 << 48, 0).unwrap_err();
    assert_eq!(error.code(), "xbase.clock.too_far");
    assert_eq!(error.kind(), ErrorKind::OutOfRange);
    assert_eq!(code(Ulid::from_parts(u64::MAX, 0)), "xbase.clock.too_far");

    let error = Ulid::from_parts(0, 1 << 80).unwrap_err();
    assert_eq!(error.code(), "xbase.ulid.invalid_parts");
    assert_eq!(error.kind(), ErrorKind::InvalidArgument);
    assert_eq!(
        code(Ulid::from_parts(0, u128::MAX)),
        "xbase.ulid.invalid_parts"
    );
    assert_eq!(
        code(Ulid::from_parts(MAX_MILLIS, 1 << 80)),
        "xbase.ulid.invalid_parts"
    );
}

#[test]
fn from_parts_checks_the_time_first() {
    // L23
    // Not in the catalogue: both parts are too large. The time is
    // checked first, in `from_parts` and in the generator.
    assert_eq!(
        code(Ulid::from_parts(1 << 48, 1 << 80)),
        "xbase.clock.too_far"
    );
    assert_eq!(
        code(UlidGenerator::new().next_from_parts(1 << 48, 1 << 80)),
        "xbase.clock.too_far"
    );
}

#[test]
fn the_time_vector_of_the_reference_implementation() {
    // L4
    let id = Ulid::from_parts(1_469_918_176_385, 0).unwrap();
    assert_eq!(id.to_string(), "01ARYZ6S410000000000000000");
    let id = Ulid::from_parts(1_469_918_176_385, MAX_RANDOM).unwrap();
    assert!(id.to_string().starts_with("01ARYZ6S41"));
    // The same pair, the other way, as the reference tests have it.
    let id = Ulid::parse("01ARYZ6S41TSV4RRFFQ69G5FAV").unwrap();
    assert_eq!(id.unix_millis(), 1_469_918_176_385);
}

#[test]
fn the_example_of_the_spec() {
    // L5
    let id = Ulid::parse(SPEC).unwrap();
    assert_eq!(id.unix_millis(), 1_469_922_850_259);
    assert_eq!(id.to_u128(), 0x01563E3AB5D3D6764C61EFB99302BD5B);
    assert_eq!(id.random(), 0xD676_4C61_EFB9_9302_BD5B);
    assert_eq!(id.to_string(), SPEC);
    assert_eq!(SPEC.parse::<Ulid>().unwrap(), id);
    assert_eq!(Ulid::try_from(SPEC).unwrap(), id);
    assert_eq!(Ulid::parse_bytes(SPEC.as_bytes()).unwrap(), id);
    assert_eq!(Ulid::parse_lenient(SPEC).unwrap(), id);
}

#[test]
fn the_other_vectors_of_section_8_3() {
    // L8
    assert_eq!(
        Ulid::parse("7ZZZZZZZZZZZZZZZZZZZZZZZZZ").unwrap().to_u128(),
        u128::MAX
    );
    assert_eq!(
        code(Ulid::parse("80000000000000000000000000")),
        "xbase.ulid.overflow"
    );
    // `7ZZZZZZZZZ` as the time is 2^48 - 1.
    let id = Ulid::parse("7ZZZZZZZZZ0000000000000000").unwrap();
    assert_eq!(id.unix_millis(), 281_474_976_710_655);
    // The alphabet: digit n is symbol n.
    for (n, &symbol) in ALPHABET.iter().enumerate() {
        let text = Ulid::from_u128(n as u128).to_string();
        assert_eq!(text.as_bytes()[25], symbol);
        assert!(text.starts_with("0000000000000000000000000"));
    }
}

// ---------------------------------------------------------------------
// Reading text
// ---------------------------------------------------------------------

#[test]
fn both_cases_read_and_upper_case_is_written() {
    // L6
    let id = Ulid::parse(SPEC).unwrap();
    let lower = SPEC.to_ascii_lowercase();
    assert_eq!(Ulid::parse(&lower).unwrap(), id);
    assert_eq!(Ulid::parse(&lower).unwrap().to_string(), SPEC);
    let mixed = "01arZ3ndEKtsV4RRffQ69g5fAv";
    assert_eq!(Ulid::parse(mixed).unwrap(), id);
    assert_eq!(Ulid::parse_bytes(mixed.as_bytes()).unwrap(), id);
    assert_eq!(Ulid::parse_lenient(mixed).unwrap(), id);
    assert_eq!(
        Ulid::parse("7zzzzzzzzzzzzzzzzzzzzzzzzz").unwrap(),
        Ulid::MAX
    );
    // Every case pattern of a short run of letters.
    for mask in 0u32..(1 << 10) {
        let text: String = SPEC
            .chars()
            .enumerate()
            .map(|(i, c)| {
                if i < 10 && mask & (1 << i) != 0 {
                    c.to_ascii_lowercase()
                } else {
                    c
                }
            })
            .collect();
        assert_eq!(Ulid::parse(&text).unwrap(), id, "{text}");
    }
}

#[test]
fn wrong_lengths() {
    // L7
    for len in [0usize, 1, 25, 27, 52, 1 << 20] {
        let text = "0".repeat(len);
        for result in [
            Ulid::parse(&text),
            Ulid::parse_lenient(&text),
            Ulid::parse_bytes(text.as_bytes()),
            text.parse::<Ulid>(),
            Ulid::try_from(text.as_str()),
        ] {
            let error = result.unwrap_err();
            assert_eq!(error.code(), "xbase.ulid.invalid_length", "length {len}");
            assert_eq!(error.kind(), ErrorKind::InvalidInput);
            assert_eq!(error.attr("length"), Some(&Attr::from(len)));
        }
    }
    // The spec text, cut and made longer.
    assert_eq!(code(Ulid::parse(&SPEC[..25])), "xbase.ulid.invalid_length");
    assert_eq!(
        code(Ulid::parse(&format!("{SPEC}0"))),
        "xbase.ulid.invalid_length"
    );

    // 26 bytes with a character of two bytes in them: the length is
    // right, the character is not.
    let text = format!("{}é", &SPEC[..24]);
    assert_eq!(text.len(), 26);
    let error = Ulid::parse(&text).unwrap_err();
    assert_eq!(error.code(), "xbase.ulid.invalid_char");
    assert_eq!(error.position(), Some(24));
    let text = format!("é{}", &SPEC[..24]);
    let error = Ulid::parse_lenient(&text).unwrap_err();
    assert_eq!(error.code(), "xbase.ulid.invalid_char");
    assert_eq!(error.position(), Some(0));

    // 26 characters that are more than 26 bytes.
    let text = format!("{}é", &SPEC[..25]);
    assert_eq!(text.chars().count(), 26);
    assert_eq!(text.len(), 27);
    assert_eq!(code(Ulid::parse(&text)), "xbase.ulid.invalid_length");
    let text = "０".repeat(26);
    assert_eq!(code(Ulid::parse(&text)), "xbase.ulid.invalid_length");
}

#[test]
fn a_first_character_above_7_is_an_overflow() {
    // L8
    for first in ['8', '9', 'A', 'Z', 'z', 'a'] {
        for rest in [
            "0000000000000000000000000",
            "ZZZZZZZZZZZZZZZZZZZZZZZZZ",
            &SPEC[1..],
        ] {
            let text = format!("{first}{rest}");
            let error = Ulid::parse(&text).unwrap_err();
            assert_eq!(error.code(), "xbase.ulid.overflow", "{text}");
            assert_eq!(error.kind(), ErrorKind::InvalidInput);
            assert_eq!(error.position(), None);
            assert_eq!(code(Ulid::parse_lenient(&text)), "xbase.ulid.overflow");
            assert_eq!(
                code(Ulid::parse_bytes(text.as_bytes())),
                "xbase.ulid.overflow"
            );
        }
    }
    // Every symbol from `8` to `Z`, in both cases; `0` to `7` are fine.
    for (value, &symbol) in ALPHABET.iter().enumerate() {
        for symbol in [symbol, symbol.to_ascii_lowercase()] {
            let text = spec_with(0, symbol);
            let result = Ulid::parse_bytes(&text);
            if value <= 7 {
                assert_eq!(result.unwrap().to_u128() >> 125, value as u128);
            } else {
                assert_eq!(code(result), "xbase.ulid.overflow");
            }
        }
    }
    assert_eq!(
        Ulid::parse("7ZZZZZZZZZZZZZZZZZZZZZZZZZ").unwrap(),
        Ulid::MAX
    );
    assert_eq!(
        code(Ulid::parse("80000000000000000000000000")),
        "xbase.ulid.overflow"
    );
}

#[test]
fn i_l_o_u_at_every_position() {
    // L9
    let id = Ulid::parse(SPEC).unwrap();
    for position in 0..26 {
        for letter in *b"ILOUilou" {
            let text = spec_with(position, letter);
            let text = std::str::from_utf8(&text).unwrap();

            let error = Ulid::parse(text).unwrap_err();
            assert_eq!(error.code(), "xbase.ulid.invalid_char", "{text}");
            assert_eq!(error.position(), Some(position as u64), "{text}");
            let error = Ulid::parse_bytes(text.as_bytes()).unwrap_err();
            assert_eq!(error.code(), "xbase.ulid.invalid_char", "{text}");
            assert_eq!(error.position(), Some(position as u64), "{text}");

            let digit = match letter {
                b'I' | b'i' | b'L' | b'l' => Some(1u128),
                b'O' | b'o' => Some(0),
                _ => None,
            };
            match digit {
                Some(digit) => {
                    // The value is the spec value with that one digit
                    // replaced.
                    let shift = 5 * (25 - position);
                    let want = (id.to_u128() & !(31u128 << shift)) | (digit << shift);
                    let got = Ulid::parse_lenient(text).unwrap();
                    assert_eq!(got.to_u128(), want, "{text}");
                    // Written back with the digit, not the letter.
                    let written = got.to_string();
                    assert_eq!(written.as_bytes()[position], b'0' + digit as u8);
                }
                None => {
                    let error = Ulid::parse_lenient(text).unwrap_err();
                    assert_eq!(error.code(), "xbase.ulid.invalid_char", "{text}");
                    assert_eq!(error.position(), Some(position as u64), "{text}");
                }
            }
        }
    }
}

#[test]
fn lenient_first_character_and_the_order_of_the_checks() {
    // L10
    let rest = &SPEC[1..];
    for (first, digit) in [
        ('O', 0u128),
        ('o', 0),
        ('I', 1),
        ('i', 1),
        ('L', 1),
        ('l', 1),
    ] {
        let text = format!("{first}{rest}");
        let id = Ulid::parse_lenient(&text).unwrap();
        assert_eq!(id.to_u128() >> 125, digit);
        assert_eq!(id.to_string(), format!("{digit}{rest}"));
        assert_eq!(code(Ulid::parse(&text)), "xbase.ulid.invalid_char");
    }

    // A first character that overflows, and a bad character later: the
    // bad character is reported, at its place.
    for position in 1..26 {
        for bad in [b'!', b'U', b' ', 0xFF] {
            let mut text = spec_with(position, bad);
            text[0] = b'8';
            let error = Ulid::parse_bytes(&text).unwrap_err();
            assert_eq!(error.code(), "xbase.ulid.invalid_char");
            assert_eq!(error.position(), Some(position as u64));
        }
    }
    let error = Ulid::parse("8ZZ!ZZZZZZZZZZZZZZZZZZZZZZ").unwrap_err();
    assert_eq!(error.code(), "xbase.ulid.invalid_char");
    assert_eq!(error.position(), Some(3));
    assert_eq!(
        code(Ulid::parse("8ZZZZZZZZZZZZZZZZZZZZZZZZZ")),
        "xbase.ulid.overflow"
    );
    // In the strict form `I` is a bad character, so it wins over the
    // overflow; in the lenient form it reads as 1 and the overflow shows.
    let text = "8IZZZZZZZZZZZZZZZZZZZZZZZZ";
    assert_eq!(Ulid::parse(text).unwrap_err().position(), Some(1));
    assert_eq!(code(Ulid::parse_lenient(text)), "xbase.ulid.overflow");
    // Two bad characters: the lowest position.
    let error = Ulid::parse("01AR!3NDEK-SV4RRFFQ69G5FAV").unwrap_err();
    assert_eq!(error.position(), Some(4));
    // The length is checked before anything else.
    assert_eq!(
        code(Ulid::parse("8ZZ!ZZZZZZZZZZZZZZZZZZZZZZZ")),
        "xbase.ulid.invalid_length"
    );
}

#[test]
fn bytes_that_are_never_symbols() {
    // L11
    let bad = [
        b'-', b' ', b'=', 0x00, 0x80, 0xC3, 0xFF, b'\t', b'\n', b'\r', b'_', b'.', b'/', b'+',
        b':', b'@', b'[', b'`', b'{', 0x7F,
    ];
    for position in 0..26 {
        for byte in bad {
            let text = spec_with(position, byte);
            let error = Ulid::parse_bytes(&text).unwrap_err();
            assert_eq!(error.code(), "xbase.ulid.invalid_char", "byte {byte:#04x}");
            assert_eq!(error.kind(), ErrorKind::InvalidInput);
            assert_eq!(error.position(), Some(position as u64));
            if let Ok(text) = std::str::from_utf8(&text) {
                assert_eq!(code(Ulid::parse(text)), "xbase.ulid.invalid_char");
                assert_eq!(code(Ulid::parse_lenient(text)), "xbase.ulid.invalid_char");
            }
        }
    }
    // The forms other tools write are not read: hyphens, braces, white
    // space around the text.
    for text in [
        "01ARZ3NDEK-TSV4RRFFQ69G5FA",
        " 1ARZ3NDEKTSV4RRFFQ69G5FAV",
        "01ARZ3NDEKTSV4RRFFQ69G5FA ",
        "01ARZ3NDEKTSV4RRFFQ69G5FA\n",
        "01ARZ3NDEKTSV4RRFFQ69G5F==",
    ] {
        assert_eq!(text.len(), 26);
        assert_eq!(
            code(Ulid::parse(text)),
            "xbase.ulid.invalid_char",
            "{text:?}"
        );
        assert_eq!(code(Ulid::parse_lenient(text)), "xbase.ulid.invalid_char");
    }
}

#[test]
fn every_byte_at_every_position_against_the_tables() {
    // L12
    for position in 0..26 {
        for byte in 0..=255u8 {
            let text = spec_with(position, byte);
            let what = format!("byte {byte:#04x} at {position}");
            check(
                Ulid::parse_bytes(&text),
                expected(&text, strict_value),
                &what,
            );
            if let Ok(text) = std::str::from_utf8(&text) {
                check(
                    Ulid::parse(text),
                    expected(text.as_bytes(), strict_value),
                    &what,
                );
                check(text.parse(), expected(text.as_bytes(), strict_value), &what);
                check(
                    Ulid::parse_lenient(text),
                    expected(text.as_bytes(), lenient_value),
                    &what,
                );
            }
        }
    }
}

#[test]
fn all_32_symbols_in_both_cases_strict_and_lenient() {
    // L12
    // The plain table: symbol, value. Written out, not computed.
    let table: [(char, u128); 32] = [
        ('0', 0),
        ('1', 1),
        ('2', 2),
        ('3', 3),
        ('4', 4),
        ('5', 5),
        ('6', 6),
        ('7', 7),
        ('8', 8),
        ('9', 9),
        ('A', 10),
        ('B', 11),
        ('C', 12),
        ('D', 13),
        ('E', 14),
        ('F', 15),
        ('G', 16),
        ('H', 17),
        ('J', 18),
        ('K', 19),
        ('M', 20),
        ('N', 21),
        ('P', 22),
        ('Q', 23),
        ('R', 24),
        ('S', 25),
        ('T', 26),
        ('V', 27),
        ('W', 28),
        ('X', 29),
        ('Y', 30),
        ('Z', 31),
    ];
    for (symbol, value) in table {
        for symbol in [symbol, symbol.to_ascii_lowercase()] {
            // At the last place the symbol is the low five bits; at
            // place 1 it is bits 120 to 124.
            let last = format!("0000000000000000000000000{symbol}");
            let second = format!("0{symbol}000000000000000000000000");
            for (text, want) in [(last, value), (second, value << 120)] {
                assert_eq!(Ulid::parse(&text).unwrap().to_u128(), want, "{text}");
                assert_eq!(
                    Ulid::parse_lenient(&text).unwrap().to_u128(),
                    want,
                    "{text}"
                );
                assert_eq!(Ulid::parse_bytes(text.as_bytes()).unwrap().to_u128(), want);
            }
        }
        // And written: always the upper-case symbol.
        let text = Ulid::from_u128(value).to_string();
        assert_eq!(text.chars().last(), Some(symbol));
    }
    // The six extra spellings of the lenient form, and the two it
    // still refuses.
    for (letter, want) in [
        ('I', 1u128),
        ('i', 1),
        ('L', 1),
        ('l', 1),
        ('O', 0),
        ('o', 0),
    ] {
        let text = format!("0000000000000000000000000{letter}");
        assert_eq!(Ulid::parse_lenient(&text).unwrap().to_u128(), want);
        assert_eq!(code(Ulid::parse(&text)), "xbase.ulid.invalid_char");
    }
    for letter in ['U', 'u'] {
        let text = format!("0000000000000000000000000{letter}");
        assert_eq!(code(Ulid::parse_lenient(&text)), "xbase.ulid.invalid_char");
        assert_eq!(code(Ulid::parse(&text)), "xbase.ulid.invalid_char");
    }
}

// ---------------------------------------------------------------------
// The monotonic generator, with injected clocks and random values
// ---------------------------------------------------------------------

#[test]
fn same_millisecond_adds_exactly_one() {
    // L13
    let mut ids = UlidGenerator::new();
    let first = ids.next_from_parts(1_469_922_850_259, 1_000).unwrap();
    assert_eq!(first, Ulid::from_parts(1_469_922_850_259, 1_000).unwrap());
    let mut last = first;
    let mut rng = common::Rng::new(common::DEFAULT_SEED);
    for _ in 0..10_000 {
        // The random value that is handed in does not matter here.
        let injected = rng.next_u128() & MAX_RANDOM;
        let id = ids.next_from_parts(1_469_922_850_259, injected).unwrap();
        assert_eq!(id.to_u128(), last.to_u128() + 1);
        assert_eq!(id.unix_millis(), 1_469_922_850_259);
        last = id;
    }
    assert_eq!(last.random(), 11_000);
}

#[test]
fn the_monotonic_example_of_the_spec() {
    // L13
    // The spec, section "Monotonicity": RY, RZ, S0, S1.
    let texts = [
        "01BX5ZZKBKACTAV9WEVGEMMVRY",
        "01BX5ZZKBKACTAV9WEVGEMMVRZ",
        "01BX5ZZKBKACTAV9WEVGEMMVS0",
        "01BX5ZZKBKACTAV9WEVGEMMVS1",
    ];
    let first = Ulid::parse(texts[0]).unwrap();
    assert_eq!(first.unix_millis(), 1_508_808_576_371);
    let mut ids = UlidGenerator::new();
    let mut got = vec![
        ids.next_from_parts(first.unix_millis(), first.random())
            .unwrap(),
    ];
    for _ in 1..texts.len() {
        got.push(ids.next_from_parts(first.unix_millis(), 0).unwrap());
    }
    let got: Vec<String> = got.iter().map(Ulid::to_string).collect();
    assert_eq!(got, texts);

    // The pair the catalogue names.
    let a = Ulid::parse("01BX5ZZKBKACTAV9WEVGEMMVRZ").unwrap();
    let mut ids = UlidGenerator::new();
    assert_eq!(ids.next_from_parts(a.unix_millis(), a.random()).unwrap(), a);
    let b = ids.next_from_parts(a.unix_millis(), 12_345).unwrap();
    assert_eq!(b.to_string(), "01BX5ZZKBKACTAV9WEVGEMMVS0");
    assert_eq!(b.to_u128(), a.to_u128() + 1);

    // The end of the same example: ...ZZZX, ...ZZZY, ...ZZZZ, an error.
    let x = Ulid::parse("01BX5ZZKBKZZZZZZZZZZZZZZZX").unwrap();
    let mut ids = UlidGenerator::new();
    ids.next_from_parts(x.unix_millis(), x.random()).unwrap();
    let y = ids.next_from_parts(x.unix_millis(), 0).unwrap();
    let z = ids.next_from_parts(x.unix_millis(), 0).unwrap();
    assert_eq!(y.to_string(), "01BX5ZZKBKZZZZZZZZZZZZZZZY");
    assert_eq!(z.to_string(), "01BX5ZZKBKZZZZZZZZZZZZZZZZ");
    assert_eq!(
        code(ids.next_from_parts(x.unix_millis(), 0)),
        "xbase.ulid.exhausted"
    );
}

#[test]
fn a_clock_that_steps_back_keeps_the_last_time() {
    // L14
    // "Back" has a bound of 10 seconds (finding S4 of the security
    // review); the next test is about a clock that is further behind.
    let mut ids = UlidGenerator::new();
    let first = ids.next_from_parts(1_000_000, 77).unwrap();
    let mut last = first;
    for earlier in [999_999u64, 995_000, 990_001, 990_000, 999_999, 1_000_000] {
        let id = ids.next_from_parts(earlier, 5).unwrap();
        assert_eq!(id.unix_millis(), 1_000_000, "time {earlier}");
        assert_eq!(id.to_u128(), last.to_u128() + 1);
        assert!(id > last);
        last = id;
    }
    assert_eq!(last.random(), 77 + 6);
    // At the largest time: a step back of exactly 10 seconds.
    let mut ids = UlidGenerator::new();
    ids.next_from_parts(MAX_MILLIS, 0).unwrap();
    let id = ids.next_from_parts(MAX_MILLIS - 10_000, 9).unwrap();
    assert_eq!((id.unix_millis(), id.random()), (MAX_MILLIS, 1));
}

#[test]
fn a_clock_that_was_wrong_and_is_set_right_starts_the_generator_again() {
    // L32 (a new item; see docs/plan/catalogue-additions.md)
    // Finding S4 of the security review: one reading of the clock far
    // ahead made every later ULID of the program "the one before plus
    // 1", with no fresh random bit, until the real clock had passed it.
    // A time more than 10 seconds below the largest time given is now
    // taken as a corrected clock.
    let year = 31_536_000_000u64;
    let now = 1_800_000_000_000u64;
    let mut ids = UlidGenerator::new();
    let a = ids.next_from_parts(now, 100).unwrap();
    // One wrong reading, a year ahead.
    let wrong = ids.next_from_parts(now + year, 200).unwrap();
    assert_eq!(wrong, Ulid::from_parts(now + year, 200).unwrap());
    assert!(wrong > a);
    // The clock is right again: the time of the clock and the random
    // value of the call, not "the last ULID plus 1".
    let b = ids.next_from_parts(now + 1, 300).unwrap();
    assert_eq!(b, Ulid::from_parts(now + 1, 300).unwrap());
    assert_ne!(b.to_u128(), wrong.to_u128() + 1);
    // This is the one place where the order does not hold.
    assert!(b < wrong);
    // And from there everything is as before: the same millisecond
    // counts up, a small step back keeps the time, a later time is new.
    let c = ids.next_from_parts(now + 1, 0).unwrap();
    assert_eq!(c.to_u128(), b.to_u128() + 1);
    let d = ids.next_from_parts(now - 9_999, 0).unwrap();
    assert_eq!(d.to_u128(), c.to_u128() + 1);
    let e = ids.next_from_parts(now + 2, 7).unwrap();
    assert_eq!(e, Ulid::from_parts(now + 2, 7).unwrap());
    assert!(a < b && b < c && c < d && d < e);

    // The border, to the millisecond: 10 000 behind keeps the time,
    // 10 001 behind starts again.
    for (behind, again) in [
        (9_999u64, false),
        (10_000, false),
        (10_001, true),
        (10_002, true),
    ] {
        let mut ids = UlidGenerator::new();
        let first = ids.next_from_parts(1_000_000, 77).unwrap();
        let id = ids.next_from_parts(1_000_000 - behind, 5).unwrap();
        if again {
            assert_eq!(id, Ulid::from_parts(1_000_000 - behind, 5).unwrap());
            assert!(id < first);
        } else {
            assert_eq!(id.to_u128(), first.to_u128() + 1, "{behind}");
        }
    }
    // The bound is measured from the largest time given, and a time
    // that starts the generator again becomes that largest time.
    let mut ids = UlidGenerator::new();
    ids.next_from_parts(1_000_000, 1).unwrap();
    ids.next_from_parts(500_000, 2).unwrap();
    let id = ids.next_from_parts(495_000, 3).unwrap();
    assert_eq!(id, Ulid::from_parts(500_000, 3).unwrap());
    let id = ids.next_from_parts(489_999, 4).unwrap();
    assert_eq!(id, Ulid::from_parts(489_999, 4).unwrap());

    // A full state is no longer full for ever (also L26): a corrected
    // clock starts again.
    let mut ids = UlidGenerator::new();
    ids.next_from_parts(MAX_MILLIS, MAX_RANDOM).unwrap();
    assert_eq!(
        code(ids.next_from_parts(MAX_MILLIS - 10_000, 0)),
        "xbase.ulid.exhausted"
    );
    let id = ids.next_from_parts(now, 9).unwrap();
    assert_eq!(id, Ulid::from_parts(now, 9).unwrap());
    // A random value that does not fit is refused before anything else,
    // and leaves the state alone.
    let mut ids = UlidGenerator::new();
    ids.next_from_parts(now + year, 1).unwrap();
    assert_eq!(
        code(ids.next_from_parts(now, 1 << 80)),
        "xbase.ulid.invalid_parts"
    );
    let id = ids.next_from_parts(now + year, 0).unwrap();
    assert_eq!(id, Ulid::from_parts(now + year, 2).unwrap());

    // The real calls: a state whose clock once read the largest time
    // there is cannot be told from outside, so this only checks that
    // real IDs carry a time near the real clock, which a stuck state
    // would not.
    #[cfg(unix)]
    {
        let a = Ulid::monotonic().unwrap();
        let fresh = Ulid::new().unwrap();
        assert!(a.unix_millis().abs_diff(fresh.unix_millis()) < 60_000);
    }
}

#[test]
fn a_clock_that_moves_on_takes_the_new_time_and_the_given_random() {
    // L15
    let mut ids = UlidGenerator::new();
    let mut last = ids.next_from_parts(0, MAX_RANDOM - 3).unwrap();
    assert_eq!(last, Ulid::from_parts(0, MAX_RANDOM - 3).unwrap());
    for (millis, random) in [
        (1u64, 500u128),
        (2, 0),
        (3, MAX_RANDOM),
        (1_469_922_850_259, 1),
        (MAX_MILLIS - 1, 0),
        (MAX_MILLIS, MAX_RANDOM),
    ] {
        let id = ids.next_from_parts(millis, random).unwrap();
        assert_eq!(id, Ulid::from_parts(millis, random).unwrap());
        assert_eq!((id.unix_millis(), id.random()), (millis, random));
        assert!(id > last);
        last = id;
    }
    // A lower random value in a later millisecond is still above.
    let mut ids = UlidGenerator::new();
    let a = ids.next_from_parts(10, MAX_RANDOM).unwrap();
    let b = ids.next_from_parts(11, 0).unwrap();
    assert!(b > a);
    assert_eq!(b.random(), 0);
}

#[test]
fn full_random_bits_are_an_error_and_the_state_stays() {
    // L16
    let mut ids = UlidGenerator::new();
    let top = ids.next_from_parts(10_000, MAX_RANDOM).unwrap();
    assert_eq!(top.random(), MAX_RANDOM);
    // The same millisecond, and earlier ones (up to 10 seconds earlier;
    // a clock further behind is another matter, see L32), again and
    // again.
    for _ in 0..3 {
        for millis in [10_000u64, 9_999, 0] {
            let error = ids.next_from_parts(millis, 5).unwrap_err();
            assert_eq!(error.code(), "xbase.ulid.exhausted");
            assert_eq!(error.kind(), ErrorKind::Exhausted);
        }
    }
    // Once the clock has passed the stored time the next call works,
    // with the new time and the given value: the state was not moved by
    // the failures.
    let id = ids.next_from_parts(10_001, 5).unwrap();
    assert_eq!(id, Ulid::from_parts(10_001, 5).unwrap());
    assert!(id > top);
    let id = ids.next_from_parts(10_001, 0).unwrap();
    assert_eq!(id, Ulid::from_parts(10_001, 6).unwrap());

    // Reached by counting up, not only by a given value.
    let mut ids = UlidGenerator::new();
    ids.next_from_parts(50, MAX_RANDOM - 2).unwrap();
    assert_eq!(ids.next_from_parts(50, 0).unwrap().random(), MAX_RANDOM - 1);
    assert_eq!(ids.next_from_parts(50, 0).unwrap().random(), MAX_RANDOM);
    assert_eq!(code(ids.next_from_parts(50, 0)), "xbase.ulid.exhausted");
    assert_eq!(code(ids.next_from_parts(49, 0)), "xbase.ulid.exhausted");
    // Had the failed calls moved the state, this would not be the last
    // value plus nothing: a new millisecond starts from the given value.
    assert_eq!(
        ids.next_from_parts(51, 0).unwrap(),
        Ulid::from_parts(51, 0).unwrap()
    );

    // At the largest time there is no later millisecond: it stays full.
    let mut ids = UlidGenerator::new();
    assert_eq!(
        ids.next_from_parts(MAX_MILLIS, MAX_RANDOM).unwrap(),
        Ulid::MAX
    );
    assert_eq!(
        code(ids.next_from_parts(MAX_MILLIS, 0)),
        "xbase.ulid.exhausted"
    );
    assert_eq!(code(ids.next_from_parts(1 << 48, 0)), "xbase.clock.too_far");
}

#[test]
fn a_generator_at_the_largest_time_and_random_value() {
    // L33 (a new item; see docs/plan/catalogue-additions.md. The
    // edge-case audit proposed it as "L26", a number the wave 2 fix
    // round had already used.)
    // `next_from_parts(2^48 - 1, 2^80 - 1)` gives `Ulid::MAX`. After it
    // every call with a time up to 10 seconds below is `exhausted` and
    // leaves the state as it was. (The audit found "for any later
    // time, for ever"; finding S4 of the security review changed that:
    // a time more than 10 seconds below is a corrected clock and starts
    // the generator again.)
    let mut ids = UlidGenerator::new();
    assert_eq!(
        ids.next_from_parts(MAX_MILLIS, MAX_RANDOM).unwrap(),
        Ulid::MAX
    );
    let state = format!("{ids:?}");
    for _ in 0..3 {
        for time in [
            MAX_MILLIS,
            MAX_MILLIS - 1,
            MAX_MILLIS - 9_999,
            MAX_MILLIS - 10_000,
        ] {
            for random in [0u128, 1, 77, MAX_RANDOM] {
                let error = ids.next_from_parts(time, random).unwrap_err();
                assert_eq!(error.code(), "xbase.ulid.exhausted");
                assert_eq!(error.kind(), ErrorKind::Exhausted);
                assert_eq!(format!("{ids:?}"), state);
            }
        }
        // The argument checks still come first.
        assert_eq!(code(ids.next_from_parts(1 << 48, 0)), "xbase.clock.too_far");
        assert_eq!(
            code(ids.next_from_parts(MAX_MILLIS, 1 << 80)),
            "xbase.ulid.invalid_parts"
        );
        assert_eq!(format!("{ids:?}"), state);
    }
    // More than 10 seconds below: the generator starts again.
    let id = ids.next_from_parts(MAX_MILLIS - 10_001, 5).unwrap();
    assert_eq!(id, Ulid::from_parts(MAX_MILLIS - 10_001, 5).unwrap());
    let id = ids.next_from_parts(MAX_MILLIS - 10_001, 0).unwrap();
    assert_eq!(id.random(), 6);
}

#[test]
fn the_carry_runs_through_the_80_bits_and_stops_there() {
    // L17
    let millis = 0x0123_4567_89AB_u64;
    // A run of ones of every length from the low end: plus 1 clears the
    // run and sets the bit above it.
    for ones in 1..80u32 {
        let random = (1u128 << ones) - 1;
        let mut ids = UlidGenerator::new();
        ids.next_from_parts(millis, random).unwrap();
        let id = ids.next_from_parts(millis, 0).unwrap();
        assert_eq!(id.random(), 1u128 << ones, "{ones} ones");
        assert_eq!(id.unix_millis(), millis, "{ones} ones");
    }
    // The case the catalogue names: the low 16 bits set.
    let mut ids = UlidGenerator::new();
    ids.next_from_parts(millis, 0xABCD_0000_0000_0000_FFFF)
        .unwrap();
    let id = ids.next_from_parts(millis, 0).unwrap();
    assert_eq!(id.random(), 0xABCD_0000_0000_0001_0000);
    assert_eq!(id.unix_millis(), millis);
    // A carry across the 64-bit border inside the random part.
    let mut ids = UlidGenerator::new();
    ids.next_from_parts(millis, 0x0001_FFFF_FFFF_FFFF_FFFF)
        .unwrap();
    let id = ids.next_from_parts(millis, 0).unwrap();
    assert_eq!(id.random(), 0x0002_0000_0000_0000_0000);
    // 79 ones: the carry reaches the top bit of the random part.
    let mut ids = UlidGenerator::new();
    ids.next_from_parts(millis, MAX_RANDOM >> 1).unwrap();
    let id = ids.next_from_parts(millis, 0).unwrap();
    assert_eq!(id.random(), 1u128 << 79);
    assert_eq!(id.unix_millis(), millis);
    // 80 ones: no carry into the time, with an even and an odd time.
    for millis in [millis, millis + 1, 0, MAX_MILLIS] {
        let mut ids = UlidGenerator::new();
        ids.next_from_parts(millis, MAX_RANDOM).unwrap();
        assert_eq!(code(ids.next_from_parts(millis, 0)), "xbase.ulid.exhausted");
    }
}

#[test]
fn times_at_the_limits() {
    // L19
    // Time 0, 2^48 - 1 and 2^48 through the generator.
    let mut ids = UlidGenerator::new();
    assert_eq!(ids.next_from_parts(0, 0).unwrap(), Ulid::MIN);
    assert_eq!(ids.next_from_parts(0, 0).unwrap().to_u128(), 1);
    let id = ids.next_from_parts(MAX_MILLIS, 3).unwrap();
    assert_eq!((id.unix_millis(), id.random()), (MAX_MILLIS, 3));
    for millis in [1u64 << 48, (1 << 48) + 1, u64::MAX] {
        let error = ids.next_from_parts(millis, 0).unwrap_err();
        assert_eq!(error.code(), "xbase.clock.too_far");
        assert_eq!(error.kind(), ErrorKind::OutOfRange);
        assert_eq!(code(Ulid::from_parts(millis, 0)), "xbase.clock.too_far");
    }
    // The refused times did not touch the state.
    let id = ids.next_from_parts(MAX_MILLIS, 0).unwrap();
    assert_eq!((id.unix_millis(), id.random()), (MAX_MILLIS, 4));

    // A system clock before 1970 cannot be set from here. That error
    // (`xbase.clock.before_epoch`) and the upper limit of the clock
    // reader are unit tests in `src/util/clock.rs`; that `new`, `next`
    // and `monotonic` hand the clock error on is in
    // `src/ulid/monotonic.rs`. What can be seen from outside: with a
    // sane clock the three succeed and carry a time after 2020.
    #[cfg(unix)]
    for id in [
        Ulid::new().unwrap(),
        Ulid::monotonic().unwrap(),
        UlidGenerator::new().next().unwrap(),
    ] {
        assert!(id.unix_millis() > 1_577_836_800_000);
        assert!(id.unix_millis() <= MAX_MILLIS);
    }
}

#[test]
fn argument_errors_of_the_generator_leave_the_state_alone() {
    // L24
    // Not in the catalogue: a random value of 2^80 or more given to the
    // generator. It is refused also when it would not be used (same
    // millisecond), and before the "full" check.
    let mut ids = UlidGenerator::new();
    assert_eq!(
        code(ids.next_from_parts(5, 1 << 80)),
        "xbase.ulid.invalid_parts"
    );
    // Still a fresh generator: the first value is taken as given.
    assert_eq!(
        ids.next_from_parts(5, 9).unwrap(),
        Ulid::from_parts(5, 9).unwrap()
    );
    for (millis, random) in [(5u64, 1u128 << 80), (4, u128::MAX), (6, 1 << 80)] {
        let error = ids.next_from_parts(millis, random).unwrap_err();
        assert_eq!(error.code(), "xbase.ulid.invalid_parts");
        assert_eq!(error.kind(), ErrorKind::InvalidArgument);
    }
    assert_eq!(
        ids.next_from_parts(5, 0).unwrap(),
        Ulid::from_parts(5, 10).unwrap()
    );

    let mut full = UlidGenerator::new();
    full.next_from_parts(5, MAX_RANDOM).unwrap();
    assert_eq!(
        code(full.next_from_parts(5, 1 << 80)),
        "xbase.ulid.invalid_parts"
    );
    assert_eq!(code(full.next_from_parts(5, 0)), "xbase.ulid.exhausted");
}

#[cfg(unix)]
#[test]
fn the_generator_with_the_real_clock_goes_up() {
    // L13
    let mut ids = UlidGenerator::default();
    let mut last = ids.next().unwrap();
    let mut plus_one = 0;
    for _ in 0..20_000 {
        let id = ids.next().unwrap();
        assert!(id > last);
        assert!(id.unix_millis() >= last.unix_millis());
        if id.unix_millis() == last.unix_millis() {
            assert_eq!(id.to_u128(), last.to_u128() + 1);
            plus_one += 1;
        }
        last = id;
    }
    // 20 000 calls take far less than 20 000 milliseconds.
    assert!(plus_one > 0);
    // Two generators do not share a state.
    let mut other = UlidGenerator::new();
    assert_ne!(other.next().unwrap(), ids.next().unwrap());
}

#[cfg(unix)]
#[test]
fn monotonic_from_8_threads() {
    // L18
    const THREADS: usize = 8;
    const PER_THREAD: usize = 5_000;
    let handles: Vec<_> = (0..THREADS)
        .map(|_| {
            std::thread::spawn(|| {
                let mut ids = Vec::with_capacity(PER_THREAD);
                for _ in 0..PER_THREAD {
                    ids.push(Ulid::monotonic().unwrap());
                }
                ids
            })
        })
        .collect();
    let mut all = Vec::new();
    for handle in handles {
        let ids = handle.join().unwrap();
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
        all.extend(ids);
    }
    assert_eq!(all.len(), THREADS * PER_THREAD);
    all.sort();
    assert!(
        all.windows(2).all(|pair| pair[0] < pair[1]),
        "an ID came twice"
    );
}

#[cfg(unix)]
#[test]
fn monotonic_is_in_order_across_threads() {
    // L18
    // The order across threads: each call is made while the thread
    // holds a lock of this test, so the order of the calls is known.
    // Every ID must be above the one made just before it, whichever
    // thread made that one.
    use std::sync::{Arc, Mutex};
    let log = Arc::new(Mutex::new(Vec::new()));
    let handles: Vec<_> = (0..8)
        .map(|thread| {
            let log = Arc::clone(&log);
            std::thread::spawn(move || {
                for _ in 0..2_000 {
                    let mut log = log.lock().unwrap();
                    let id = Ulid::monotonic().unwrap();
                    log.push((thread, id));
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    let log = log.lock().unwrap();
    assert_eq!(log.len(), 16_000);
    assert!(log.windows(2).all(|pair| pair[0].1 < pair[1].1));
    let threads_seen: std::collections::BTreeSet<_> = log.iter().map(|entry| entry.0).collect();
    assert_eq!(threads_seen.len(), 8);
    // The text is in the same order.
    let texts: Vec<String> = log.iter().map(|entry| entry.1.to_string()).collect();
    assert!(texts.windows(2).all(|pair| pair[0] < pair[1]));
}

#[cfg(unix)]
#[test]
fn a_call_that_began_after_another_returned_gives_the_larger_id() {
    // L18
    // Wave 2 review, missing test 4. The calls run freely here, with no
    // lock of the test around them. A shared counter is read before and
    // after each call: if call A got its "after" number before call B
    // got its "before" number, A had returned before B began, and B's
    // ID must be the larger one.
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    let ticket = Arc::new(AtomicU64::new(0));
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let ticket = Arc::clone(&ticket);
            std::thread::spawn(move || {
                (0..4_000)
                    .map(|_| {
                        let before = ticket.fetch_add(1, Ordering::SeqCst);
                        let id = Ulid::monotonic().unwrap();
                        let after = ticket.fetch_add(1, Ordering::SeqCst);
                        (id, before, after)
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let mut calls: Vec<(Ulid, u64, u64)> = handles
        .into_iter()
        .flat_map(|handle| handle.join().unwrap())
        .collect();
    assert_eq!(calls.len(), 32_000);
    calls.sort();
    assert!(calls.windows(2).all(|pair| pair[0].0 < pair[1].0));
    // In the order of the IDs, from the largest down: no larger ID may
    // come from a call that had returned before this call began.
    let mut earliest_return_above = u64::MAX;
    let mut with_a_call_before = 0u32;
    for &(id, before, after) in calls.iter().rev() {
        assert!(
            earliest_return_above > before,
            "{id} was made after a call that returned a larger ID"
        );
        earliest_return_above = earliest_return_above.min(after);
    }
    // The check had something to check: nearly every call began after
    // some other call had returned.
    let mut earliest_return = u64::MAX;
    for &(_, before, after) in &calls {
        if earliest_return < before {
            with_a_call_before += 1;
        }
        earliest_return = earliest_return.min(after);
    }
    assert!(with_a_call_before > 31_000, "{with_a_call_before}");
}

// ---------------------------------------------------------------------
// Order, bytes, conversions, printing
// ---------------------------------------------------------------------

#[test]
fn order_bytes_and_the_way_through_uuid() {
    // L20
    let ids = [
        Ulid::MIN,
        Ulid::from_u128(1),
        Ulid::from_parts(0, MAX_RANDOM).unwrap(),
        Ulid::from_parts(1, 0).unwrap(),
        Ulid::parse(SPEC).unwrap(),
        Ulid::from_parts(MAX_MILLIS, 0).unwrap(),
        Ulid::MAX,
    ];
    for pair in ids.windows(2) {
        assert!(pair[0] < pair[1]);
        assert!(pair[0].to_u128() < pair[1].to_u128());
        assert!(pair[0].to_bytes() < pair[1].to_bytes());
        assert!(pair[0].to_string() < pair[1].to_string());
    }

    // Big-endian: the first byte is the top of the time.
    let id = Ulid::parse(SPEC).unwrap();
    let bytes = id.to_bytes();
    assert_eq!(
        bytes,
        [
            0x01, 0x56, 0x3E, 0x3A, 0xB5, 0xD3, 0xD6, 0x76, 0x4C, 0x61, 0xEF, 0xB9, 0x93, 0x02,
            0xBD, 0x5B
        ]
    );
    assert_eq!(bytes, id.to_u128().to_be_bytes());
    assert_eq!(Ulid::from_bytes(bytes), id);
    assert_eq!(Ulid::from(bytes), id);
    assert_eq!(<[u8; 16]>::from(id), bytes);
    assert_eq!(Ulid::from(id.to_u128()), id);
    assert_eq!(u128::from(id), id.to_u128());
    assert_eq!(Ulid::from_u128(id.to_u128()), id);
    assert_eq!(Ulid::from_parts(1, 0).unwrap().to_bytes()[5], 1);

    // The same 128 bits as a UUID, and back.
    for id in ids {
        let uuid = Uuid::from(id);
        assert_eq!(uuid.to_u128(), id.to_u128());
        assert_eq!(uuid.to_bytes(), id.to_bytes());
        assert_eq!(Ulid::from(uuid), id);
        let back: Ulid = Uuid::from(id).into();
        assert_eq!(back, id);
    }
    assert_eq!(Ulid::from(Uuid::NIL), Ulid::MIN);
    assert_eq!(Ulid::from(Uuid::MAX), Ulid::MAX);
    assert_eq!(Uuid::from(Ulid::MAX), Uuid::MAX);
}

#[test]
fn hash_and_eq_follow_the_value() {
    // L20
    use std::collections::HashSet;
    let a = Ulid::parse(SPEC).unwrap();
    let b = Ulid::parse(&SPEC.to_ascii_lowercase()).unwrap();
    let mut set = HashSet::new();
    assert!(set.insert(a));
    assert!(!set.insert(b));
    assert!(set.insert(Ulid::from_u128(a.to_u128() + 1)));
    let copy = a;
    assert_eq!(copy, a);
}

#[test]
fn encode_into_display_and_debug_agree() {
    // L21
    let mut rng = common::Rng::new(common::DEFAULT_SEED);
    let mut ids = vec![Ulid::MIN, Ulid::MAX, Ulid::parse(SPEC).unwrap()];
    for _ in 0..1_000 {
        ids.push(Ulid::from_u128(rng.next_u128()));
    }
    for id in ids {
        // A buffer full of other bytes: every one of the 26 is written.
        let mut buf = [0xAAu8; 26];
        let text = id.encode_into(&mut buf).to_string();
        assert_eq!(text, slow_text(id.to_u128()));
        assert_eq!(buf.as_slice(), text.as_bytes());
        assert_eq!(id.to_string(), text);
        assert_eq!(format!("{id}"), text);
        assert_eq!(format!("{id:?}"), format!("Ulid({text})"));
        assert_eq!(format!("{id:#?}"), format!("Ulid({text})"));
        assert!(text.bytes().all(|c| ALPHABET.contains(&c)));
    }
    assert_eq!(
        format!("{:?}", Ulid::parse(SPEC).unwrap()),
        "Ulid(01ARZ3NDEKTSV4RRFFQ69G5FAV)"
    );
    assert_eq!(
        format!("{:?}", Some(Ulid::MIN)),
        "Some(Ulid(00000000000000000000000000))"
    );
    assert!(format!("{:?}", UlidGenerator::new()).starts_with("UlidGenerator"));
}

#[test]
fn display_honours_width_fill_and_precision() {
    // L25
    // Not in the catalogue: format flags. `Display` pads as `str` does.
    let id = Ulid::parse(SPEC).unwrap();
    assert_eq!(format!("{id:30}"), format!("{SPEC}    "));
    assert_eq!(format!("{id:>30}"), format!("    {SPEC}"));
    assert_eq!(format!("{id:*^30}"), format!("**{SPEC}**"));
    assert_eq!(format!("{id:5}"), SPEC);
    assert_eq!(format!("{id:.10}"), "01ARZ3NDEK");
    assert_eq!(format!("{id:<12.10}|"), "01ARZ3NDEK  |");
}

#[test]
fn display_flags_are_those_of_a_str() {
    // L31
    // Not in the catalogue (wave 2 review, missing test 7): a precision
    // and the flags `+`, `0` and `#`, alone and together, give exactly
    // what the same format gives for the text as a `str`. The UUID test
    // U51 uses the same formats.
    for id in [
        Ulid::parse(SPEC).unwrap(),
        Ulid::MIN,
        Ulid::MAX,
        Ulid::from_parts(1, 1).unwrap(),
        Ulid::from_u128(u128::MAX / 3),
    ] {
        let text = id.to_string();
        let text = text.as_str();
        assert_eq!(format!("{id:+}"), format!("{text:+}"));
        assert_eq!(format!("{id:#}"), format!("{text:#}"));
        assert_eq!(format!("{id:030}"), format!("{text:030}"));
        assert_eq!(format!("{id:+030}"), format!("{text:+030}"));
        assert_eq!(format!("{id:+#030.7}"), format!("{text:+#030.7}"));
        assert_eq!(format!("{id:.0}"), format!("{text:.0}"));
        assert_eq!(format!("{id:.65535}"), format!("{text:.65535}"));
        assert_eq!(format!("{id:<30.3}|"), format!("{text:<30.3}|"));
        assert_eq!(format!("{id:^+30.50}|"), format!("{text:^+30.50}|"));
        assert_eq!(format!("{id:>#012.4}|"), format!("{text:>#012.4}|"));
        assert_eq!(format!("{id:\0^30}"), format!("{text:\0^30}"));
        assert_eq!(format!("{id:é<+31.25}"), format!("{text:é<+31.25}"));
        assert_eq!(format!("{id:😀>030.26}"), format!("{text:😀>030.26}"));
        for width in 0..35 {
            for precision in 0..30 {
                assert_eq!(
                    format!("{id:width$.precision$}"),
                    format!("{text:width$.precision$}")
                );
                assert_eq!(
                    format!("{id:*>+0width$.precision$}"),
                    format!("{text:*>+0width$.precision$}")
                );
            }
        }
        // `Debug` takes no flag.
        let debug = format!("Ulid({text})");
        assert_eq!(format!("{id:+?}"), debug);
        assert_eq!(format!("{id:#?}"), debug);
        assert_eq!(format!("{id:060.3?}"), debug);
        assert_eq!(format!("{id:*^60?}"), debug);
    }
}

// ---------------------------------------------------------------------
// Hostile input
// ---------------------------------------------------------------------

#[test]
fn invalid_utf8_is_an_error_not_a_panic() {
    // L22
    let cases: [&[u8]; 8] = [
        b"\xFF",
        b"\xC3",
        b"01ARZ3NDEKTSV4RRFFQ69G5FA\xFF",
        b"\x8001ARZ3NDEKTSV4RRFFQ69G5FA",
        b"01ARZ3NDEKTS\xED\xA0\x80RFFQ69G5FAV",
        b"01ARZ3NDEKTSV4RRFFQ69G5F\xC3\xA9",
        b"\xF0\x9F\x94\x91\xF0\x9F\x94\x91\xF0\x9F\x94\x91\xF0\x9F\x94\x91\xF0\x9F\x94\x91\xF0\x9F\x94\x91\xF0\x9F",
        &[0xFF; 26],
    ];
    for text in cases {
        let error = Ulid::parse_bytes(text).unwrap_err();
        if text.len() == 26 {
            assert_eq!(error.code(), "xbase.ulid.invalid_char");
            let position = text
                .iter()
                .position(|&b| strict_value(b).is_none())
                .unwrap();
            assert_eq!(error.position(), Some(position as u64));
        } else {
            assert_eq!(error.code(), "xbase.ulid.invalid_length");
        }
    }
    let mut rng = common::Rng::new(common::DEFAULT_SEED);
    let mut ok = 0;
    for _ in 0..common::DEFAULT_CASES {
        let cut = common::mutate::cut_in_char(&mut rng, "01ARZ3NDEKTSV4RRFFQ69G5Fé".as_bytes());
        if Ulid::parse_bytes(&cut).is_ok() {
            ok += 1;
        }
    }
    assert_eq!(ok, 0);
}

#[test]
fn no_error_shows_a_byte_of_the_input() {
    // L11
    // Threat T16. Marker bytes that no message of xbase holds are put
    // into text of every kind of wrongness; every text an error can
    // show is searched for them.
    let markers = ['#', '~', '^', '@', '$', '\u{1F511}', 'ß'];
    let mut inputs: Vec<Vec<u8>> = Vec::new();
    for marker in markers {
        let m = marker.to_string();
        for len in [1usize, 5, 25, 26, 27, 40] {
            inputs.push(m.repeat(len).into_bytes());
        }
        for position in [0usize, 1, 13, 25] {
            // One marker in good text (26 bytes when the marker is one).
            let mut text = SPEC.to_string();
            text.replace_range(position..position + 1, &m);
            inputs.push(text.into_bytes());
        }
        // A marker and an overflow.
        inputs.push(format!("Z{m}{}", &SPEC[2..]).into_bytes());
    }
    // A word: its letters are in messages, the word is not.
    inputs.push(b"hunter2hunter2hunter2hunte".to_vec());
    inputs.push(b"HUNTER2HUNTER2HUNTER2".to_vec());
    inputs.push(b"ZHVNTER2HVNTER2HVNTER2HVNT".to_vec());
    inputs.push(vec![0xFE; 26]);
    inputs.push(vec![0x1B; 26]);

    let mut errors = 0;
    for input in &inputs {
        let mut results = vec![Ulid::parse_bytes(input)];
        if let Ok(text) = std::str::from_utf8(input) {
            results.push(Ulid::parse(text));
            results.push(Ulid::parse_lenient(text));
            results.push(text.parse());
            results.push(Ulid::try_from(text));
        }
        for result in results {
            let error = result.unwrap_err();
            let shown = all_text_of(&error);
            for marker in markers {
                assert!(!shown.contains(marker), "{shown}");
            }
            let lower = shown.to_ascii_lowercase();
            for word in ["hunter", "hvnter", "\\xfe", "\\u{1b}", "\u{1b}", "fefe"] {
                assert!(!lower.contains(word), "{shown}");
            }
            // The only attributes are a position or a length.
            for (key, value) in error.attrs() {
                assert!(matches!(key, "position" | "length"), "{key}");
                assert!(matches!(value, Attr::U64(_)), "{value:?}");
            }
            assert!(common::first_unsafe_char(&shown.replace('\n', "")).is_none());
            errors += 1;
        }
    }
    assert!(errors > 200);
}
