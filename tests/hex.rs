// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Tests of `hex`: catalogue 7.3 of the proposal (H1 to H16) and the
//! base16 vectors of RFC 4648 section 10.

mod common;

use common::Rng;
use xbase::error::codes;
use xbase::hex::{self, ANY_CASE, Hex, LOWER, UPPER};
use xbase::{Attr, Error, ErrorKind};

const PRESETS: [Hex; 3] = [LOWER, UPPER, ANY_CASE];

/// RFC 4648 section 10, base16: the input and its upper-case text.
const RFC_VECTORS: [(&str, &str); 7] = [
    ("", ""),
    ("f", "66"),
    ("fo", "666F"),
    ("foo", "666F6F"),
    ("foob", "666F6F62"),
    ("fooba", "666F6F6261"),
    ("foobar", "666F6F626172"),
];

/// The error of a call that must fail.
fn error_of<T: std::fmt::Debug>(result: xbase::Result<T>) -> Error {
    result.expect_err("the call must fail")
}

/// Checks code, kind and position of a decode error.
#[track_caller]
fn assert_invalid_char(error: &Error, position: u64) {
    assert_eq!(error.code(), codes::HEX_INVALID_CHAR);
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert_eq!(error.position(), Some(position));
}

#[track_caller]
fn assert_odd_length(error: &Error) {
    assert_eq!(error.code(), codes::HEX_ODD_LENGTH);
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert_eq!(error.position(), None);
}

#[test]
fn empty_in_empty_out() {
    // H1
    assert_eq!(hex::encode(b"").unwrap(), "");
    assert_eq!(hex::encode_upper(b"").unwrap(), "");
    assert_eq!(hex::decode("").unwrap(), Vec::<u8>::new());
    for preset in PRESETS {
        assert_eq!(preset.encode(b"").unwrap(), "");
        assert_eq!(preset.decode("").unwrap(), Vec::<u8>::new());
        let mut none = [0u8; 0];
        assert_eq!(preset.encode_into(b"", &mut none).unwrap(), "");
        assert_eq!(preset.decode_into(b"", &mut none).unwrap(), b"");
    }
}

#[test]
fn rfc_4648_base16_vectors() {
    // H2
    for (input, upper) in RFC_VECTORS {
        let lower = upper.to_ascii_lowercase();
        assert_eq!(hex::encode_upper(input).unwrap(), upper);
        assert_eq!(UPPER.encode(input).unwrap(), upper);
        assert_eq!(hex::encode(input).unwrap(), lower);
        assert_eq!(LOWER.encode(input).unwrap(), lower);
        assert_eq!(ANY_CASE.encode(input).unwrap(), lower);

        assert_eq!(hex::decode(upper).unwrap(), input.as_bytes());
        assert_eq!(hex::decode(&lower).unwrap(), input.as_bytes());
        assert_eq!(UPPER.decode(upper).unwrap(), input.as_bytes());
        assert_eq!(LOWER.decode(&lower).unwrap(), input.as_bytes());
        assert_eq!(hex::display(input.as_bytes()).to_string(), lower);
    }
}

#[test]
fn all_256_byte_values_round_trip() {
    // H3
    let all: Vec<u8> = (0..=255u8).collect();
    for preset in PRESETS {
        let text = preset.encode(&all).unwrap();
        assert_eq!(text.len(), 512);
        assert_eq!(preset.decode(&text).unwrap(), all);
        for byte in 0..=255u8 {
            let one = preset.encode([byte]).unwrap();
            assert_eq!(preset.decode(&one).unwrap(), [byte]);
        }
    }
    // And against the formatter of the standard library.
    for byte in 0..=255u8 {
        assert_eq!(hex::encode([byte]).unwrap(), format!("{byte:02x}"));
        assert_eq!(hex::encode_upper([byte]).unwrap(), format!("{byte:02X}"));
    }
}

