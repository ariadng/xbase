// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Tests of `base64`: catalogue 7.4 of the proposal (B1 to B20) and the
//! base64 vectors of RFC 4648 section 10.

mod common;

use common::Rng;
use xbase::base64::{self, Base64, Padding, STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use xbase::error::codes;
use xbase::{Attr, Error, ErrorKind};

const PRESETS: [Base64; 4] = [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD];
const PADDINGS: [Padding; 3] = [Padding::Required, Padding::Forbidden, Padding::Optional];

const STANDARD_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL_SAFE_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// RFC 4648 section 10, base64.
const RFC_VECTORS: [(&str, &str); 7] = [
    ("", ""),
    ("f", "Zg=="),
    ("fo", "Zm8="),
    ("foo", "Zm9v"),
    ("foob", "Zm9vYg=="),
    ("fooba", "Zm9vYmE="),
    ("foobar", "Zm9vYmFy"),
];

/// Every preset with every padding rule: twelve codecs.
fn all_padding_modes() -> Vec<Base64> {
    let mut all = Vec::new();
    for preset in PRESETS {
        for padding in PADDINGS {
            all.push(preset.decode_padding(padding));
        }
    }
    all
}

fn error_of<T: std::fmt::Debug>(result: xbase::Result<T>) -> Error {
    result.expect_err("the call must fail")
}

/// The code of a decode error, after the checks that hold for all of them.
#[track_caller]
fn code_of(codec: Base64, text: impl AsRef<[u8]>) -> &'static str {
    let error = error_of(codec.decode(text));
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    if error.code() != codes::BASE64_INVALID_CHAR {
        assert_eq!(error.position(), None);
    }
    error.code()
}

#[track_caller]
fn assert_invalid_char(codec: Base64, text: impl AsRef<[u8]>, position: u64) {
    let error = error_of(codec.decode(text));
    assert_eq!(error.code(), codes::BASE64_INVALID_CHAR);
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert_eq!(error.position(), Some(position));
}

#[test]
fn rfc_4648_base64_vectors() {
    // B1
    for (input, padded) in RFC_VECTORS {
        let bare = padded.trim_end_matches('=');
        assert_eq!(base64::encode(input).unwrap(), padded);
        assert_eq!(base64::decode(padded).unwrap(), input.as_bytes());
        // No vector holds `+` or `/`, so the URL-safe text is the same.
        for codec in [STANDARD, URL_SAFE] {
            assert_eq!(codec.encode(input).unwrap(), padded);
            assert_eq!(codec.decode(padded).unwrap(), input.as_bytes());
        }
        for codec in [STANDARD_NO_PAD, URL_SAFE_NO_PAD] {
            assert_eq!(codec.encode(input).unwrap(), bare);
            assert_eq!(codec.decode(bare).unwrap(), input.as_bytes());
        }
    }
    // The other checked vector of section 8.1.
    let counting: Vec<u8> = (0x00..=0x0e).collect();
    assert_eq!(base64::encode(&counting).unwrap(), "AAECAwQFBgcICQoLDA0O");
    assert_eq!(base64::decode("AAECAwQFBgcICQoLDA0O").unwrap(), counting);
}

#[test]
fn the_two_alphabets_differ_in_the_last_two_symbols() {
    // B2
    let cases: [(&[u8], &str, &str); 3] = [
        (&[0xfb, 0xff, 0xfe], "+//+", "-__-"),
        (&[0xff], "/w==", "_w=="),
        (&[0xff, 0xff], "//8=", "__8="),
    ];
    for (bytes, standard, url_safe) in cases {
        assert_eq!(STANDARD.encode(bytes).unwrap(), standard);
        assert_eq!(URL_SAFE.encode(bytes).unwrap(), url_safe);
        assert_eq!(STANDARD.decode(standard).unwrap(), bytes);
        assert_eq!(URL_SAFE.decode(url_safe).unwrap(), bytes);
        let bare_standard = standard.trim_end_matches('=');
        let bare_url_safe = url_safe.trim_end_matches('=');
        assert_eq!(STANDARD_NO_PAD.encode(bytes).unwrap(), bare_standard);
        assert_eq!(URL_SAFE_NO_PAD.encode(bytes).unwrap(), bare_url_safe);
        assert_eq!(STANDARD_NO_PAD.decode(bare_standard).unwrap(), bytes);
        assert_eq!(URL_SAFE_NO_PAD.decode(bare_url_safe).unwrap(), bytes);
    }
}

#[test]
fn empty_text_is_empty_bytes() {
    // B3
    for codec in all_padding_modes() {
        assert_eq!(codec.decode("").unwrap(), Vec::<u8>::new());
        assert_eq!(codec.encode("").unwrap(), "");
        assert_eq!(
            codec.ignore_whitespace(true).decode("").unwrap(),
            Vec::<u8>::new()
        );
    }
    assert_eq!(base64::decode("").unwrap(), Vec::<u8>::new());
}

