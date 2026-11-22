// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Tests of `base32`: catalogue 7.5 of the proposal (C1 to C15) and the
//! RFC 4648 section 10 vectors.

mod common;

use common::Rng;
use xbase::base32::{
    self, Base32, CROCKFORD, CROCKFORD_STRICT, HEX, HEX_NO_PAD, Padding, STANDARD, STANDARD_NO_PAD,
};
use xbase::error::Attr;
use xbase::{Error, ErrorKind};

const INVALID_LENGTH: &str = "xbase.base32.invalid_length";
const INVALID_CHAR: &str = "xbase.base32.invalid_char";
const INVALID_PADDING: &str = "xbase.base32.invalid_padding";
const TRAILING_BITS: &str = "xbase.base32.trailing_bits";
const BUFFER_TOO_SMALL: &str = "xbase.encoding.buffer_too_small";
const TOO_LONG: &str = "xbase.encoding.too_long";

const RFC4648_TABLE: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const HEX_TABLE: &[u8; 32] = b"0123456789ABCDEFGHIJKLMNOPQRSTUV";
const CROCKFORD_TABLE: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// The RFC 4648 section 10 vectors: input, base32, base32hex.
const RFC_VECTORS: [(&str, &str, &str); 7] = [
    ("", "", ""),
    ("f", "MY======", "CO======"),
    ("fo", "MZXQ====", "CPNG===="),
    ("foo", "MZXW6===", "CPNMU==="),
    ("foob", "MZXW6YQ=", "CPNMUOG="),
    ("fooba", "MZXW6YTB", "CPNMUOJ1"),
    ("foobar", "MZXW6YTBOI======", "CPNMUOJ1E8======"),
];

/// Every preset with its name, its plain table and whether it pads.
fn presets() -> [(&'static str, Base32, &'static [u8; 32], bool); 6] {
    [
        ("STANDARD", STANDARD, RFC4648_TABLE, true),
        ("STANDARD_NO_PAD", STANDARD_NO_PAD, RFC4648_TABLE, false),
        ("HEX", HEX, HEX_TABLE, true),
        ("HEX_NO_PAD", HEX_NO_PAD, HEX_TABLE, false),
        ("CROCKFORD", CROCKFORD, CROCKFORD_TABLE, false),
        ("CROCKFORD_STRICT", CROCKFORD_STRICT, CROCKFORD_TABLE, false),
    ]
}

/// A plain encoder with a table, to compare with.
fn plain_encode(table: &[u8; 32], pad: bool, data: &[u8]) -> String {
    let mut out = String::new();
    for group in data.chunks(5) {
        let mut bits = 0u64;
        for i in 0..5 {
            bits = (bits << 8) | u64::from(group.get(i).copied().unwrap_or(0));
        }
        let symbols = (group.len() * 8).div_ceil(5);
        for i in 0..8 {
            if i < symbols {
                let value = (bits >> (35 - 5 * i)) & 31;
                out.push(char::from(table[value as usize]));
            } else if pad {
                out.push('=');
            }
        }
    }
    out
}

/// Asserts that `result` is an error with this code, and returns it.
#[track_caller]
fn expect_code<T: std::fmt::Debug>(result: xbase::Result<T>, code: &str) -> Error {
    match result {
        Ok(value) => panic!("expected {code}, got Ok({value:?})"),
        Err(error) => {
            assert_eq!(error.code(), code, "{error:?}");
            error
        }
    }
}

/// Asserts `xbase.base32.invalid_char` at this byte position.
#[track_caller]
fn expect_bad_char<T: std::fmt::Debug>(result: xbase::Result<T>, position: u64) {
    let error = expect_code(result, INVALID_CHAR);
    assert_eq!(error.position(), Some(position), "{error:?}");
    assert!(error.is(ErrorKind::InvalidInput));
}

#[test]
fn rfc_4648_vectors() {
    // C1
    for (input, standard, hex) in RFC_VECTORS {
        assert_eq!(STANDARD.encode(input).unwrap(), standard);
        assert_eq!(STANDARD.decode(standard).unwrap(), input.as_bytes());
        assert_eq!(HEX.encode(input).unwrap(), hex);
        assert_eq!(HEX.decode(hex).unwrap(), input.as_bytes());

        let standard_bare = standard.trim_end_matches('=');
        let hex_bare = hex.trim_end_matches('=');
        assert_eq!(STANDARD_NO_PAD.encode(input).unwrap(), standard_bare);
        assert_eq!(
            STANDARD_NO_PAD.decode(standard_bare).unwrap(),
            input.as_bytes()
        );
        assert_eq!(HEX_NO_PAD.encode(input).unwrap(), hex_bare);
        assert_eq!(HEX_NO_PAD.decode(hex_bare).unwrap(), input.as_bytes());

        // The module-level shortcuts are STANDARD.
        assert_eq!(base32::encode(input).unwrap(), standard);
        assert_eq!(base32::decode(standard).unwrap(), input.as_bytes());
    }
    // The two alphabets are not read by each other's preset.
    assert!(HEX.decode("MZXW6===").is_err());
    assert!(STANDARD.decode("CPNMUOJ1").is_err());
}

#[test]
fn empty_input_is_empty_output_for_every_preset() {
    // C1: the first vector, for all six presets.
    for (name, preset, _, _) in presets() {
        assert_eq!(preset.encode("").unwrap(), "", "{name}");
        assert_eq!(preset.decode("").unwrap(), b"", "{name}");
    }
}

#[test]
fn unpadded_lengths() {
    // C2
    for (name, preset, table, pads) in presets() {
        if pads {
            continue;
        }
        let zero = char::from(table[0]);
        for len in 0..=41usize {
            // Symbols of value 0 leave no trailing bits, so only the
            // length decides.
            let text: String = std::iter::repeat_n(zero, len).collect();
            let result = preset.decode(&text);
            match len % 8 {
                1 | 3 | 6 => {
                    let error = expect_code(result, INVALID_LENGTH);
                    assert!(error.is(ErrorKind::InvalidInput), "{name} {len}");
                    assert_eq!(error.position(), None);
                }
                _ => {
                    let bytes = result.unwrap_or_else(|e| panic!("{name} {len}: {e:?}"));
                    assert_eq!(bytes, vec![0u8; len * 5 / 8], "{name} {len}");
                }
            }
        }
    }
}

#[test]
fn impossible_lengths_fail_in_every_padding_mode() {
    // C2: the length rule is the same for every preset and padding rule.
    // It comes after the character rule and before the padding rule
    // (changed by the ruling on the order of checks).
    for (name, preset, table, _) in presets() {
        for padding in [Padding::Required, Padding::Forbidden, Padding::Optional] {
            let codec = preset.decode_padding(padding);
            // With the Crockford alphabet `=` is never padding but a
            // bad character, whatever rule was asked for (C16, defect
            // D7 of the edge-case audit).
            let reads_padding = !name.starts_with("CROCKFORD");
            for len in [1usize, 3, 6, 9, 11, 14, 17, 25] {
                let zero = char::from(table[0]);
                let text: String = std::iter::repeat_n(zero, len).collect();
                expect_code(codec.decode(&text), INVALID_LENGTH);
                // Padding does not change it: the length is looked at
                // before the padding.
                if reads_padding {
                    expect_code(codec.decode("=".repeat(len)), INVALID_LENGTH);
                } else {
                    expect_bad_char(codec.decode("=".repeat(len)), 0);
                }
                // A bad character does: it is reported first.
                expect_bad_char(codec.decode("!".repeat(len)), 0);
                expect_bad_char(codec.decode(" ".repeat(len)), 0);
                expect_bad_char(codec.decode(vec![0xFFu8; len]), 0);
                let mut last_bad = text.clone().into_bytes();
                last_bad[len - 1] = b'!';
                expect_bad_char(codec.decode(&last_bad), (len - 1) as u64);
            }
        }
    }
    // `=` counts for the length: 2 symbols and 1 or 7 `=` are 3 and 9.
    expect_code(STANDARD.decode("MY="), INVALID_LENGTH);
    expect_code(STANDARD.decode("MY======="), INVALID_LENGTH);
    expect_code(STANDARD.decode("MZXW6YQ=="), INVALID_LENGTH);
    expect_code(STANDARD.decode("="), INVALID_LENGTH);
}