#[test]
fn odd_length_is_an_error() {
    // H4
    // Every character is a digit of every preset, so the only rule that
    // is broken is the length rule.
    for text in ["0", "123", "00000", "9", "0123456"] {
        assert_odd_length(&error_of(hex::decode(text)));
        for preset in PRESETS {
            assert_odd_length(&error_of(preset.decode(text)));
        }
    }
    assert_odd_length(&error_of(hex::decode("abc")));
    assert_odd_length(&error_of(LOWER.decode("abc")));
    assert_odd_length(&error_of(UPPER.decode("ABC")));
    // Odd length and a bad character: the character is reported, as the
    // order of checks says (H5).
    assert_invalid_char(&error_of(hex::decode("g")), 0);
    assert_invalid_char(&error_of(hex::decode("zzz")), 0);
    assert_invalid_char(&error_of(UPPER.decode("abc")), 0);
    assert_invalid_char(&error_of(LOWER.decode("abC")), 2);
}

#[test]
fn bad_character_positions_and_the_character_rule_first() {
    // H5
    // Changed by the ruling on the order of checks: a bad character is
    // reported before an odd length.
    assert_invalid_char(&error_of(hex::decode("zz")), 0);
    assert_invalid_char(&error_of(hex::decode("0g")), 1);
    // Five bytes: the character rule comes first, so this is the space
    // and not the length.
    assert_invalid_char(&error_of(hex::decode("00 00")), 2);
    assert_invalid_char(&error_of(hex::decode("abc\n")), 3);
    // The last character of text of odd length is looked at as well.
    assert_invalid_char(&error_of(hex::decode("0000g")), 4);
    assert_invalid_char(&error_of(hex::decode("0000\n")), 4);
    // Six bytes: the first of the two spaces.
    assert_invalid_char(&error_of(hex::decode("00  00")), 2);
    // The lowest position wins when there are several.
    assert_invalid_char(&error_of(hex::decode("0000zz0g")), 4);
    assert_invalid_char(&error_of(hex::decode("00000g")), 5);
}

#[test]
fn characters_next_to_the_ranges_are_invalid() {
    // H6
    for outside in *b"/:@G`g" {
        for preset in PRESETS {
            assert_invalid_char(&error_of(preset.decode([outside, b'0'])), 0);
            assert_invalid_char(&error_of(preset.decode([b'0', outside])), 1);
        }
    }
    // The ends of the ranges themselves are fine.
    assert_eq!(hex::decode("09afAF").unwrap(), [0x09, 0xaf, 0xaf]);
}

#[test]
fn no_prefix() {
    // H7
    assert_invalid_char(&error_of(hex::decode("0x00")), 1);
    assert_invalid_char(&error_of(hex::decode("0X00")), 1);
    assert_invalid_char(&error_of(hex::decode("#fff")), 0);
}

#[test]
fn non_ascii_input() {
    // H8
    // Three bytes as UTF-8. Odd, but the bad character is reported
    // first (changed by the ruling on the order of checks).
    assert_eq!("é0".len(), 3);
    assert_invalid_char(&error_of(hex::decode("é0")), 0);
    assert_invalid_char(&error_of(hex::decode("0é")), 1);
    // Four bytes.
    assert_eq!("éé".len(), 4);
    assert_invalid_char(&error_of(hex::decode("éé")), 0);
    assert_invalid_char(&error_of(hex::decode("00éé")), 2);
    // Not UTF-8 at all.
    let bytes: &[u8] = &[0xFF, 0xFF];
    assert_invalid_char(&error_of(hex::decode(bytes)), 0);
    assert_invalid_char(&error_of(hex::decode([b'0', 0x80])), 1);
    // Wide forms of digits are not digits.
    assert!(hex::decode("１１").is_err());
}

#[test]
fn case_rules_of_the_presets() {
    // H9
    assert_eq!(
        ANY_CASE.decode("DeAdBeEf").unwrap(),
        [0xde, 0xad, 0xbe, 0xef]
    );
    assert_eq!(hex::decode("DeAdBeEf").unwrap(), [0xde, 0xad, 0xbe, 0xef]);
    assert_invalid_char(&error_of(LOWER.decode("DEAD")), 0);
    assert_invalid_char(&error_of(UPPER.decode("dead")), 0);
    assert_invalid_char(&error_of(LOWER.decode("deaD")), 3);
    assert_invalid_char(&error_of(UPPER.decode("DEAd")), 3);
    assert_eq!(LOWER.decode("dead").unwrap(), [0xde, 0xad]);
    assert_eq!(UPPER.decode("DEAD").unwrap(), [0xde, 0xad]);
    // Digits belong to both.
    assert_eq!(LOWER.decode("0189").unwrap(), [0x01, 0x89]);
    assert_eq!(UPPER.decode("0189").unwrap(), [0x01, 0x89]);
}