#[test]
fn one_more_than_a_multiple_of_four_is_an_invalid_length() {
    // B4
    for codec in all_padding_modes() {
        // Every character is in the alphabet of the codec, or is `=` at
        // the end, so the first rule that is broken is the length rule.
        let own = if codec.encode([0xfb]).unwrap().starts_with('-') {
            ["-", "_", "Zm9v-"]
        } else {
            ["+", "/", "Zm9v+"]
        };
        for text in ["Z", "Zm9vY", "Zm9vYmFyZ", "=", "Zm9v="]
            .into_iter()
            .chain(own)
        {
            assert_eq!(code_of(codec, text), codes::BASE64_INVALID_LENGTH);
            let lenient = codec.ignore_whitespace(true);
            assert_eq!(code_of(lenient, text), codes::BASE64_INVALID_LENGTH);
            // White space does not count when it is skipped.
            let spaced = format!(" {text}\r\n");
            assert_eq!(code_of(lenient, spaced), codes::BASE64_INVALID_LENGTH);
        }
        // A bad length and a bad character: the character is reported,
        // as the order of checks says (B10).
        assert_invalid_char(codec, "!", 0);
        assert_invalid_char(codec, "Zm9v!", 4);
        assert_invalid_char(codec, "Zm9vYmFy\n", 8);
        assert_invalid_char(codec.ignore_whitespace(true), " Zm9v!\r\n", 5);
    }
}

#[test]
fn missing_and_forbidden_padding() {
    // B5
    for codec in [STANDARD, URL_SAFE] {
        assert_eq!(code_of(codec, "Zg"), codes::BASE64_INVALID_PADDING);
        assert_eq!(code_of(codec, "Zm8"), codes::BASE64_INVALID_PADDING);
        assert_eq!(code_of(codec, "Zm9vYg"), codes::BASE64_INVALID_PADDING);
    }
    for codec in [STANDARD_NO_PAD, URL_SAFE_NO_PAD] {
        assert_eq!(code_of(codec, "Zg=="), codes::BASE64_INVALID_PADDING);
        assert_eq!(code_of(codec, "Zm8="), codes::BASE64_INVALID_PADDING);
        assert_eq!(code_of(codec, "Zm9vYg=="), codes::BASE64_INVALID_PADDING);
        // Padding where none is needed is refused as well.
        assert_eq!(code_of(codec, "Zm9vZm8="), codes::BASE64_INVALID_PADDING);
    }
}

#[test]
fn wrong_padding_counts() {
    // B6
    // (text, the code with `Required`.) Every character here is in the
    // alphabet or is `=` at the end, so the character rule is passed.
    // The length rule comes before the padding rule, so a text of 4k + 1
    // characters is an invalid length whatever its padding is.
    let cases = [
        ("Zg=", codes::BASE64_INVALID_PADDING),
        ("Zg===", codes::BASE64_INVALID_LENGTH),
        ("Zm8==", codes::BASE64_INVALID_LENGTH),
        ("Zm9v=", codes::BASE64_INVALID_LENGTH),
        ("Zm9v====", codes::BASE64_INVALID_PADDING),
        ("=", codes::BASE64_INVALID_LENGTH),
        ("==", codes::BASE64_INVALID_PADDING),
        ("====", codes::BASE64_INVALID_PADDING),
        // More of the same kind.
        ("===", codes::BASE64_INVALID_PADDING),
        ("Zm9v==", codes::BASE64_INVALID_PADDING),
        ("Zm9v===", codes::BASE64_INVALID_PADDING),
        ("Zg======", codes::BASE64_INVALID_PADDING),
        ("Zm8===", codes::BASE64_INVALID_PADDING),
        // Five data characters and three `=`: eight in all, so the
        // length rule is passed, and no padding can be right.
        ("Zm9vY===", codes::BASE64_INVALID_PADDING),
    ];
    for (text, code) in cases {
        assert_eq!(code_of(STANDARD, text), code, "{text:?} required");
        assert_eq!(code_of(URL_SAFE, text), code, "{text:?} required");
        // No rule accepts any of them.
        for codec in all_padding_modes() {
            assert_eq!(code_of(codec, text), code, "{text:?} with {codec:?}");
        }
    }
    // Padding comes before trailing bits: `Zh=` fails both rules.
    assert_eq!(code_of(STANDARD, "Zh="), codes::BASE64_INVALID_PADDING);
    assert_eq!(code_of(STANDARD, "Zh"), codes::BASE64_INVALID_PADDING);
}

#[test]
fn padding_in_the_middle_is_an_invalid_character() {
    // B7
    for codec in all_padding_modes() {
        assert_invalid_char(codec, "Zg==Zg==", 2);
        assert_invalid_char(codec, "Z=9v", 1);
        assert_invalid_char(codec, "=m9v", 0);
        assert_invalid_char(codec, "Zm=v", 2);
        assert_invalid_char(codec, "Zm9v=m9v", 4);
        assert_invalid_char(codec, "Zg==Zm9v", 2);
        // A bad character before the `=` is the first one.
        assert_invalid_char(codec, "Z!=v", 1);
    }
    // With white space skipped the position still counts every byte.
    let lenient = STANDARD.ignore_whitespace(true);
    assert_invalid_char(lenient, "Zg==\nZg==\n", 2);
    assert_invalid_char(lenient, " Z m = v", 5);
}