#[test]
fn padding_counts() {
    // C3
    let counts = [(1usize, 6usize), (2, 4), (3, 3), (4, 1), (5, 0)];
    for (bytes, pads) in counts {
        for (name, preset, _, padded) in presets() {
            let text = preset.encode(vec![0xA5u8; bytes]).unwrap();
            let written = text.bytes().filter(|&b| b == b'=').count();
            assert_eq!(written, if padded { pads } else { 0 }, "{name} {bytes}");
            if padded {
                assert_eq!(text.len(), 8);
                assert!(text.ends_with(&"=".repeat(pads)));
                assert_eq!(preset.decode(&text).unwrap(), vec![0xA5u8; bytes]);
            }
        }
    }

    // A count that no encoder writes: 2, 5, 7 or 8 `=`, or the wrong one
    // of 1, 3, 4, 6 for the number of symbols.
    for text in [
        "MZXW6Y==",         // 6 symbols, 2 `=`
        "MZX=====",         // 3 symbols, 5 `=`
        "M=======",         // 1 symbol, 7 `=`
        "========",         // 8 `=`
        "MZXW6YTB========", // a full group, then 8 `=`
        "MY==",             // 2 of the 6
        "MY=====",          // 5 of the 6
        "MY==========",     // 10 where 6 are right
        "MY==============", // 14
        "MZXQ===",          // 3 of the 4
        "MZXQ=",            // 1 of the 4
        "MZXW6==",          // 2 of the 3
        "MZXW6=======",     // 7 where 3 are right
        "MZXW6YQ=========", // 9 where 1 is right
        "MZXW6YTB=",        // 9 characters: the length before the padding
        "==",
        "====",
    ] {
        let result = STANDARD.decode(text);
        if matches!(text.len() % 8, 1 | 3 | 6) {
            expect_code(result, INVALID_LENGTH);
        } else {
            expect_code(result, INVALID_PADDING);
        }
        assert!(HEX.decode(text).is_err(), "{text}");
        assert!(
            STANDARD
                .decode_padding(Padding::Optional)
                .decode(text)
                .is_err(),
            "{text}"
        );
    }

    // Missing padding where it is required.
    for text in ["MY", "MZXQ", "MZXW6", "MZXW6YQ", "MZXW6YTBOI"] {
        let error = expect_code(STANDARD.decode(text), INVALID_PADDING);
        assert!(error.is(ErrorKind::InvalidInput));
        assert_eq!(error.position(), None);
        assert!(STANDARD_NO_PAD.decode(text).is_ok());
    }
    expect_code(HEX.decode("CO"), INVALID_PADDING);

    // Padding where it is forbidden, even when it is complete.
    for text in ["MY======", "MZXQ====", "MZXW6===", "MZXW6YQ="] {
        expect_code(STANDARD_NO_PAD.decode(text), INVALID_PADDING);
        assert!(STANDARD.decode(text).is_ok());
    }
    expect_code(HEX_NO_PAD.decode("CO======"), INVALID_PADDING);

    // `=` followed by a symbol: the `=` is a bad character, and its
    // position is reported. Joined padded texts are not read.
    expect_bad_char(STANDARD.decode("MY=====A"), 2);
    expect_bad_char(STANDARD.decode("MY======MY======"), 2);
    expect_bad_char(STANDARD.decode("MZXW6YQ=MZXW6YQ="), 7);
    expect_bad_char(STANDARD.decode("=ZXW6YTB"), 0);
    expect_bad_char(STANDARD.decode("MZ=W6YTB"), 2);
    expect_bad_char(STANDARD.decode("MZXW=YQ="), 4);
    expect_bad_char(STANDARD_NO_PAD.decode("MZ=W6YTB"), 2);
    expect_bad_char(HEX.decode("CO=====0"), 2);
}

#[test]
fn optional_padding() {
    // C3: `Padding::Optional` reads none or all of the padding, never a
    // part (as base64 item 11).
    let lenient = STANDARD.decode_padding(Padding::Optional);
    for (input, standard, _) in RFC_VECTORS {
        assert_eq!(lenient.decode(standard).unwrap(), input.as_bytes());
        assert_eq!(
            lenient.decode(standard.trim_end_matches('=')).unwrap(),
            input.as_bytes()
        );
        // Encoding does not change.
        assert_eq!(lenient.encode(input).unwrap(), standard);
    }
    expect_code(lenient.decode("MY="), INVALID_LENGTH);
    expect_code(lenient.decode("MY=="), INVALID_PADDING);
    expect_code(lenient.decode("MY====="), INVALID_PADDING);
    expect_code(lenient.decode("MZXW6=="), INVALID_PADDING);
    expect_code(lenient.decode("MZXW6YTB========"), INVALID_PADDING);
    expect_code(lenient.decode("MZ"), TRAILING_BITS);
    expect_code(lenient.decode("MZ======"), TRAILING_BITS);

    // The option also turns a no-pad preset into one that reads both.
    let lenient = HEX_NO_PAD.decode_padding(Padding::Optional);
    assert_eq!(lenient.decode("CO").unwrap(), b"f");
    assert_eq!(lenient.decode("CO======").unwrap(), b"f");
    assert_eq!(lenient.encode("f").unwrap(), "CO");
    // And `Required` on a no-pad preset asks for it.
    let required = STANDARD_NO_PAD.decode_padding(Padding::Required);
    assert_eq!(required.decode("MY======").unwrap(), b"f");
    expect_code(required.decode("MY"), INVALID_PADDING);
    assert_eq!(required.encode("f").unwrap(), "MY");
}

#[test]
fn trailing_bits() {
    // C4
    let error = expect_code(STANDARD.decode("MZ======"), TRAILING_BITS);
    assert!(error.is(ErrorKind::InvalidInput));
    assert_eq!(error.position(), None);
    assert_eq!(STANDARD.decode("MY======").unwrap(), b"f");
    expect_code(STANDARD.decode("MZXR===="), TRAILING_BITS);
    assert_eq!(STANDARD.decode("MZXQ====").unwrap(), b"fo");
    expect_code(STANDARD.decode("MZXW7==="), TRAILING_BITS);
    expect_code(STANDARD.decode("MZXW6YR="), TRAILING_BITS);
    expect_code(STANDARD.decode("MZXW6YTBOJ======"), TRAILING_BITS);
    expect_code(STANDARD_NO_PAD.decode("MZ"), TRAILING_BITS);
    expect_code(STANDARD_NO_PAD.decode("MZXR"), TRAILING_BITS);
    expect_code(HEX.decode("CP======"), TRAILING_BITS);
    expect_code(HEX_NO_PAD.decode("CP"), TRAILING_BITS);
    // A full group has no unused bits: every last symbol is fine.
    for &last in RFC4648_TABLE {
        let text = format!("MZXW6YT{}", char::from(last));
        assert!(STANDARD.decode(&text).is_ok());
    }
}