#[test]
fn encode_into_buffer_sizes() {
    // H10
    let data = [0xde, 0xad, 0xbe, 0xef];
    for preset in PRESETS {
        let expected = preset.encode(data).unwrap();

        // Exactly 2n.
        let mut exact = [0x55u8; 8];
        assert_eq!(preset.encode_into(&data, &mut exact).unwrap(), expected);

        // 2n - 1: an error, and the buffer is as it was.
        let mut short = [0x55u8; 7];
        let error = error_of(preset.encode_into(&data, &mut short));
        assert_eq!(error.code(), codes::ENCODING_BUFFER_TOO_SMALL);
        assert_eq!(error.kind(), ErrorKind::InvalidArgument);
        assert_eq!(error.attr("needed"), Some(&Attr::from(8usize)));
        assert_eq!(error.attr("got"), Some(&Attr::from(7usize)));
        assert_eq!(short, [0x55u8; 7]);

        // Empty buffer.
        let mut none = [0u8; 0];
        let error = error_of(preset.encode_into(&data, &mut none));
        assert_eq!(error.attr("got"), Some(&Attr::from(0usize)));

        // Larger: only the first 2n bytes are written.
        let mut large = [0x55u8; 12];
        let text = preset.encode_into(&data, &mut large).unwrap();
        assert_eq!(text.len(), 8);
        assert_eq!(text, expected);
        assert_eq!(&large[..8], expected.as_bytes());
        assert_eq!(&large[8..], [0x55u8; 4]);
    }
}

#[test]
fn decode_into_buffer_sizes_and_zeroing() {
    // H11
    let text = b"deadbeef";

    // Exactly n / 2.
    let mut exact = [0x55u8; 4];
    assert_eq!(
        LOWER.decode_into(text, &mut exact).unwrap(),
        [0xde, 0xad, 0xbe, 0xef]
    );

    // Larger: the rest is not touched.
    let mut large = [0x55u8; 6];
    assert_eq!(LOWER.decode_into(text, &mut large).unwrap().len(), 4);
    assert_eq!(large, [0xde, 0xad, 0xbe, 0xef, 0x55, 0x55]);

    // Too small: an error with the sizes, and no data in the buffer.
    let mut short = [0x55u8; 3];
    let error = error_of(LOWER.decode_into(text, &mut short));
    assert_eq!(error.code(), codes::ENCODING_BUFFER_TOO_SMALL);
    assert_eq!(error.kind(), ErrorKind::InvalidArgument);
    assert_eq!(error.attr("needed"), Some(&Attr::from(4usize)));
    assert_eq!(error.attr("got"), Some(&Attr::from(3usize)));
    assert_eq!(short, [0u8; 3]);

    // A bad character at the end: everything decoded before it is gone,
    // and so is what the caller had in the rest of the buffer.
    let mut buf = [0x55u8; 6];
    assert_invalid_char(&error_of(LOWER.decode_into(b"deadbeeg", &mut buf)), 7);
    assert_eq!(buf, [0u8; 6]);

    // Odd length: zero as well.
    let mut buf = [0x55u8; 6];
    assert_odd_length(&error_of(LOWER.decode_into(b"dea", &mut buf)));
    assert_eq!(buf, [0u8; 6]);

    // The wrong case for the preset: zero as well.
    let mut buf = [0x55u8; 4];
    assert_invalid_char(&error_of(UPPER.decode_into(b"DEADBEEf", &mut buf)), 7);
    assert_eq!(buf, [0u8; 4]);
}

#[test]
fn encoded_len_limits() {
    // H12
    for len in [usize::MAX, usize::MAX / 2 + 1] {
        let error = error_of(hex::encoded_len(len));
        assert_eq!(error.code(), codes::ENCODING_TOO_LONG);
        assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    }
    assert_eq!(hex::encoded_len(usize::MAX / 2).unwrap(), usize::MAX - 1);
    assert_eq!(hex::encoded_len(0).unwrap(), 0);
    assert_eq!(hex::encoded_len(1).unwrap(), 2);
    assert_eq!(hex::encoded_len(1_000).unwrap(), 2_000);
}