#[test]
fn trailing_bits_must_be_zero() {
    // B8
    for text in ["Zh==", "Zm9=", "Zm9vYh=="] {
        assert_eq!(code_of(STANDARD, text), codes::BASE64_TRAILING_BITS);
        assert_eq!(code_of(URL_SAFE, text), codes::BASE64_TRAILING_BITS);
        let optional = STANDARD.decode_padding(Padding::Optional);
        assert_eq!(code_of(optional, text), codes::BASE64_TRAILING_BITS);
    }
    for text in ["Zh", "Zm9", "Zm9vYh"] {
        assert_eq!(code_of(STANDARD_NO_PAD, text), codes::BASE64_TRAILING_BITS);
        assert_eq!(code_of(URL_SAFE_NO_PAD, text), codes::BASE64_TRAILING_BITS);
        let optional = STANDARD.decode_padding(Padding::Optional);
        assert_eq!(code_of(optional, text), codes::BASE64_TRAILING_BITS);
    }
    assert_eq!(base64::decode("Zg==").unwrap(), b"f");
    assert_eq!(base64::decode("Zm8=").unwrap(), b"fo");
}

#[test]
fn every_two_and_three_character_tail() {
    // B8: exhaustive, 64^2 and 64^3 tails against a reference.
    let pairs: [(&[u8; 64], Base64, Base64); 2] = [
        (STANDARD_ALPHABET, STANDARD, STANDARD_NO_PAD),
        (URL_SAFE_ALPHABET, URL_SAFE, URL_SAFE_NO_PAD),
    ];
    for (alphabet, padded, bare) in pairs {
        let mut accepted_two = 0u32;
        let mut accepted_three = 0u32;
        let mut out = [0u8; 2];
        for (a, &first) in alphabet.iter().enumerate() {
            for (b, &second) in alphabet.iter().enumerate() {
                // Two characters hold 12 bits: one byte and four unused bits.
                let canonical = b & 0x0F == 0;
                let byte = ((a << 2) | (b >> 4)) as u8;
                let text = [first, second, b'=', b'='];
                for (codec, text) in [(padded, &text[..]), (bare, &text[..2])] {
                    match codec.decode_into(text, &mut out) {
                        Ok(bytes) => {
                            assert!(canonical, "{text:?} must fail");
                            assert_eq!(bytes, [byte]);
                            accepted_two += 1;
                        }
                        Err(error) => {
                            assert!(!canonical, "{text:?} must pass");
                            assert_eq!(error.code(), codes::BASE64_TRAILING_BITS);
                        }
                    }
                }
                for (c, &third) in alphabet.iter().enumerate() {
                    // Three characters hold 18 bits: two bytes and two unused bits.
                    let canonical = c & 0x03 == 0;
                    let bytes = [((a << 2) | (b >> 4)) as u8, ((b << 4) | (c >> 2)) as u8];
                    let text = [first, second, third, b'='];
                    for (codec, text) in [(padded, &text[..]), (bare, &text[..3])] {
                        match codec.decode_into(text, &mut out) {
                            Ok(decoded) => {
                                assert!(canonical, "{text:?} must fail");
                                assert_eq!(decoded, bytes);
                                accepted_three += 1;
                            }
                            Err(error) => {
                                assert!(!canonical, "{text:?} must pass");
                                assert_eq!(error.code(), codes::BASE64_TRAILING_BITS);
                            }
                        }
                    }
                }
            }
        }
        // One text for each byte string, padded and bare.
        assert_eq!(accepted_two, 2 * 256);
        assert_eq!(accepted_three, 2 * 65_536);
    }
}

#[test]
fn the_other_alphabet_is_refused() {
    // B9
    assert_invalid_char(STANDARD, "-__-", 0);
    assert_invalid_char(STANDARD_NO_PAD, "-__-", 0);
    assert_invalid_char(URL_SAFE, "+//+", 0);
    assert_invalid_char(URL_SAFE_NO_PAD, "+//+", 0);
    assert_invalid_char(STANDARD, "AAA_", 3);
    assert_invalid_char(STANDARD, "AA-A", 2);
    assert_invalid_char(URL_SAFE, "AAA/", 3);
    assert_invalid_char(URL_SAFE, "AA+A", 2);
    // Never mixed, not even with every lenient option on.
    let lenient = STANDARD
        .decode_padding(Padding::Optional)
        .ignore_whitespace(true);
    assert_invalid_char(lenient, "+/-_", 2);
    let lenient = URL_SAFE
        .decode_padding(Padding::Optional)
        .ignore_whitespace(true);
    assert_invalid_char(lenient, "-_+/", 2);
}