#[test]
fn trailing_bits_for_every_final_symbol() {
    // C4 and C10: every final symbol, each of the four tail lengths, all
    // three alphabets, padded and not.
    let mut rng = Rng::new(common::DEFAULT_SEED);
    // (symbols in the tail, bytes it holds, unused bits)
    let tails = [(2usize, 1usize, 2u32), (4, 2, 4), (5, 3, 1), (7, 4, 3)];
    for (name, preset, table, pads) in presets() {
        for (symbols, bytes, unused) in tails {
            for lead_groups in [0usize, 1, 3] {
                let data = rng.bytes(lead_groups * 5 + bytes);
                let canonical = plain_encode(table, false, &data);
                assert_eq!(canonical.len(), lead_groups * 8 + symbols);
                let stem = &canonical[..canonical.len() - 1];
                let mut accepted = 0;
                for (value, &last) in table.iter().enumerate() {
                    let mut text = format!("{stem}{}", char::from(last));
                    if pads {
                        text.push_str(&"=".repeat(8 - symbols));
                    }
                    let result = preset.decode(&text);
                    if value & ((1usize << unused) - 1) == 0 {
                        let decoded = result.unwrap_or_else(|e| panic!("{name} {text}: {e:?}"));
                        // The whole bytes do not depend on the unused
                        // bits, so every accepted text of this stem
                        // decodes alike only when it is the one text.
                        assert_eq!(preset.encode(&decoded).unwrap(), text, "{name}");
                        accepted += 1;
                    } else {
                        expect_code(result, TRAILING_BITS);
                    }
                }
                assert_eq!(accepted, 32 >> unused, "{name} tail {symbols}");
            }
        }
    }
}

#[test]
fn lower_case() {
    // C5
    expect_bad_char(STANDARD.decode("mzxw6==="), 0);
    expect_bad_char(STANDARD.decode("MZXw6==="), 3);
    expect_bad_char(HEX.decode("cpnmu==="), 0);
    expect_bad_char(HEX_NO_PAD.decode("CPNMu"), 4);

    let any_case = STANDARD.ignore_case(true);
    assert_eq!(any_case.decode("mzxw6===").unwrap(), b"foo");
    assert_eq!(any_case.decode("MZXW6===").unwrap(), b"foo");
    assert_eq!(any_case.decode("mZxW6===").unwrap(), b"foo");
    assert_eq!(any_case.decode("MzXw6ytBoI======").unwrap(), b"foobar");
    // Encoding does not change.
    assert_eq!(any_case.encode("foo").unwrap(), "MZXW6===");
    // Nothing else becomes valid.
    expect_bad_char(any_case.decode("mzxw1==="), 4);
    expect_code(any_case.decode("mz======"), TRAILING_BITS);

    let any_case = HEX_NO_PAD.ignore_case(true);
    assert_eq!(any_case.decode("cpnmuoj1e8").unwrap(), b"foobar");
    assert_eq!(any_case.decode("CpNmUoJ1e8").unwrap(), b"foobar");
    expect_bad_char(any_case.decode("cpnmuow1e8"), 6);

    // The option can be taken back.
    assert_eq!(STANDARD.ignore_case(true).ignore_case(false), STANDARD);
    expect_bad_char(
        STANDARD
            .ignore_case(true)
            .ignore_case(false)
            .decode("mzxw6==="),
        0,
    );
}

#[test]
fn symbols_of_the_other_alphabet() {
    // C6
    for bad in ['0', '1', '8', '9'] {
        for position in 0..8usize {
            let mut text: Vec<char> = "AAAAAAAA".chars().collect();
            text[position] = bad;
            let text: String = text.into_iter().collect();
            expect_bad_char(STANDARD.decode(&text), position as u64);
            expect_bad_char(STANDARD_NO_PAD.decode(&text), position as u64);
            expect_bad_char(STANDARD.ignore_case(true).decode(&text), position as u64);
        }
    }
    for bad in ['W', 'X', 'Y', 'Z'] {
        for position in 0..8usize {
            let mut text: Vec<char> = "00000000".chars().collect();
            text[position] = bad;
            let text: String = text.into_iter().collect();
            expect_bad_char(HEX.decode(&text), position as u64);
            expect_bad_char(HEX_NO_PAD.decode(&text), position as u64);
            let lower = text.to_ascii_lowercase();
            expect_bad_char(HEX.ignore_case(true).decode(&lower), position as u64);
        }
    }
    // `=` in the middle, both alphabets, every padding rule.
    for padding in [Padding::Required, Padding::Forbidden, Padding::Optional] {
        expect_bad_char(STANDARD.decode_padding(padding).decode("MZXW=YTB"), 4);
        expect_bad_char(STANDARD.decode_padding(padding).decode("MY==MY=="), 2);
        expect_bad_char(HEX.decode_padding(padding).decode("CPNM=OJ1"), 4);
        expect_bad_char(HEX.decode_padding(padding).decode("=PNMUOJ1"), 0);
    }
    // The lowest position wins when there are several.
    expect_bad_char(STANDARD.decode("M1X8=YTB"), 1);
}

#[test]
fn crockford_vectors() {
    // C7
    let vectors = [
        ("", ""),
        ("f", "CR"),
        ("fo", "CSQG"),
        ("foo", "CSQPY"),
        ("foob", "CSQPYRG"),
        ("fooba", "CSQPYRK1"),
        ("foobar", "CSQPYRK1E8"),
    ];
    for (input, text) in vectors {
        for preset in [CROCKFORD, CROCKFORD_STRICT] {
            assert_eq!(preset.encode(input).unwrap(), text);
            assert_eq!(preset.decode(text).unwrap(), input.as_bytes());
        }
        // The same as the RFC text with the alphabet swapped.
        let rfc = STANDARD_NO_PAD.encode(input).unwrap();
        let mapped: String = rfc
            .bytes()
            .map(|b| {
                let value = RFC4648_TABLE.iter().position(|&c| c == b).unwrap();
                char::from(CROCKFORD_TABLE[value])
            })
            .collect();
        assert_eq!(mapped, text);
    }
    // The implementation's own table: the values 0 to 31 in order give
    // the alphabet.
    let mut data = Vec::new();
    let mut bits = 0u64;
    for value in 0..32u64 {
        bits = (bits << 5) | value;
        if value % 8 == 7 {
            data.extend_from_slice(&bits.to_be_bytes()[3..]);
            bits = 0;
        }
    }
    for (name, preset, table, _) in presets() {
        assert_eq!(
            preset.encode(&data).unwrap().as_bytes(),
            table.as_slice(),
            "{name}"
        );
        assert_eq!(preset.decode(table).unwrap(), data, "{name}");
    }
}

#[test]
fn crockford_reads_as_people_write() {
    // C8
    assert_eq!(CROCKFORD.decode("csqpyrk1e8").unwrap(), b"foobar");
    assert_eq!(CROCKFORD.decode("CsQpYrK1e8").unwrap(), b"foobar");

    // `1` is the value 1 and `0` the value 0. Two symbols hold one byte:
    // the first gives its top five bits.
    let one = CROCKFORD.decode("10").unwrap();
    assert_eq!(one, [0b0000_1000]);
    for look_alike in ["I", "i", "L", "l"] {
        assert_eq!(CROCKFORD.decode(format!("{look_alike}0")).unwrap(), one);
        // Also as the last symbol: `0`, then the value 1, is a trailing
        // bit, exactly as "01" is.
        expect_code(CROCKFORD.decode("01"), TRAILING_BITS);
        expect_code(CROCKFORD.decode(format!("0{look_alike}")), TRAILING_BITS);
    }
    let zero = CROCKFORD.decode("00").unwrap();
    assert_eq!(zero, [0]);
    for look_alike in ["O", "o"] {
        assert_eq!(CROCKFORD.decode(format!("{look_alike}0")).unwrap(), zero);
        assert_eq!(CROCKFORD.decode(format!("0{look_alike}")).unwrap(), zero);
    }
    assert_eq!(
        CROCKFORD.decode("csqpyrkle8").unwrap(),
        CROCKFORD.decode("CSQPYRK1E8").unwrap()
    );
    assert_eq!(
        CROCKFORD.decode("oOiIlL10").unwrap(),
        CROCKFORD.decode("00111110").unwrap()
    );

    // `U` is never a symbol.
    expect_bad_char(CROCKFORD.decode("U0"), 0);
    expect_bad_char(CROCKFORD.decode("u0"), 0);
    expect_bad_char(CROCKFORD.decode("CSQPYRKU"), 7);
    expect_bad_char(CROCKFORD.decode("csqpyrku"), 7);
    // No hyphens.
    expect_bad_char(CROCKFORD.decode("CSQP-YRK1E8-"), 4);
    expect_bad_char(CROCKFORD.decode("CSQP-YRK1"), 4);
    expect_bad_char(CROCKFORD.decode("-0"), 0);
    expect_bad_char(CROCKFORD.decode("CSQPY-RK1E8-"), 5);
    // No check symbols.
    for check in ["*", "~", "$", "="] {
        expect_bad_char(CROCKFORD.decode(format!("C{check}")), 1);
    }
    // No padding: `=` is a bad character here, wherever it is.
    expect_bad_char(CROCKFORD.decode("CR======"), 2);
    expect_bad_char(CROCKFORD.decode("=R"), 0);
    expect_bad_char(CROCKFORD.decode("CSQG===="), 4);
    expect_bad_char(CROCKFORD.decode("C="), 1);
    // The encoder never writes a look-alike, lower case or `=`.
    let text = CROCKFORD.encode((0u8..=255).collect::<Vec<u8>>()).unwrap();
    assert!(text.bytes().all(|b| CROCKFORD_TABLE.contains(&b)));
}