#[test]
fn decoded_len_rules() {
    // H13
    assert_eq!(hex::decoded_len(0).unwrap(), 0);
    assert_eq!(hex::decoded_len(2).unwrap(), 1);
    assert_eq!(hex::decoded_len(usize::MAX - 1).unwrap(), usize::MAX / 2);
    for odd in [1usize, 3, 99, usize::MAX] {
        assert_odd_length(&error_of(hex::decoded_len(odd)));
    }
}

#[test]
fn display_prints_lower_case_and_ignores_width() {
    // H14
    assert_eq!(hex::display(&[]).to_string(), "");
    assert_eq!(hex::display(&[0x0f, 0xa0]).to_string(), "0fa0");
    let shown = hex::display(&[0x0f, 0xa0]);
    assert_eq!(format!("{shown:>12}"), "0fa0");
    assert_eq!(format!("{shown:*<12}"), "0fa0");
    assert_eq!(format!("{shown:^12.1}"), "0fa0");
    assert_eq!(format!("{shown:012}"), "0fa0");
    assert_eq!(format!("{shown:#}"), "0fa0");
    assert_eq!(format!("{:5}", hex::display(&[])), "");
    let all: Vec<u8> = (0..=255u8).collect();
    assert_eq!(hex::display(&all).to_string(), hex::encode(&all).unwrap());
}

#[test]
fn one_mebibyte_round_trips() {
    // H15
    let mut rng = Rng::new(common::DEFAULT_SEED);
    let data = rng.bytes(1 << 20);
    for preset in PRESETS {
        let text = preset.encode(&data).unwrap();
        assert_eq!(text.len(), 2 << 20);
        assert!(preset.decode(&text).unwrap() == data);
    }
    assert!(hex::decode(hex::encode_upper(&data).unwrap()).unwrap() == data);
}

#[test]
fn control_characters_and_white_space_are_invalid() {
    // H16
    for inside in [0x00u8, b'\r', b'\n', b'\t', b' ', 0x0B, 0x0C, 0x7F] {
        for preset in PRESETS {
            assert_invalid_char(&error_of(preset.decode([b'0', b'0', inside, b'0'])), 2);
            assert_invalid_char(&error_of(preset.decode([inside, b'0'])), 0);
        }
    }
    assert_invalid_char(&error_of(hex::decode("00\r\n")), 2);
    assert_invalid_char(&error_of(hex::decode(" 000")), 0);
    // Also where the length is odd.
    assert_invalid_char(&error_of(hex::decode("00\n")), 2);
    assert_invalid_char(&error_of(hex::decode("\n")), 0);
}

#[test]
fn an_error_never_holds_the_input() {
    // No catalogue number for hex; the same rule as B20.
    let marker = [0x01, b'S', b'E', b'C'];
    let mut text = b"0099".to_vec();
    text.extend_from_slice(&marker);
    for preset in PRESETS {
        let error = error_of(preset.decode(&text));
        assert_invalid_char(&error, 4);
        let shown = format!(
            "{error} {error:?} {} {:?}",
            error.report(),
            error.attrs().collect::<Vec<_>>()
        );
        assert!(!shown.contains("SEC"), "{shown}");
        assert!(!shown.contains('\u{1}'));
        // Only the position is kept.
        assert_eq!(error.attrs().count(), 1);
    }
}

#[test]
fn every_kind_of_input_is_taken() {
    let expected = [0xde, 0xad];
    let text_str: &str = "dead";
    let text_string: String = text_str.to_string();
    let text_slice: &[u8] = text_str.as_bytes();
    let text_vec: Vec<u8> = text_slice.to_vec();
    let text_array: [u8; 4] = *b"dead";
    assert_eq!(hex::decode(text_str).unwrap(), expected);
    assert_eq!(hex::decode(&text_string).unwrap(), expected);
    assert_eq!(hex::decode(text_string).unwrap(), expected);
    assert_eq!(hex::decode(text_slice).unwrap(), expected);
    assert_eq!(hex::decode(&text_vec).unwrap(), expected);
    assert_eq!(hex::decode(text_vec).unwrap(), expected);
    assert_eq!(hex::decode(text_array).unwrap(), expected);

    let data_string: String = "ab".to_string();
    let data_vec: Vec<u8> = vec![0x61, 0x62];
    assert_eq!(hex::encode("ab").unwrap(), "6162");
    assert_eq!(hex::encode(&data_string).unwrap(), "6162");
    assert_eq!(hex::encode(data_string).unwrap(), "6162");
    assert_eq!(hex::encode(b"ab").unwrap(), "6162");
    assert_eq!(hex::encode(&data_vec).unwrap(), "6162");
    assert_eq!(hex::encode(data_vec).unwrap(), "6162");
    assert_eq!(hex::encode([0x61u8, 0x62]).unwrap(), "6162");
    assert_eq!(hex::encode_upper("\u{ff}").unwrap(), "C3BF");
}