#[test]
fn white_space_is_refused_unless_asked_for() {
    // B10
    // Changed by the ruling on the order of checks: by default white
    // space is an invalid character with its position, whatever the
    // length of the text is. The character rule comes before the length
    // rule.
    for codec in all_padding_modes() {
        assert_invalid_char(codec, "Zm9v\n", 4);
        assert_invalid_char(codec, " Zm9v", 0);
        assert_invalid_char(codec, "Zm 9v", 2);
        assert_invalid_char(codec, "Zm9v\r\n", 4);
        assert_invalid_char(codec, "Zm9v\n\n", 4);
        assert_invalid_char(codec, "  Zm9v", 0);
        assert_invalid_char(codec, "Zm \t9v", 2);
        assert_invalid_char(codec, "Zm9vZm9\n", 7);
        assert_invalid_char(codec, "Zm9\tZm9v", 3);
        assert_invalid_char(codec, "\rm9vZm9v", 0);
        assert_invalid_char(codec, " \t\r\n \t\r\n", 0);
    }
    assert_invalid_char(STANDARD, "Zg =\n=", 2);

    // With the option: the four characters are skipped anywhere.
    let lenient = STANDARD.ignore_whitespace(true);
    assert_eq!(lenient.decode("Zm9v\n").unwrap(), b"foo");
    assert_eq!(lenient.decode(" Zm9v").unwrap(), b"foo");
    assert_eq!(lenient.decode("Zm 9v").unwrap(), b"foo");
    assert_eq!(lenient.decode("Zm9v\r\n").unwrap(), b"foo");
    assert_eq!(lenient.decode("\tZ\rm\n9 v\t").unwrap(), b"foo");
    assert_eq!(lenient.decode("Zm9v\nYmFy\n").unwrap(), b"foobar");
    // Also inside and before the padding.
    assert_eq!(lenient.decode("Zg =\n=").unwrap(), b"f");
    assert_eq!(lenient.decode("Zg\r\n==\r\n").unwrap(), b"f");
    assert_eq!(lenient.decode("Zm8 = ").unwrap(), b"fo");
    // Only white space: empty.
    assert_eq!(lenient.decode(" ").unwrap(), b"");
    assert_eq!(lenient.decode(" \t\r\n\n\n").unwrap(), b"");

    // Nothing else is skipped, whatever the length is.
    assert_invalid_char(lenient, "Zm9v\x0b", 4);
    assert_invalid_char(lenient, "Zm9v\x0c", 4);
    assert_invalid_char(lenient, "Zm9\x0b\n", 3);
    assert_invalid_char(lenient, "Zm9\x0c\n", 3);
    assert_invalid_char(lenient, "Zm9v\u{a0}", 4);
    assert_invalid_char(lenient, "Zm9v\u{2028}", 4);
    assert_invalid_char(lenient, "Zm9\u{2028}", 3);
    assert_invalid_char(lenient, " Zm9v\u{85}", 5);
    assert_invalid_char(lenient, "Zm9v\0\0", 4);

    // Length, padding and trailing-bit rules apply to what is left.
    assert_eq!(code_of(lenient, "Zm9v Y"), codes::BASE64_INVALID_LENGTH);
    assert_eq!(code_of(lenient, "Z g\n"), codes::BASE64_INVALID_PADDING);
    assert_eq!(code_of(lenient, "Zg = "), codes::BASE64_INVALID_PADDING);
    assert_eq!(code_of(lenient, "Z h = ="), codes::BASE64_TRAILING_BITS);
    let bare = STANDARD_NO_PAD.ignore_whitespace(true);
    assert_eq!(bare.decode("Z g\n").unwrap(), b"f");
    assert_eq!(code_of(bare, "Zg = ="), codes::BASE64_INVALID_PADDING);

    // Encoding does not change.
    assert_eq!(lenient.encode("foob").unwrap(), "Zm9vYg==");
}

#[test]
fn optional_padding() {
    // B11
    for preset in PRESETS {
        let optional = preset.decode_padding(Padding::Optional);
        assert_eq!(optional.decode("Zg").unwrap(), b"f");
        assert_eq!(optional.decode("Zg==").unwrap(), b"f");
        assert_eq!(code_of(optional, "Zg="), codes::BASE64_INVALID_PADDING);
        assert_eq!(optional.decode("Zm9v").unwrap(), b"foo");
        assert_eq!(optional.decode("Zm8").unwrap(), b"fo");
        assert_eq!(optional.decode("Zm8=").unwrap(), b"fo");
        assert_eq!(code_of(optional, "Zm8=="), codes::BASE64_INVALID_LENGTH);
        assert_eq!(code_of(optional, "Zm9v===="), codes::BASE64_INVALID_PADDING);
        // Encoding is as the preset says.
        assert_eq!(optional.encode("f").unwrap(), preset.encode("f").unwrap());
    }
    // The rule can be set back, and the other way round.
    let strict_again = STANDARD
        .decode_padding(Padding::Optional)
        .decode_padding(Padding::Required);
    assert_eq!(strict_again, STANDARD);
    let padded_reader = STANDARD_NO_PAD.decode_padding(Padding::Required);
    assert_eq!(padded_reader.decode("Zg==").unwrap(), b"f");
    assert_eq!(code_of(padded_reader, "Zg"), codes::BASE64_INVALID_PADDING);
    assert_eq!(padded_reader.encode("f").unwrap(), "Zg");
}