#[test]
fn crockford_has_no_padding_whatever_rule_is_asked_for() {
    // C8, C16 (a new item; see docs/plan/catalogue-additions.md).
    // Defect D7 of the edge-case audit: Crockford's base32 has no
    // padding, but `decode_padding(Optional)` made the decoder read
    // `M0======`, and `decode_padding(Required)` made it refuse its own
    // output. The option now has no effect on the two Crockford presets.
    for preset in [CROCKFORD, CROCKFORD_STRICT] {
        for padding in [Padding::Required, Padding::Optional, Padding::Forbidden] {
            let codec = preset.decode_padding(padding);
            // The same codec as before, as a value and in what it does.
            assert_eq!(codec, preset, "{padding:?}");
            assert_eq!(codec.decode("CR").unwrap(), b"f");
            assert_eq!(codec.decode("M0").unwrap(), [160]);
            assert_eq!(codec.decode("CSQPYRK1E8").unwrap(), b"foobar");
            // `=` is a bad character wherever it stands.
            expect_bad_char(codec.decode("M0======"), 2);
            expect_bad_char(codec.decode("CR======"), 2);
            expect_bad_char(codec.decode("CR=="), 2);
            expect_bad_char(codec.decode("CR="), 2);
            expect_bad_char(codec.decode("C=======R="), 1);
            expect_bad_char(codec.decode("="), 0);
            expect_bad_char(codec.decode("========"), 0);
            // Encoding never pads with this alphabet, and the codec
            // reads what it writes, for every length.
            assert_eq!(codec.encode("f").unwrap(), "CR");
            for len in 0..=20usize {
                let data = vec![0xA7u8; len];
                let text = codec.encode(&data).unwrap();
                assert!(!text.contains('='));
                assert_eq!(codec.decode(&text).unwrap(), data, "{padding:?} {len}");
            }
        }
    }
    // The other options still work on a Crockford preset, and the
    // padding rule stays as it is through them.
    let any_case = CROCKFORD_STRICT
        .decode_padding(Padding::Optional)
        .ignore_case(true)
        .ignore_whitespace(true);
    assert_eq!(any_case.decode("c r\n").unwrap(), b"f");
    expect_bad_char(any_case.decode("cr======"), 2);
    // The other alphabets are not touched by this.
    let optional = STANDARD_NO_PAD.decode_padding(Padding::Optional);
    assert_eq!(optional.decode("MY======").unwrap(), b"f");
    assert_ne!(optional, STANDARD_NO_PAD);
}

#[test]
fn crockford_strict_reads_the_32_symbols_only() {
    // C9
    assert_eq!(CROCKFORD_STRICT.decode("CSQPYRK1E8").unwrap(), b"foobar");
    expect_bad_char(CROCKFORD_STRICT.decode("csqpyrk1e8"), 0);
    expect_bad_char(CROCKFORD_STRICT.decode("CSQPYRK1e8"), 8);
    for bad in ["I", "L", "O", "U", "i", "l", "o", "u", "a", "z", "-", "="] {
        expect_bad_char(CROCKFORD_STRICT.decode(format!("{bad}0")), 0);
        expect_bad_char(CROCKFORD_STRICT.decode(format!("0{bad}")), 1);
        expect_bad_char(CROCKFORD_STRICT.decode(format!("CSQPYRK{bad}")), 7);
    }
    // By name, the strict preset can read lower case; still no
    // look-alikes.
    let any_case = CROCKFORD_STRICT.ignore_case(true);
    assert_eq!(any_case.decode("csqpyrk1e8").unwrap(), b"foobar");
    expect_bad_char(any_case.decode("csqpyrkle8"), 7);
    expect_bad_char(any_case.decode("CSQPYRKIE8"), 7);
    expect_bad_char(any_case.decode("o0"), 0);
    // And the lenient preset can be held to upper case: the look-alikes
    // stay, in upper case only.
    let upper = CROCKFORD.ignore_case(false);
    assert_eq!(upper.decode("CSQPYRKLE8").unwrap(), b"foobar");
    assert_eq!(upper.decode("O0").unwrap(), [0]);
    expect_bad_char(upper.decode("CSQPYRKle8"), 7);
    expect_bad_char(upper.decode("o0"), 0);
}

#[test]
fn crockford_length_and_trailing_bit_rules() {
    // C10
    for preset in [CROCKFORD, CROCKFORD_STRICT] {
        for len in 0..=24usize {
            let result = preset.decode("0".repeat(len));
            match len % 8 {
                1 | 3 | 6 => {
                    expect_code(result, INVALID_LENGTH);
                }
                _ => assert_eq!(result.unwrap(), vec![0u8; len * 5 / 8]),
            }
        }
        // `CR` is `f`; `CS` has a bit that no encoder sets.
        assert_eq!(preset.decode("CR").unwrap(), b"f");
        expect_code(preset.decode("CS"), TRAILING_BITS);
        expect_code(preset.decode("CSQH"), TRAILING_BITS);
        expect_code(preset.decode("CSQPZ"), TRAILING_BITS);
        expect_code(preset.decode("CSQPYRH"), TRAILING_BITS);
        expect_code(preset.decode("CSQPYRK1E9"), TRAILING_BITS);
        // The character first, then the length (changed by the ruling
        // on the order of checks). `=` is a bad character here.
        expect_bad_char(preset.decode("U"), 0);
        expect_bad_char(preset.decode("CR="), 2);
        expect_code(preset.decode("C"), INVALID_LENGTH);
        expect_code(preset.decode("CSQ"), INVALID_LENGTH);
        // A bad character before the trailing bits.
        expect_bad_char(preset.decode("US"), 0);
    }
    // A look-alike with the value 1 in the last place has trailing bits.
    expect_code(CROCKFORD.decode("CI"), TRAILING_BITS);
    assert_eq!(CROCKFORD.decode("CO").unwrap(), [0b0110_0000]);
}

#[test]
fn white_space_is_refused_by_default() {
    // C11
    let text = "MZXW6YTBOI======";
    for (name, preset, _, _) in presets() {
        for space in [" ", "\t", "\r", "\n"] {
            for at in 0..=text.len() {
                // One more character makes a length that no text has.
                // The character rule comes first, so it is the white
                // space that is reported, not the length (changed by
                // the ruling on the order of checks). With two, the
                // length is possible, and the result is the same.
                let one = format!("{}{space}{}", &text[..at], &text[at..]);
                let two = format!("{}{space}{space}{}", &text[..at], &text[at..]);
                for spaced in [one, two] {
                    let result = preset.decode(&spaced);
                    if name == "STANDARD" {
                        // White space among the symbols is the first bad
                        // character. From the first `=` on, that `=` is:
                        // it is no longer at the end of the text.
                        expect_bad_char(result, at.min(10) as u64);
                    } else {
                        // The other presets do not read all of this
                        // text, but a bad character it is.
                        expect_code(result, INVALID_CHAR);
                    }
                }
            }
        }
    }
    for space in [" ", "\t", "\r", "\n"] {
        let text = "MZXW6YTB";
        for at in 0..=text.len() {
            let two = format!("{}{space}{space}{}", &text[..at], &text[at..]);
            expect_bad_char(STANDARD.decode(&two), at as u64);
            expect_bad_char(STANDARD_NO_PAD.decode(&two), at as u64);
        }
    }
    expect_bad_char(STANDARD.decode("MZXW6YTB\r\n"), 8);
    expect_bad_char(STANDARD_NO_PAD.decode(" M"), 0);
    expect_bad_char(HEX_NO_PAD.decode("C\n"), 1);
    expect_bad_char(CROCKFORD.decode("C R1"), 1);
    expect_bad_char(CROCKFORD_STRICT.decode("  "), 0);
    // White space alone is not empty text.
    expect_bad_char(STANDARD.decode("        "), 0);
}