#[test]
fn presets_are_values() {
    let copy = LOWER;
    assert_eq!(copy, LOWER);
    assert_ne!(LOWER, UPPER);
    assert_ne!(LOWER, ANY_CASE);
    assert_ne!(UPPER, ANY_CASE);
    assert!(format!("{LOWER:?}").starts_with("Hex"));
    const IN_A_CONST: Hex = UPPER;
    assert_eq!(IN_A_CONST.encode([0xab]).unwrap(), "AB");
}

#[test]
fn two_rules_broken_at_once() {
    // H5: hex has two rules for text, the characters and the length, and
    // the characters come first. The room in the buffer of `decode_into`
    // comes after both.
    for preset in PRESETS {
        // Both rules broken: the character, at each place.
        assert_invalid_char(&error_of(preset.decode("g00")), 0);
        assert_invalid_char(&error_of(preset.decode("0g0")), 1);
        assert_invalid_char(&error_of(preset.decode("00g")), 2);
        // Only the second.
        assert_odd_length(&error_of(preset.decode("000")));
        // No size of buffer changes the error of bad text, and the
        // buffer is zero afterwards.
        for size in [0usize, 1, 2, 64] {
            let mut buf = vec![0xEEu8; size];
            assert_invalid_char(&error_of(preset.decode_into(b"0000g", &mut buf)), 4);
            assert_eq!(buf, vec![0u8; size]);
            let mut buf = vec![0xEEu8; size];
            assert_invalid_char(&error_of(preset.decode_into(b"000g", &mut buf)), 3);
            assert_eq!(buf, vec![0u8; size]);
            let mut buf = vec![0xEEu8; size];
            assert_odd_length(&error_of(preset.decode_into(b"00000", &mut buf)));
            assert_eq!(buf, vec![0u8; size]);
        }
        // Only valid text is told that its buffer is too small.
        let mut small = [0xEEu8; 1];
        let error = error_of(preset.decode_into(b"0000", &mut small));
        assert_eq!(error.code(), codes::ENCODING_BUFFER_TOO_SMALL);
        assert_eq!(small, [0u8; 1]);
    }
}

#[test]
fn the_debug_form_of_display_holds_no_data() {
    // Review finding A2: `{:?}` of what `hex::display` gives must not
    // print the bytes, in hex or in any other form. It prints how many
    // there are, in one fixed shape.
    let secret = b"SECRET";
    let shown = hex::display(secret);
    assert_eq!(format!("{shown:?}"), "Display { len: 6 }");
    assert_eq!(format!("{shown:#?}"), "Display {\n    len: 6,\n}");
    assert_eq!(format!("{:?}", hex::display(&[])), "Display { len: 0 }");
    // `{}` is unchanged.
    assert_eq!(format!("{shown}"), "534543524554");

    // Through a struct that derives `Debug`, and for any bytes.
    #[derive(Debug)]
    struct Holder<'a> {
        key: hex::Display<'a>,
    }
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 31);
    for _ in 0..200 {
        let data = rng.byte_string();
        let holder = Holder {
            key: hex::display(&data),
        };
        let debug = format!("{holder:?} {holder:#?} {:?}", holder.key);
        let expected = format!("Display {{ len: {} }}", data.len());
        assert!(debug.contains(&expected), "{debug}");
        assert_eq!(
            debug
                .split_whitespace()
                .filter(|word| word.len() > 8)
                .count(),
            0,
            "{debug}"
        );
        // Neither the decimal list of the derived form nor the hex.
        if data.len() >= 4 {
            assert!(!debug.contains(&hex::encode(&data).unwrap()), "{debug}");
            assert!(!debug.contains(&format!("{:?}", &data[..4])), "{debug}");
            assert!(!debug.contains(", "), "{debug}");
        }
    }
    // Still a copy type.
    let copy = shown;
    assert_eq!(copy.to_string(), shown.to_string());
}