#[test]
fn every_byte_value_at_every_place_of_a_block() {
    // B12
    let presets: [(Base64, &[u8; 64]); 4] = [
        (STANDARD, STANDARD_ALPHABET),
        (STANDARD_NO_PAD, STANDARD_ALPHABET),
        (URL_SAFE, URL_SAFE_ALPHABET),
        (URL_SAFE_NO_PAD, URL_SAFE_ALPHABET),
    ];
    let cases = presets
        .iter()
        .flat_map(|&(preset, alphabet)| PADDINGS.map(|padding| (preset, alphabet, padding)));
    for (preset, alphabet, padding) in cases {
        let codec = preset.decode_padding(padding);
        let takes_padding = padding != Padding::Forbidden;
        for place in 0..4usize {
            for byte in 0..=255u8 {
                let mut text = *b"AAAA";
                text[place] = byte;
                let result = codec.decode(text);
                match alphabet.iter().position(|&symbol| symbol == byte) {
                    Some(value) => {
                        let group = (value as u32) << (18 - 6 * place);
                        let expected = &group.to_be_bytes()[1..];
                        assert_eq!(result.unwrap(), expected);
                    }
                    // One byte outside the alphabet makes valid text: a
                    // single `=` at the end is the padding of `AAA`.
                    None if byte == b'=' && place == 3 && takes_padding => {
                        assert_eq!(result.unwrap(), [0, 0]);
                    }
                    None if byte == b'=' && place == 3 => {
                        let error = error_of(result);
                        assert_eq!(error.code(), codes::BASE64_INVALID_PADDING);
                    }
                    None => {
                        let error = error_of(result);
                        assert_eq!(error.code(), codes::BASE64_INVALID_CHAR);
                        assert_eq!(error.position(), Some(place as u64));
                    }
                }
            }
        }
    }
}

#[test]
fn high_bytes_and_control_bytes_are_invalid() {
    // B13
    for codec in all_padding_modes() {
        for lenient in [false, true] {
            let codec = codec.ignore_whitespace(lenient);
            for byte in [0x00u8, 0x7F, 0x80, 0x81, 0xC3, 0xE2, 0xFE, 0xFF] {
                for place in 0..8usize {
                    let mut text = *b"Zm9vYmFy";
                    text[place] = byte;
                    assert_invalid_char(codec, text, place as u64);
                }
            }
        }
    }
    assert_invalid_char(STANDARD, "Zm9vé", 4);
    assert_invalid_char(STANDARD, "ééZm9v", 0);
    assert_invalid_char(STANDARD, [0xFF, 0xFF, 0xFF, 0xFF], 0);
}

#[test]
fn round_trip_for_every_length_up_to_300() {
    // B14
    let mut rng = Rng::new(common::DEFAULT_SEED);
    for len in 0..=300usize {
        let patterns: [Vec<u8>; 5] = [
            vec![0x00; len],
            vec![0xFF; len],
            (0..len).map(|i| i as u8).collect(),
            (0..len)
                .map(|i| (i as u8).wrapping_mul(0x9D) ^ 0x5A)
                .collect(),
            rng.bytes(len),
        ];
        for data in &patterns {
            for codec in PRESETS {
                let text = codec.encode(data).unwrap();
                assert_eq!(text.len(), codec.encoded_len(len).unwrap());
                assert!(text.is_ascii());
                assert_eq!(&codec.decode(&text).unwrap(), data, "length {len}");
            }
        }
    }
}

#[test]
fn encoded_len_values_and_limits() {
    // B15
    let table = [
        (0usize, 0usize, 0usize),
        (1, 4, 2),
        (2, 4, 3),
        (3, 4, 4),
        (4, 8, 6),
    ];
    for (len, padded, bare) in table {
        assert_eq!(STANDARD.encoded_len(len).unwrap(), padded);
        assert_eq!(URL_SAFE.encoded_len(len).unwrap(), padded);
        assert_eq!(STANDARD_NO_PAD.encoded_len(len).unwrap(), bare);
        assert_eq!(URL_SAFE_NO_PAD.encoded_len(len).unwrap(), bare);
    }
    for codec in PRESETS {
        let error = error_of(codec.encoded_len(usize::MAX));
        assert_eq!(error.code(), codes::ENCODING_TOO_LONG);
        assert_eq!(error.kind(), ErrorKind::LimitExceeded);
        // The decode options play no part.
        let lenient = codec
            .decode_padding(Padding::Optional)
            .ignore_whitespace(true);
        assert_eq!(
            lenient.encoded_len(5).unwrap(),
            codec.encoded_len(5).unwrap()
        );
    }
    // The largest length that fits. `usize::MAX` is 4k + 3.
    let k = usize::MAX / 4;
    let largest_padded = 3 * k;
    assert_eq!(STANDARD.encoded_len(largest_padded).unwrap(), 4 * k);
    assert_eq!(STANDARD.encoded_len(largest_padded - 1).unwrap(), 4 * k);
    assert!(STANDARD.encoded_len(largest_padded + 1).is_err());
    let largest_bare = 3 * k + 2;
    assert_eq!(
        STANDARD_NO_PAD.encoded_len(largest_bare).unwrap(),
        usize::MAX
    );
    assert_eq!(
        STANDARD_NO_PAD.encoded_len(largest_bare - 1).unwrap(),
        usize::MAX - 1
    );
    let error = error_of(STANDARD_NO_PAD.encoded_len(largest_bare + 1));
    assert_eq!(error.code(), codes::ENCODING_TOO_LONG);
    assert!(STANDARD.encoded_len(usize::MAX / 4 * 3 + 3).is_err());
}