#[test]
fn white_space_is_skipped_by_name() {
    // C11
    let spaced = STANDARD.ignore_whitespace(true);
    assert_eq!(spaced.decode("MZXW6YTB\n").unwrap(), b"fooba");
    assert_eq!(spaced.decode(" MZXW6YTB").unwrap(), b"fooba");
    assert_eq!(spaced.decode("MZXW 6YTB").unwrap(), b"fooba");
    assert_eq!(spaced.decode("MZXW6YTB\r\n").unwrap(), b"fooba");
    assert_eq!(spaced.decode("M\tZ X\rW\n6 YTB").unwrap(), b"fooba");
    assert_eq!(
        spaced.decode("MZXW\r\n6YTB\r\nOI==\r\n====\r\n").unwrap(),
        b"foobar"
    );
    // Inside and before the padding.
    assert_eq!(spaced.decode("MY =\n=====").unwrap(), b"f");
    assert_eq!(spaced.decode("MY\t======").unwrap(), b"f");
    assert_eq!(spaced.decode("MY= = = = = =").unwrap(), b"f");
    assert_eq!(spaced.decode("MY====== \r\n\t").unwrap(), b"f");
    // Every place in a text.
    let text = "MZXW6YTBOI======";
    for space in [" ", "\t", "\r", "\n", " \t\r\n"] {
        for at in 0..=text.len() {
            let one = format!("{}{space}{}", &text[..at], &text[at..]);
            assert_eq!(spaced.decode(&one).unwrap(), b"foobar", "{one:?}");
        }
    }
    // Only white space: empty.
    assert_eq!(spaced.decode("").unwrap(), b"");
    assert_eq!(spaced.decode(" ").unwrap(), b"");
    assert_eq!(spaced.decode(" \t\r\n \n\n").unwrap(), b"");

    // Nothing else is skipped: vertical tab, form feed, U+00A0, U+2028.
    let bare = STANDARD_NO_PAD.ignore_whitespace(true);
    expect_bad_char(bare.decode("M\x0b"), 1);
    expect_bad_char(bare.decode("M\x0c"), 1);
    expect_bad_char(bare.decode("MZXW6\u{a0}"), 5);
    expect_bad_char(bare.decode("MZXW\u{2028}"), 4);
    expect_bad_char(bare.decode(" \x0b M"), 1);
    expect_bad_char(bare.decode("\u{a0}"), 0);
    // At every place of a text, with the code and the position. (The
    // edge-case audit found only `is_err()` here.) The text has ten
    // symbols and six `=`. A character put in before the padding is
    // the first bad one. Put in after the first `=`, it makes that `=`
    // a character in the middle of the text, and such a `=` is the
    // first bad one, at position 10.
    for other in ["\x0b", "\x0c", "\u{a0}", "\u{2028}", "\0", "\u{85}"] {
        for at in 0..=text.len() {
            let one = format!("{}{other}{}", &text[..at], &text[at..]);
            expect_bad_char(spaced.decode(&one), at.min(10) as u64);
            // The same with real white space around it.
            let one = format!(" {}{other}\n{}", &text[..at], &text[at..]);
            expect_bad_char(spaced.decode(&one), at.min(10) as u64 + 1);
        }
    }

    // The length and padding rules apply to what is left.
    expect_code(spaced.decode("M Y Z"), INVALID_LENGTH);
    expect_code(spaced.decode(" M "), INVALID_LENGTH);
    expect_code(spaced.decode("MY \n"), INVALID_PADDING);
    expect_code(spaced.decode("MY == ==\n"), INVALID_LENGTH);
    expect_code(spaced.decode("MY == =\n"), INVALID_PADDING);
    expect_code(bare.decode("MY ====== "), INVALID_PADDING);
    expect_code(spaced.decode("M Z = = = = = ="), TRAILING_BITS);
    // Eight characters with white space are not eight symbols.
    expect_code(spaced.decode("MZXW 6YT"), INVALID_PADDING);
    // The position is the byte position in the text as given.
    expect_bad_char(spaced.decode("MZ \n XW!YTB"), 7);
    expect_bad_char(spaced.decode(" \tMY=A===="), 4);

    // The other presets, and the option together with the others.
    assert_eq!(
        HEX.ignore_whitespace(true).decode("CPNM UOJ1").unwrap(),
        b"fooba"
    );
    assert_eq!(
        CROCKFORD
            .ignore_whitespace(true)
            .decode("csqp yrk1\ne8\n")
            .unwrap(),
        b"foobar"
    );
    assert_eq!(
        CROCKFORD_STRICT
            .ignore_whitespace(true)
            .decode("CSQP YRK1 E8")
            .unwrap(),
        b"foobar"
    );
    let all = STANDARD
        .ignore_whitespace(true)
        .ignore_case(true)
        .decode_padding(Padding::Optional);
    assert_eq!(all.decode("mzxw 6ytb oi").unwrap(), b"foobar");
    assert_eq!(all.decode("mzxw 6ytb oi== ====").unwrap(), b"foobar");
    // Encoding does not change, and the option can be taken back.
    assert_eq!(spaced.encode("f").unwrap(), "MY======");
    assert_eq!(spaced.ignore_whitespace(false), STANDARD);
}