#[test]
fn decoded_len_max_is_always_enough() {
    // B16
    for codec in PRESETS {
        assert_eq!(codec.decoded_len_max(0), 0);
        assert_eq!(codec.decoded_len_max(1), 0);
        assert_eq!(codec.decoded_len_max(2), 1);
        assert_eq!(codec.decoded_len_max(3), 2);
        assert_eq!(codec.decoded_len_max(4), 3);
        assert_eq!(codec.decoded_len_max(8), 6);
        // No overflow at the top.
        let top = codec.decoded_len_max(usize::MAX);
        assert_eq!(top, usize::MAX / 4 * 3 + 2);
        assert_eq!(codec.decoded_len_max(usize::MAX - 3), usize::MAX / 4 * 3);
    }
    // Never less than the real size, for valid text with and without
    // padding and white space.
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 16);
    for case in 0..common::DEFAULT_CASES {
        let data = rng.byte_string();
        for codec in PRESETS {
            let text = codec.encode(&data).unwrap();
            assert!(
                codec.decoded_len_max(text.len()) >= data.len(),
                "case {case}"
            );
            // The bound is tight: at most two bytes more than needed.
            assert!(codec.decoded_len_max(text.len()) <= data.len() + 2);
            let mut spaced = text.into_bytes();
            for _ in 0..rng.range(0, 3) {
                spaced = common::mutate::add_whitespace(&mut rng, &spaced);
            }
            let lenient = codec.ignore_whitespace(true);
            assert_eq!(lenient.decode(&spaced).unwrap(), data);
            assert!(lenient.decoded_len_max(spaced.len()) >= data.len());
        }
    }
}

#[test]
fn into_buffers() {
    // B17
    for codec in PRESETS {
        let data = b"foob";
        let text = codec.encode(data).unwrap();
        let n = text.len();

        // Encoding: exact, one short, larger.
        let mut exact = vec![0x55u8; n];
        assert_eq!(codec.encode_into(data, &mut exact).unwrap(), text);
        let mut short = vec![0x55u8; n - 1];
        let error = error_of(codec.encode_into(data, &mut short));
        assert_eq!(error.code(), codes::ENCODING_BUFFER_TOO_SMALL);
        assert_eq!(error.kind(), ErrorKind::InvalidArgument);
        assert_eq!(error.attr("needed"), Some(&Attr::from(n)));
        assert_eq!(error.attr("got"), Some(&Attr::from(n - 1)));
        assert_eq!(short, vec![0x55u8; n - 1], "nothing is written");
        let mut large = vec![0x55u8; n + 3];
        assert_eq!(codec.encode_into(data, &mut large).unwrap(), text);
        assert_eq!(&large[..n], text.as_bytes());
        assert_eq!(&large[n..], [0x55u8; 3]);

        // Decoding: exact, one short, larger.
        let mut exact = [0x55u8; 4];
        assert_eq!(
            codec.decode_into(text.as_bytes(), &mut exact).unwrap(),
            data
        );
        let mut short = [0x55u8; 3];
        let error = error_of(codec.decode_into(text.as_bytes(), &mut short));
        assert_eq!(error.code(), codes::ENCODING_BUFFER_TOO_SMALL);
        assert_eq!(error.attr("needed"), Some(&Attr::from(4usize)));
        assert_eq!(error.attr("got"), Some(&Attr::from(3usize)));
        assert_eq!(short, [0u8; 3]);
        let mut large = [0x55u8; 7];
        assert_eq!(
            codec.decode_into(text.as_bytes(), &mut large).unwrap(),
            data
        );
        assert_eq!(&large[..4], data);
        assert_eq!(&large[4..], [0x55u8; 3]);

        // Empty buffer with empty input.
        let mut none = [0u8; 0];
        assert_eq!(codec.encode_into(b"", &mut none).unwrap(), "");
        assert_eq!(codec.decode_into(b"", &mut none).unwrap(), b"");
        // Empty buffer with input.
        assert!(codec.encode_into(b"f", &mut none).is_err());
        assert!(codec.decode_into(b"Zm9v", &mut none).is_err());
    }

    // The buffer is zero after each kind of decode error, also past the
    // part the text would have filled.
    let failing: [(Base64, &[u8], &str); 6] = [
        (STANDARD, b"Zm9vYmF!", codes::BASE64_INVALID_CHAR),
        (STANDARD, b"Zm9vYmFyZ", codes::BASE64_INVALID_LENGTH),
        (STANDARD, b"Zm9vYmE", codes::BASE64_INVALID_PADDING),
        (STANDARD_NO_PAD, b"Zm9vYmE=", codes::BASE64_INVALID_PADDING),
        (STANDARD, b"Zm9vYmF=", codes::BASE64_TRAILING_BITS),
        (URL_SAFE, b"Zm9vYm+/", codes::BASE64_INVALID_CHAR),
    ];
    for (codec, text, code) in failing {
        let mut buf = [0x55u8; 16];
        let error = error_of(codec.decode_into(text, &mut buf));
        assert_eq!(error.code(), code);
        assert_eq!(buf, [0u8; 16], "{code}");
    }

    // The exact size is the real one, not the upper bound.
    let mut one = [0x55u8; 1];
    assert_eq!(STANDARD.decode_into(b"Zg==", &mut one).unwrap(), b"f");
    assert_eq!(STANDARD.decoded_len_max(4), 3);
    let lenient = STANDARD.ignore_whitespace(true);
    assert_eq!(lenient.decode_into(b" Z g = = ", &mut one).unwrap(), b"f");
}

/// Encodes and decodes `len` random bytes with `STANDARD`.
fn large_round_trip(len: usize) {
    let mut data = vec![0u8; len];
    Rng::new(common::DEFAULT_SEED).fill(&mut data);
    let text = STANDARD.encode(&data).unwrap();
    assert_eq!(text.len(), STANDARD.encoded_len(len).unwrap());
    let back = STANDARD.decode(&text).unwrap();
    assert!(back == data);
}

#[test]
fn eight_mebibytes_round_trip() {
    // B18: the size that runs every time. The full size is the next test.
    large_round_trip(8 << 20);
}

#[test]
#[ignore = "slow in a debug build (about 12 seconds); run with --ignored"]
fn sixty_four_mebibytes_round_trip() {
    // B18
    large_round_trip(64 << 20);
}

#[test]
fn every_kind_of_input_is_taken() {
    // B19
    let expected = b"foob";
    let text_str: &str = "Zm9vYg==";
    let text_string: String = text_str.to_string();
    let text_slice: &[u8] = text_str.as_bytes();
    let text_vec: Vec<u8> = text_slice.to_vec();
    let text_array: [u8; 8] = *b"Zm9vYg==";
    assert_eq!(base64::decode(text_str).unwrap(), expected);
    assert_eq!(base64::decode(&text_string).unwrap(), expected);
    assert_eq!(base64::decode(text_string.clone()).unwrap(), expected);
    assert_eq!(base64::decode(text_slice).unwrap(), expected);
    assert_eq!(base64::decode(&text_vec).unwrap(), expected);
    assert_eq!(base64::decode(text_vec.clone()).unwrap(), expected);
    assert_eq!(base64::decode(text_array).unwrap(), expected);
    assert_eq!(STANDARD.decode(text_string).unwrap(), expected);
    assert_eq!(STANDARD.decode(text_vec).unwrap(), expected);

    let data_str: &str = "foob";
    let data_string: String = data_str.to_string();
    let data_slice: &[u8] = data_str.as_bytes();
    let data_vec: Vec<u8> = data_slice.to_vec();
    let data_array: [u8; 4] = *b"foob";
    assert_eq!(base64::encode(data_str).unwrap(), text_str);
    assert_eq!(base64::encode(&data_string).unwrap(), text_str);
    assert_eq!(base64::encode(data_string.clone()).unwrap(), text_str);
    assert_eq!(base64::encode(data_slice).unwrap(), text_str);
    assert_eq!(base64::encode(&data_vec).unwrap(), text_str);
    assert_eq!(base64::encode(data_vec.clone()).unwrap(), text_str);
    assert_eq!(base64::encode(data_array).unwrap(), text_str);
    assert_eq!(STANDARD.encode(data_string).unwrap(), text_str);
    assert_eq!(STANDARD.encode(data_vec).unwrap(), text_str);
}

#[test]
fn an_error_never_holds_the_input() {
    // B20
    let marker = [0x01, b'S', b'E', b'C'];
    let mut text = b"Zm9v".to_vec();
    text.extend_from_slice(&marker);
    let mut texts = vec![text];
    // The marker in front of each other kind of failure.
    for tail in ["Zm9vY", "Zh==", "Zg="] {
        let mut text = b"SECSECSE".to_vec();
        text.extend_from_slice(tail.as_bytes());
        texts.push(text);
    }
    for text in &texts {
        for codec in all_padding_modes() {
            let Err(error) = codec.decode(text) else {
                continue;
            };
            let attrs: Vec<_> = error.attrs().collect();
            let shown = format!("{error} {error:?} {} {attrs:?}", error.report());
            assert!(!shown.contains("SEC"), "{shown}");
            assert!(!shown.contains('\u{1}'), "{shown}");
            assert!(!shown.contains("\\u{1}"), "{shown}");
            // Nothing but the position is kept.
            assert!(attrs.iter().all(|(key, _)| *key == "position"));
            assert!(error.contexts().next().is_none());
            assert!(std::error::Error::source(&error).is_none());
        }
    }
    let error = error_of(STANDARD.decode(&texts[0]));
    assert_eq!(error.code(), codes::BASE64_INVALID_CHAR);
    assert_eq!(error.position(), Some(4));
    assert_eq!(error.attr("position"), Some(&Attr::from(4u64)));
}

#[test]
fn presets_and_options_are_const_values() {
    const PEM: Base64 = STANDARD.ignore_whitespace(true);
    const JWT: Base64 = URL_SAFE_NO_PAD.decode_padding(Padding::Forbidden);
    assert_eq!(JWT, URL_SAFE_NO_PAD);
    assert_ne!(PEM, STANDARD);
    assert_eq!(PEM.ignore_whitespace(false), STANDARD);
    assert_eq!(PRESETS.len(), 4);
    for (index, a) in PRESETS.iter().enumerate() {
        for b in &PRESETS[index + 1..] {
            assert_ne!(a, b);
        }
    }
    assert!(format!("{STANDARD:?}").starts_with("Base64"));
}