#[test]
fn every_byte_at_every_block_position() {
    // C12
    let tables = [
        ("rfc4648", STANDARD, STANDARD_NO_PAD, RFC4648_TABLE),
        ("hex", HEX, HEX_NO_PAD, HEX_TABLE),
        (
            "crockford",
            CROCKFORD_STRICT.decode_padding(Padding::Required),
            CROCKFORD_STRICT,
            CROCKFORD_TABLE,
        ),
    ];
    for (name, padded, bare, table) in tables {
        for any_case in [false, true] {
            let padded = padded.ignore_case(any_case);
            let bare = bare.ignore_case(any_case);
            // A text of eight symbols with the value 0, and one byte of it
            // replaced.
            for position in 0..8usize {
                for byte in 0..=255u8 {
                    let mut text = [table[0]; 8];
                    text[position] = byte;
                    let read = if any_case {
                        byte.to_ascii_uppercase()
                    } else {
                        byte
                    };
                    let value = table.iter().position(|&c| c == read);
                    let what = format!("{name} any_case={any_case} {position} {byte:#04x}");
                    for (codec, pads) in [(padded, true), (bare, false)] {
                        let result = codec.decode(text);
                        // `=` in the last place is not a symbol, but with
                        // the seven zeros before it, it is a complete
                        // padded text of four bytes. Where padding is
                        // read and forbidden, it is bad padding; in the
                        // Crockford preset it is a bad character.
                        if byte == b'=' && position == 7 {
                            if name == "crockford" {
                                // Also for the codec that was asked to
                                // require padding: the option does
                                // nothing with this alphabet.
                                expect_bad_char(result, 7);
                            } else if pads {
                                assert_eq!(result.unwrap(), [0u8; 4], "{what}");
                            } else {
                                expect_code(result, INVALID_PADDING);
                            }
                            continue;
                        }
                        match value {
                            Some(value) => {
                                // The value sits in bits 35 - 5p .. 39 - 5p
                                // of the forty.
                                let bits = (value as u64) << (35 - 5 * position);
                                let want = &bits.to_be_bytes()[3..];
                                assert_eq!(result.unwrap(), want, "{what}");
                            }
                            None => {
                                let error = result.expect_err(&what);
                                assert_eq!(error.code(), INVALID_CHAR, "{what}");
                                assert_eq!(error.position(), Some(position as u64), "{what}");
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn every_byte_at_every_block_position_crockford_lenient() {
    // C12
    for position in 0..8usize {
        for byte in 0..=255u8 {
            let mut text = [b'0'; 8];
            text[position] = byte;
            let value = match byte.to_ascii_uppercase() {
                b'I' | b'L' => Some(1),
                b'O' => Some(0),
                upper => CROCKFORD_TABLE.iter().position(|&c| c == upper),
            };
            let result = CROCKFORD.decode(text);
            match value {
                Some(value) => {
                    let bits = (value as u64) << (35 - 5 * position);
                    assert_eq!(result.unwrap(), &bits.to_be_bytes()[3..], "{byte:#04x}");
                }
                None => expect_bad_char(result, position as u64),
            }
        }
    }
}

#[test]
fn round_trip_for_every_length() {
    // C13
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 13);
    for len in 0..=200usize {
        let patterns: [Vec<u8>; 5] = [
            vec![0x00; len],
            vec![0xFF; len],
            (0..len).map(|i| i as u8).collect(),
            (0..len)
                .map(|i| (i as u8).wrapping_mul(37) ^ 0xA5)
                .collect(),
            rng.bytes(len),
        ];
        for data in &patterns {
            for (name, preset, table, pads) in presets() {
                let text = preset.encode(data).unwrap();
                assert_eq!(text, plain_encode(table, pads, data), "{name} {len}");
                assert_eq!(text.len(), preset.encoded_len(len).unwrap(), "{name} {len}");
                assert!(text.is_ascii());
                assert_eq!(&preset.decode(&text).unwrap(), data, "{name} {len}");
            }
        }
    }
}

#[test]
fn encoded_len_values() {
    // C14
    let table = [
        (0usize, 0usize, 0usize),
        (1, 8, 2),
        (2, 8, 4),
        (3, 8, 5),
        (4, 8, 7),
        (5, 8, 8),
        (6, 16, 10),
        (7, 16, 12),
        (8, 16, 13),
        (9, 16, 15),
        (10, 16, 16),
        (11, 24, 18),
    ];
    for (bytes, padded, bare) in table {
        assert_eq!(STANDARD.encoded_len(bytes).unwrap(), padded);
        assert_eq!(HEX.encoded_len(bytes).unwrap(), padded);
        assert_eq!(STANDARD_NO_PAD.encoded_len(bytes).unwrap(), bare);
        assert_eq!(HEX_NO_PAD.encoded_len(bytes).unwrap(), bare);
        assert_eq!(CROCKFORD.encoded_len(bytes).unwrap(), bare);
        assert_eq!(CROCKFORD_STRICT.encoded_len(bytes).unwrap(), bare);
    }
    // The decode options do not change the length of what is written.
    let lenient = STANDARD
        .decode_padding(Padding::Forbidden)
        .ignore_case(true)
        .ignore_whitespace(true);
    assert_eq!(lenient.encoded_len(1).unwrap(), 8);

    // Overflow.
    for (name, preset, _, _) in presets() {
        let error = expect_code(preset.encoded_len(usize::MAX), TOO_LONG);
        assert!(error.is(ErrorKind::LimitExceeded), "{name}");
        expect_code(preset.encoded_len(usize::MAX - 4), TOO_LONG);
        expect_code(preset.encoded_len(usize::MAX / 8 * 5 + 5), TOO_LONG);
        expect_code(preset.encoded_len(usize::MAX / 8 * 5 + 8), TOO_LONG);
        expect_code(preset.encoded_len(usize::MAX / 4 * 3), TOO_LONG);
        assert!(preset.encoded_len(usize::MAX / 2).is_ok(), "{name}");
    }
    // The largest lengths that fit.
    let groups = usize::MAX / 8;
    assert_eq!(STANDARD.encoded_len(groups * 5).unwrap(), groups * 8);
    expect_code(STANDARD.encoded_len(groups * 5 + 1), TOO_LONG);
    // Without padding, four more bytes are seven more symbols, which
    // gives `usize::MAX` exactly.
    assert_eq!(
        STANDARD_NO_PAD.encoded_len(groups * 5 + 4).unwrap(),
        usize::MAX
    );
    assert_eq!(CROCKFORD.encoded_len(groups * 5 + 4).unwrap(), usize::MAX);
    expect_code(STANDARD_NO_PAD.encoded_len(groups * 5 + 5), TOO_LONG);
}

#[test]
fn decoded_len_max_values() {
    // C14: the other length function (as base64 item 16).
    for (name, preset, _, _) in presets() {
        assert_eq!(preset.decoded_len_max(0), 0, "{name}");
        assert_eq!(preset.decoded_len_max(2), 1);
        assert_eq!(preset.decoded_len_max(8), 5);
        assert_eq!(preset.decoded_len_max(16), 10);
        // No overflow, and never more than the text.
        assert_eq!(
            preset.decoded_len_max(usize::MAX),
            usize::MAX / 8 * 5 + 4,
            "{name}"
        );
        for len in 0..=200usize {
            let data = vec![0x5Au8; len];
            let text = preset.encode(&data).unwrap();
            assert!(preset.decoded_len_max(text.len()) >= len, "{name} {len}");
            assert!(preset.decoded_len_max(text.len()) <= text.len());
        }
    }
}

#[test]
fn encode_into_buffers() {
    // C15
    for (name, preset, _, _) in presets() {
        for len in [0usize, 1, 2, 3, 4, 5, 6, 10, 33] {
            let data: Vec<u8> = (0..len).map(|i| (i as u8).wrapping_mul(91)).collect();
            let text = preset.encode(&data).unwrap();
            let needed = text.len();

            // Exactly enough.
            let mut exact = vec![0x55u8; needed];
            assert_eq!(preset.encode_into(&data, &mut exact).unwrap(), text);
            assert_eq!(exact, text.as_bytes());

            // More than enough: the rest is not touched.
            let mut large = vec![0x55u8; needed + 7];
            let written = preset.encode_into(&data, &mut large).unwrap();
            assert_eq!(written, text);
            assert_eq!(written.len(), needed);
            assert_eq!(&large[..needed], text.as_bytes());
            assert_eq!(&large[needed..], [0x55u8; 7]);

            // One byte short, and empty: an error, and nothing written.
            if needed > 0 {
                for short in [needed - 1, 0] {
                    let mut small = vec![0x55u8; short];
                    let error =
                        expect_code(preset.encode_into(&data, &mut small), BUFFER_TOO_SMALL);
                    assert!(error.is(ErrorKind::InvalidArgument), "{name}");
                    assert_eq!(error.attr("needed"), Some(&Attr::U64(needed as u64)));
                    assert_eq!(error.attr("got"), Some(&Attr::U64(short as u64)));
                    assert_eq!(small, vec![0x55u8; short]);
                }
            }
        }
        // Empty input and an empty buffer.
        assert_eq!(preset.encode_into(b"", &mut []).unwrap(), "");
    }
}

#[test]
fn decode_into_buffers() {
    // C15
    for (name, preset, _, _) in presets() {
        for len in [0usize, 1, 2, 3, 4, 5, 6, 10, 33] {
            let data: Vec<u8> = (0..len)
                .map(|i| (i as u8).wrapping_mul(91) ^ 0xC3)
                .collect();
            let text = preset.encode(&data).unwrap();

            // Exactly enough.
            let mut exact = vec![0x55u8; len];
            assert_eq!(
                preset.decode_into(text.as_bytes(), &mut exact).unwrap(),
                data
            );

            // The size `decoded_len_max` gives is always enough.
            let mut sized = vec![0x55u8; preset.decoded_len_max(text.len())];
            assert_eq!(
                preset.decode_into(text.as_bytes(), &mut sized).unwrap(),
                data
            );

            // More than enough: the rest is not touched.
            let mut large = vec![0x55u8; len + 9];
            let written = preset.decode_into(text.as_bytes(), &mut large).unwrap();
            assert_eq!(written, data);
            assert_eq!(&large[..len], data);
            assert_eq!(&large[len..], [0x55u8; 9]);

            // One byte short, and empty: an error, and the buffer is zero.
            if len > 0 {
                for short in [len - 1, 0] {
                    let mut small = vec![0x55u8; short];
                    let error = expect_code(
                        preset.decode_into(text.as_bytes(), &mut small),
                        BUFFER_TOO_SMALL,
                    );
                    assert!(error.is(ErrorKind::InvalidArgument), "{name}");
                    assert_eq!(error.attr("needed"), Some(&Attr::U64(len as u64)));
                    assert_eq!(error.attr("got"), Some(&Attr::U64(short as u64)));
                    assert_eq!(small, vec![0u8; short]);
                }
            }
        }
        // Empty input and an empty buffer.
        assert_eq!(preset.decode_into(b"", &mut []).unwrap(), b"");
    }
}

#[test]
fn decode_into_zeroes_the_buffer_on_every_error() {
    // C15
    let cases: [(Base32, &str, &str); 10] = [
        (STANDARD, "MZXW6YTBO", INVALID_LENGTH),
        (STANDARD, "MZXW6YTBOI=====!", INVALID_CHAR),
        (STANDARD, "MZXW6YTBOIXW6YT!", INVALID_CHAR),
        (STANDARD, "!ZXW6YTBOI======", INVALID_CHAR),
        (STANDARD, "MZXW6YTBOI", INVALID_PADDING),
        (STANDARD, "MZXW6YTBOJ======", TRAILING_BITS),
        (STANDARD_NO_PAD, "MZXW6YTBOI======", INVALID_PADDING),
        (HEX_NO_PAD, "CPNMUOJ1E9", TRAILING_BITS),
        (CROCKFORD, "CSQPYRK1EU", INVALID_CHAR),
        (CROCKFORD_STRICT, "CSQPYRK1E9", TRAILING_BITS),
    ];
    for (preset, text, code) in cases {
        for size in [0usize, 1, 5, 6, 10, 64] {
            let mut buf = vec![0xEEu8; size];
            let result = preset.decode_into(text.as_bytes(), &mut buf);
            let error = result.expect_err(text);
            // Bad text is reported as bad text, whatever the size of the
            // buffer is: a buffer that is too small is looked at last,
            // and only for valid text.
            assert_eq!(error.code(), code, "{text} {size}");
            assert_eq!(buf, vec![0u8; size], "{text} {size}");
        }
    }
    // Valid text and a buffer that is too small: zero as well.
    for size in [0usize, 1, 5] {
        let mut buf = vec![0xEEu8; size];
        let error = expect_code(
            STANDARD.decode_into(b"MZXW6YTBOI======", &mut buf),
            BUFFER_TOO_SMALL,
        );
        assert_eq!(error.attr("needed"), Some(&Attr::U64(6)));
        assert_eq!(error.attr("got"), Some(&Attr::U64(size as u64)));
        assert_eq!(buf, vec![0u8; size]);
    }
}

#[test]
fn order_of_checks() {
    // C3: the order of checks. First bad character, length, padding,
    // trailing bits; and for `decode_into`, the buffer last. (Changed by
    // the ruling on the order of checks: the character rule used to come
    // after the length rule.)
    // A bad character before a bad length.
    expect_bad_char(STANDARD.decode("!Z="), 0);
    expect_bad_char(STANDARD.decode("MZXW6YTB\n"), 8);
    expect_bad_char(STANDARD_NO_PAD.decode("MY!"), 2);
    // A bad character before bad padding and before trailing bits.
    expect_bad_char(STANDARD.decode("!Z=="), 0);
    expect_bad_char(STANDARD.decode("M!"), 1);
    expect_bad_char(STANDARD.decode("MZ!====="), 2);
    expect_bad_char(STANDARD_NO_PAD.decode("M!======"), 1);
    expect_bad_char(STANDARD.decode("mz"), 0);
    // A bad length before bad padding and before trailing bits.
    expect_code(STANDARD.decode("MY="), INVALID_LENGTH);
    expect_code(STANDARD_NO_PAD.decode("MY="), INVALID_LENGTH);
    expect_code(STANDARD.decode("MZX"), INVALID_LENGTH);
    expect_code(STANDARD_NO_PAD.decode("777"), INVALID_LENGTH);
    // Bad padding before trailing bits.
    expect_code(STANDARD.decode("MZ"), INVALID_PADDING);
    expect_code(STANDARD.decode("MZ=="), INVALID_PADDING);
    expect_code(STANDARD_NO_PAD.decode("MZ======"), INVALID_PADDING);
    // Trailing bits last.
    expect_code(STANDARD.decode("MZ======"), TRAILING_BITS);
}

/// For each pair of rules: a text that breaks both, the code of the
/// rule that comes first, a text that breaks only the second, and its
/// code. All for `STANDARD` (padding required).
const TWO_RULES: [(&str, &str, &str, &str, &str); 6] = [
    (
        "character and length",
        "MZXW6YTB!",
        INVALID_CHAR,
        "MZXW6YTBM",
        INVALID_LENGTH,
    ),
    (
        "character and padding",
        "M!",
        INVALID_CHAR,
        "MY",
        INVALID_PADDING,
    ),
    (
        "character and bits",
        "!Z======",
        INVALID_CHAR,
        "MZ======",
        TRAILING_BITS,
    ),
    (
        "length and padding",
        "MY=",
        INVALID_LENGTH,
        "MY==",
        INVALID_PADDING,
    ),
    (
        "length and bits",
        "MZ=======",
        INVALID_LENGTH,
        "MZ======",
        TRAILING_BITS,
    ),
    (
        "padding and bits",
        "MZ",
        INVALID_PADDING,
        "MZ======",
        TRAILING_BITS,
    ),
];

#[test]
fn two_rules_broken_at_once() {
    // C3: every pair of rules, so that the order is pinned by tests and
    // not only by the documents.
    for (pair, both, first, alone, second) in TWO_RULES {
        expect_code(STANDARD.decode(both), first);
        expect_code(STANDARD.decode(alone), second);
        // The fifth rule, the room in the buffer of `decode_into`, comes
        // after all of them: no size of buffer changes the error of bad
        // text. The buffer is zero afterwards.
        for text in [both, alone] {
            let code = if text == both { first } else { second };
            for size in [0usize, 1, 3, 64] {
                let mut buf = vec![0xEEu8; size];
                expect_code(STANDARD.decode_into(text.as_bytes(), &mut buf), code);
                assert_eq!(buf, vec![0u8; size], "{pair} {size}");
            }
        }
    }
    // Only valid text is told that its buffer is too small.
    let mut none = [0u8; 0];
    expect_code(
        STANDARD.decode_into(b"MY======", &mut none),
        BUFFER_TOO_SMALL,
    );
    // With the Crockford presets `=` is a character, so the pairs with
    // padding become pairs with the character rule.
    expect_bad_char(CROCKFORD.decode("CS="), 2);
    expect_bad_char(CROCKFORD_STRICT.decode("CR======"), 2);
    expect_code(CROCKFORD.decode("CSQ"), INVALID_LENGTH);
}

#[test]
fn bytes_that_are_not_text() {
    // C12: bytes of 0x80 and above, NUL and DEL, with the right position
    // (as base64 item 13).
    for (_, preset, table, _) in presets() {
        let zero = table[0];
        for bad in [0x00u8, 0x7F, 0x80, 0xA0, 0xC3, 0xFE, 0xFF] {
            for position in 0..8usize {
                let mut text = [zero; 8];
                text[position] = bad;
                expect_bad_char(preset.decode(text), position as u64);
                let lenient = preset.ignore_case(true).ignore_whitespace(true);
                expect_bad_char(lenient.decode(text), position as u64);
            }
        }
        // A character of several bytes: the position is that of its first
        // byte, and the text is never cut inside it.
        let text = format!("{0}{0}é{0}{0}{0}{0}", char::from(zero));
        assert_eq!(text.len(), 8);
        expect_bad_char(preset.decode(&text), 2);
    }
}

#[test]
fn input_types_agree() {
    // C1: `&str`, `String`, `&[u8]`, `Vec<u8>` and `[u8; N]` all work (as
    // base64 item 19).
    let text = "MZXW6YTB";
    let want = b"fooba".to_vec();
    assert_eq!(STANDARD.decode(text).unwrap(), want);
    let string: String = String::from(text);
    assert_eq!(STANDARD.decode(&string).unwrap(), want);
    assert_eq!(STANDARD.decode(string).unwrap(), want);
    assert_eq!(STANDARD.decode(text.as_bytes()).unwrap(), want);
    let vec: Vec<u8> = Vec::from(text);
    assert_eq!(STANDARD.decode(&vec).unwrap(), want);
    assert_eq!(STANDARD.decode(vec).unwrap(), want);
    assert_eq!(STANDARD.decode(*b"MZXW6YTB").unwrap(), want);
    assert_eq!(base32::decode(*b"MZXW6YTB").unwrap(), want);

    assert_eq!(STANDARD.encode("fooba").unwrap(), text);
    assert_eq!(STANDARD.encode(String::from("fooba")).unwrap(), text);
    assert_eq!(STANDARD.encode(b"fooba").unwrap(), text);
    assert_eq!(STANDARD.encode(&b"fooba"[..]).unwrap(), text);
    let vec: Vec<u8> = Vec::from(&b"fooba"[..]);
    assert_eq!(STANDARD.encode(&vec).unwrap(), text);
    assert_eq!(STANDARD.encode(vec).unwrap(), text);
    assert_eq!(STANDARD.encode(*b"fooba").unwrap(), text);
    assert_eq!(base32::encode(&want).unwrap(), text);
}

#[test]
fn errors_never_carry_the_input() {
    // C8: threat T16 (as base64 item 20). The marker must not show up in
    // any error, whatever check finds the text bad.
    let texts: Vec<Vec<u8>> = vec![
        b"\x01SECRETS".to_vec(),
        b"\x01SEC".to_vec(),
        b"MZXW\x01SEC".to_vec(),
        b"\x01SECSEC".to_vec(),
        b"SECSEC\x01SEC".to_vec(),
        b"\x01SEC=".to_vec(),
        b"SECRETSSECRETZ=".to_vec(),
        b"SECRETZ".to_vec(),
        b"SE".to_vec(),
    ];
    let mut failures = 0;
    for (name, preset, _, _) in presets() {
        for text in &texts {
            let mut buf = [0u8; 16];
            let results = [
                preset.decode(text).err(),
                preset.decode_into(text, &mut buf).err(),
                preset.decode_into(text, &mut []).err(),
                preset
                    .ignore_case(true)
                    .ignore_whitespace(true)
                    .decode_padding(Padding::Optional)
                    .decode(text)
                    .err(),
            ];
            for error in results.into_iter().flatten() {
                failures += 1;
                let mut shown = format!("{error} | {error:?} | {}", error.report());
                shown.push_str(error.message());
                for (key, value) in error.attrs() {
                    shown.push_str(&format!(" {key}={value:?}"));
                    assert!(
                        matches!(key, "position" | "needed" | "got"),
                        "{name}: attribute {key}"
                    );
                }
                assert!(!shown.contains("SEC"), "{name}: {shown}");
                assert!(!shown.contains('\u{1}'), "{name}: {shown}");
                assert!(!shown.contains("\\u{1}"), "{name}: {shown}");
                assert!(!shown.contains("x01"), "{name}: {shown}");
            }
        }
    }
    assert!(failures > 100);
}

#[test]
fn presets_and_options_are_plain_values() {
    // C5: the option methods are `const`, and a codec is `Copy` and can be
    // compared.
    const LENIENT: Base32 = STANDARD
        .decode_padding(Padding::Optional)
        .ignore_case(true)
        .ignore_whitespace(true);
    let copy = LENIENT;
    assert_eq!(copy, LENIENT);
    assert_ne!(LENIENT, STANDARD);
    assert_eq!(copy.decode("mz xq").unwrap(), b"fo");
    let all = presets();
    for (i, (_, a, _, _)) in all.iter().enumerate() {
        for (j, (_, b, _, _)) in all.iter().enumerate() {
            assert_eq!(a == b, i == j);
        }
        assert!(!format!("{a:?}").is_empty());
    }
    // Setting an option to what it already is changes nothing.
    assert_eq!(STANDARD.decode_padding(Padding::Required), STANDARD);
    assert_eq!(STANDARD_NO_PAD.ignore_case(false), STANDARD_NO_PAD);
    assert_eq!(CROCKFORD.ignore_case(true), CROCKFORD);
    assert_eq!(HEX.ignore_whitespace(false), HEX);
}

#[test]
fn one_mebibyte_round_trips() {
    // C13: a large input (as hex item 15).
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 0x100000);
    let data = rng.bytes(1 << 20);
    for (name, preset, _, _) in presets() {
        let text = preset.encode(&data).unwrap();
        assert_eq!(
            text.len(),
            preset.encoded_len(data.len()).unwrap(),
            "{name}"
        );
        assert!(preset.decode(&text).unwrap() == data, "{name}");
    }
}

#[test]
fn a_padding_rule_set_against_the_encoder() {
    // Review finding A5: `decode_padding` changes the decoder only. This
    // pins, for every preset and every rule, whether the codec reads the
    // text it writes itself.
    for (name, preset, _, pads) in presets() {
        for padding in [Padding::Required, Padding::Forbidden, Padding::Optional] {
            let codec = preset.decode_padding(padding);
            for len in 0..=11usize {
                let data = vec![0xA7u8; len];
                let text = codec.encode(&data).unwrap();
                // The encoder did not change.
                assert_eq!(text, preset.encode(&data).unwrap());
                let text_has_padding = pads && len % 5 != 0;
                let text_would_need_padding = len % 5 != 0;
                // Crockford has no padding: the rule cannot be changed
                // there, so those presets always read what they write
                // (defect D7 of the edge-case audit).
                let crockford = name.starts_with("CROCKFORD");
                let reads_own_output = match padding {
                    _ if crockford => true,
                    Padding::Optional => true,
                    Padding::Required => pads || !text_would_need_padding,
                    Padding::Forbidden => !text_has_padding,
                    _ => unreachable!("a padding rule this test does not know"),
                };
                if reads_own_output {
                    assert_eq!(
                        codec.decode(&text).unwrap(),
                        data,
                        "{name} {padding:?} {len}"
                    );
                } else {
                    expect_code(codec.decode(&text), INVALID_PADDING);
                }
            }
        }
    }
    // The cases of the review, by name.
    let odd = STANDARD_NO_PAD.decode_padding(Padding::Required);
    expect_code(odd.decode(odd.encode("f").unwrap()), INVALID_PADDING);
    let odd = STANDARD.decode_padding(Padding::Forbidden);
    expect_code(odd.decode(odd.encode("f").unwrap()), INVALID_PADDING);
    // `Optional` is the way to read both forms.
    let both = STANDARD_NO_PAD.decode_padding(Padding::Optional);
    assert_eq!(both.decode("MY").unwrap(), b"f");
    assert_eq!(both.decode("MY======").unwrap(), b"f");
    // The review named Crockford with `Required` as a third case. That
    // combination no longer exists: the rule cannot be changed there.
    let same = CROCKFORD.decode_padding(Padding::Required);
    assert_eq!(same, CROCKFORD);
    assert_eq!(same.encode("f").unwrap(), "CR");
    assert_eq!(same.decode("CR").unwrap(), b"f");
    expect_bad_char(same.decode("CR======"), 2);
}