/// For each pair of rules: a text that breaks both, the code of the
/// rule that comes first, a text that breaks only the second, and its
/// code. All for `STANDARD` (padding required).
const TWO_RULES: [(&str, &str, &str, &str, &str); 6] = [
    (
        "character and length",
        "Zm9v!",
        codes::BASE64_INVALID_CHAR,
        "Zm9vY",
        codes::BASE64_INVALID_LENGTH,
    ),
    (
        "character and padding",
        "Z!",
        codes::BASE64_INVALID_CHAR,
        "Zg",
        codes::BASE64_INVALID_PADDING,
    ),
    (
        "character and bits",
        "!h==",
        codes::BASE64_INVALID_CHAR,
        "Zh==",
        codes::BASE64_TRAILING_BITS,
    ),
    (
        "length and padding",
        "Zg===",
        codes::BASE64_INVALID_LENGTH,
        "Zg=",
        codes::BASE64_INVALID_PADDING,
    ),
    (
        "length and bits",
        "Zh===",
        codes::BASE64_INVALID_LENGTH,
        "Zh==",
        codes::BASE64_TRAILING_BITS,
    ),
    (
        "padding and bits",
        "Zh",
        codes::BASE64_INVALID_PADDING,
        "Zh==",
        codes::BASE64_TRAILING_BITS,
    ),
];

#[test]
fn two_rules_broken_at_once() {
    // B6 and B10: every pair of rules, so that the order (character,
    // length, padding, bits) is pinned by tests and not only by the
    // documents.
    for (pair, both, first, alone, second) in TWO_RULES {
        assert_eq!(code_of(STANDARD, both), first, "{pair}");
        assert_eq!(code_of(STANDARD, alone), second, "{pair}");
        assert_eq!(code_of(URL_SAFE, both), first, "{pair}");
        assert_eq!(code_of(URL_SAFE, alone), second, "{pair}");
        // The fifth rule, the room in the buffer of `decode_into`, comes
        // after all of them: no size of buffer changes the error of bad
        // text. The buffer is zero afterwards.
        for (text, code) in [(both, first), (alone, second)] {
            for size in [0usize, 1, 3, 64] {
                let mut buf = vec![0xEEu8; size];
                let error = error_of(STANDARD.decode_into(text.as_bytes(), &mut buf));
                assert_eq!(error.code(), code, "{pair} {size}");
                assert_eq!(buf, vec![0u8; size], "{pair} {size}");
            }
        }
    }
    // Only valid text is told that its buffer is too small.
    let mut none = [0u8; 0];
    let error = error_of(STANDARD.decode_into(b"Zg==", &mut none));
    assert_eq!(error.code(), codes::ENCODING_BUFFER_TOO_SMALL);
    // A misplaced `=` is a bad character, and so it wins over a bad
    // length too (B7).
    assert_invalid_char(STANDARD, "Z=9vY", 1);
    assert_invalid_char(STANDARD, "Zg==Z", 2);
}

#[test]
fn a_padding_rule_set_against_the_encoder() {
    // Review finding A5: `decode_padding` changes the decoder only. This
    // pins, for every preset and every rule, whether the codec reads the
    // text it writes itself.
    for preset in PRESETS {
        let pads = preset == STANDARD || preset == URL_SAFE;
        for padding in PADDINGS {
            let codec = preset.decode_padding(padding);
            for len in 0..=9usize {
                let data = vec![0xA7u8; len];
                let text = codec.encode(&data).unwrap();
                // The encoder did not change.
                assert_eq!(text, preset.encode(&data).unwrap());
                let text_has_padding = pads && len % 3 != 0;
                let text_would_need_padding = len % 3 != 0;
                let reads_own_output = match padding {
                    Padding::Optional => true,
                    Padding::Required => pads || !text_would_need_padding,
                    Padding::Forbidden => !text_has_padding,
                    _ => unreachable!("a padding rule this test does not know"),
                };
                if reads_own_output {
                    assert_eq!(codec.decode(&text).unwrap(), data, "{codec:?} {len}");
                } else {
                    assert_eq!(
                        code_of(codec, &text),
                        codes::BASE64_INVALID_PADDING,
                        "{codec:?} {len}"
                    );
                }
            }
        }
    }
    // The four cases of the documents, by name.
    let refuses = [
        STANDARD.decode_padding(Padding::Forbidden),
        URL_SAFE.decode_padding(Padding::Forbidden),
        STANDARD_NO_PAD.decode_padding(Padding::Required),
        URL_SAFE_NO_PAD.decode_padding(Padding::Required),
    ];
    for codec in refuses {
        let text = codec.encode("f").unwrap();
        assert_eq!(code_of(codec, &text), codes::BASE64_INVALID_PADDING);
        // `Optional` is the way to read both forms.
        let both = codec.decode_padding(Padding::Optional);
        assert_eq!(both.decode(&text).unwrap(), b"f");
        assert_eq!(both.decode("Zg").unwrap(), b"f");
        assert_eq!(both.decode("Zg==").unwrap(), b"f");
    }
}
