// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Property tests of `hex` and `base64`: properties 1 to 4 of section
//! 8.4 of the proposal, threat T11 (one text for each byte string), T12
//! (lengths), T13 (never a panic) and T15 (no data left in a buffer).
//!
//! The library is compared with plain reference code written here, with
//! tables and branches, which is what the library must not use itself.

mod common;

use common::{Rng, mutate};
use xbase::base64::{self, Base64, Padding};
use xbase::error::codes;
use xbase::hex::{self, Hex};

const HEX_PRESETS: [Hex; 3] = [hex::LOWER, hex::UPPER, hex::ANY_CASE];

const STANDARD_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL_SAFE_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// A base64 preset with what the reference code needs to know about it.
#[derive(Clone, Copy)]
struct Preset {
    codec: Base64,
    alphabet: &'static [u8; 64],
    padded: bool,
}

const BASE64_PRESETS: [Preset; 4] = [
    Preset {
        codec: base64::STANDARD,
        alphabet: STANDARD_ALPHABET,
        padded: true,
    },
    Preset {
        codec: base64::STANDARD_NO_PAD,
        alphabet: STANDARD_ALPHABET,
        padded: false,
    },
    Preset {
        codec: base64::URL_SAFE,
        alphabet: URL_SAFE_ALPHABET,
        padded: true,
    },
    Preset {
        codec: base64::URL_SAFE_NO_PAD,
        alphabet: URL_SAFE_ALPHABET,
        padded: false,
    },
];

/// The codes a decoder of each module may return.
const HEX_DECODE_CODES: [&str; 2] = [codes::HEX_ODD_LENGTH, codes::HEX_INVALID_CHAR];
const BASE64_DECODE_CODES: [&str; 4] = [
    codes::BASE64_INVALID_LENGTH,
    codes::BASE64_INVALID_CHAR,
    codes::BASE64_INVALID_PADDING,
    codes::BASE64_TRAILING_BITS,
];

// ---------------------------------------------------------------------
// Reference code: plain tables and branches.
// ---------------------------------------------------------------------

/// Value of each byte in an alphabet, or 0xFF.
fn value_table(alphabet: &[u8]) -> [u8; 256] {
    let mut table = [0xFFu8; 256];
    for (value, &symbol) in alphabet.iter().enumerate() {
        table[symbol as usize] = value as u8;
    }
    table
}

fn reference_base64_encode(preset: Preset, data: &[u8]) -> String {
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let group = u32::from_be_bytes([0, b[0], b[1], b[2]]);
        let symbols = chunk.len() + 1;
        for place in 0..4 {
            if place < symbols {
                let value = (group >> (18 - 6 * place)) & 0x3F;
                out.push(char::from(preset.alphabet[value as usize]));
            } else if preset.padded {
                out.push('=');
            }
        }
    }
    out
}

/// Strict decoding: `None` for everything but the one canonical text.
/// At most `out.len()` bytes; the callers give enough room.
fn reference_base64_decode<'a>(
    preset: Preset,
    table: &[u8; 256],
    text: &[u8],
    out: &'a mut [u8],
) -> Option<&'a [u8]> {
    let data = if preset.padded {
        if text.len() % 4 != 0 {
            return None;
        }
        let padding = text.iter().rev().take_while(|&&c| c == b'=').count();
        if padding > 2 {
            return None;
        }
        &text[..text.len() - padding]
    } else {
        text
    };
    if data.len() % 4 == 1 {
        return None;
    }
    let mut written = 0;
    for chunk in data.chunks(4) {
        let mut group = 0u32;
        for &c in chunk {
            let value = table[c as usize];
            if value == 0xFF {
                return None;
            }
            group = (group << 6) | u32::from(value);
        }
        group <<= 6 * (4 - chunk.len());
        let bytes = group.to_be_bytes();
        let count = chunk.len() - 1;
        if bytes[1 + count..].iter().any(|&b| b != 0) {
            return None;
        }
        out[written..written + count].copy_from_slice(&bytes[1..1 + count]);
        written += count;
    }
    Some(&out[..written])
}

fn reference_hex_encode(data: &[u8], upper: bool) -> String {
    let digits: &[u8; 16] = if upper {
        b"0123456789ABCDEF"
    } else {
        b"0123456789abcdef"
    };
    let mut out = String::new();
    for &byte in data {
        out.push(char::from(digits[(byte >> 4) as usize]));
        out.push(char::from(digits[(byte & 15) as usize]));
    }
    out
}

/// The digits each hex preset reads, and whether it writes upper case.
fn hex_reference(preset: Hex) -> (&'static [u8], bool) {
    if preset == hex::LOWER {
        (b"0123456789abcdef", false)
    } else if preset == hex::UPPER {
        (b"0123456789ABCDEF", true)
    } else {
        (b"0123456789abcdefABCDEF", false)
    }
}

fn reference_hex_decode(preset: Hex, text: &[u8]) -> Option<Vec<u8>> {
    let (digits, _) = hex_reference(preset);
    if text.len() % 2 != 0 {
        return None;
    }
    let value = |c: u8| {
        let place = digits.iter().position(|&d| d == c)?;
        // Places 16 to 21 are `A` to `F` of the preset that reads both.
        let value = if place >= 16 { place - 6 } else { place };
        Some(value as u8)
    };
    text.chunks(2)
        .map(|pair| Some((value(pair[0])? << 4) | value(pair[1])?))
        .collect()
}

/// Calls `visit` with every text of `min_len` to `max_len` symbols.
fn for_every_text(symbols: &[u8], min_len: usize, max_len: usize, mut visit: impl FnMut(&[u8])) {
    for len in min_len..=max_len {
        let mut places = vec![0usize; len];
        let mut text = vec![symbols[0]; len];
        'texts: loop {
            visit(&text);
            let mut at = len;
            loop {
                if at == 0 {
                    break 'texts;
                }
                at -= 1;
                places[at] += 1;
                if places[at] < symbols.len() {
                    text[at] = symbols[places[at]];
                    break;
                }
                places[at] = 0;
                text[at] = symbols[0];
            }
        }
    }
}

// ---------------------------------------------------------------------
// Property 1: decode(encode(x)) == x, every preset.
// ---------------------------------------------------------------------

#[test]
fn hex_round_trip() {
    let mut rng = Rng::new(common::DEFAULT_SEED);
    for case in 0..common::DEFAULT_CASES {
        let data = rng.byte_string();
        for preset in HEX_PRESETS {
            let (_, upper) = hex_reference(preset);
            let text = preset.encode(&data).unwrap();
            assert_eq!(text, reference_hex_encode(&data, upper), "case {case}");
            assert_eq!(preset.decode(&text).unwrap(), data, "case {case}");
            // The other strict preset reads it only when no letter is in it.
            let other = if upper { hex::LOWER } else { hex::UPPER };
            let has_letter = text.bytes().any(|c| c.is_ascii_alphabetic());
            assert_eq!(other.decode(&text).is_err(), has_letter);
            assert_eq!(hex::decode(&text).unwrap(), data);
        }
        assert_eq!(hex::display(&data).to_string(), hex::encode(&data).unwrap());
    }
}

#[test]
fn hex_round_trip_for_every_short_length() {
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 1);
    for len in 0..=300usize {
        let data = rng.bytes(len);
        for preset in HEX_PRESETS {
            let text = preset.encode(&data).unwrap();
            assert_eq!(text.len(), 2 * len);
            assert_eq!(preset.decode(&text).unwrap(), data);
        }
    }
}

#[test]
fn base64_round_trip() {
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 2);
    for case in 0..common::DEFAULT_CASES {
        let data = rng.byte_string();
        for preset in BASE64_PRESETS {
            let text = preset.codec.encode(&data).unwrap();
            assert_eq!(text, reference_base64_encode(preset, &data), "case {case}");
            assert_eq!(preset.codec.decode(&text).unwrap(), data, "case {case}");
            // Every lenient option still reads canonical text.
            let lenient = preset
                .codec
                .decode_padding(Padding::Optional)
                .ignore_whitespace(true);
            assert_eq!(lenient.decode(&text).unwrap(), data);
            // And reads it without its padding, and with white space.
            let bare = text.trim_end_matches('=');
            assert_eq!(lenient.decode(bare).unwrap(), data);
            let spaced = mutate::add_whitespace(&mut rng, text.as_bytes());
            assert_eq!(lenient.decode(&spaced).unwrap(), data);
            // A strict preset refuses both changes.
            assert!(preset.codec.decode(&spaced).is_err());
            if bare.len() != text.len() {
                assert!(preset.codec.decode(bare).is_err());
            }
        }
    }
}

// ---------------------------------------------------------------------
// Property 2 and T11: one text for each byte string.
// ---------------------------------------------------------------------

/// The 70 symbols of the exhaustive test: both alphabets (66 symbols),
/// the padding character, two kinds of white space and a high byte.
fn seventy_symbols() -> Vec<u8> {
    let mut symbols = STANDARD_ALPHABET.to_vec();
    symbols.extend_from_slice(b"-_= \n\x80");
    assert_eq!(symbols.len(), 70);
    symbols
}

/// 32 of the 70 symbols, for the texts of four characters in the test
/// that runs every time: the six symbols outside the standard alphabet,
/// `+` and `/`, and 24 more that hold every pattern of the low four
/// bits and both ends of each range of the alphabet.
fn thirty_two_symbols() -> Vec<u8> {
    let mut symbols = b"-_= \n\x80+/".to_vec();
    // Values 0 to 16, 25, 26, 32, 48, 51, 52 and 61.
    symbols.extend_from_slice(b"ABCDEFGHIJKLMNOPQZagwz09");
    assert_eq!(symbols.len(), 32);
    let all = seventy_symbols();
    assert!(symbols.iter().all(|symbol| all.contains(symbol)));
    symbols
}

/// For every text of `min_len` to `max_len` symbols: the preset decodes
/// it exactly when the reference does, to the same bytes, and then the
/// encoder gives the text back. Returns how many texts there were and
/// how many were accepted.
fn base64_canonical_only(
    preset: Preset,
    symbols: &[u8],
    min_len: usize,
    max_len: usize,
) -> (u64, u64) {
    let table = value_table(preset.alphabet);
    let mut accepted = 0u64;
    let mut total = 0u64;
    for_every_text(symbols, min_len, max_len, |text| {
        total += 1;
        let mut buf = [0x55u8; 3];
        let mut reference_buf = [0u8; 3];
        let mut text_buf = [0u8; 4];
        let expected = reference_base64_decode(preset, &table, text, &mut reference_buf);
        match preset.codec.decode_into(text, &mut buf) {
            Ok(bytes) => {
                assert_eq!(Some(bytes), expected, "text {text:?}");
                let again = preset.codec.encode_into(bytes, &mut text_buf).unwrap();
                assert_eq!(again.as_bytes(), text, "text {text:?}");
                accepted += 1;
            }
            Err(error) => {
                assert_eq!(expected, None, "text {text:?}");
                assert!(BASE64_DECODE_CODES.contains(&error.code()));
                assert_eq!(buf, [0u8; 3], "text {text:?}");
            }
        }
    });
    (total, accepted)
}

/// The test that runs every time: every text of up to three of the 70
/// symbols, and every text of four of the 32 symbols.
fn base64_canonical_only_quick(preset: Preset) {
    let (total, accepted) = base64_canonical_only(preset, &seventy_symbols(), 0, 3);
    assert_eq!(total, 1 + 70 + 70 * 70 + 70 * 70 * 70);
    // Padded text is never shorter than four characters.
    let expected = if preset.padded { 1 } else { 1 + 256 + 65_536 };
    assert_eq!(accepted, expected);

    let (total, accepted) = base64_canonical_only(preset, &thirty_two_symbols(), 4, 4);
    assert_eq!(total, 32 * 32 * 32 * 32);
    assert!(accepted > 0 && accepted < total);
}

/// T11 in full: every text of up to four of the 70 symbols, 24 million
/// of them. About 25 seconds for each preset in a debug build.
fn base64_canonical_only_full(preset: Preset) {
    let (total, accepted) = base64_canonical_only(preset, &seventy_symbols(), 0, 4);
    assert_eq!(total, 1 + 70 + 70 * 70 + 70 * 70 * 70 + 70 * 70 * 70 * 70);
    // One text for each byte string of 0 to 3 bytes.
    assert_eq!(accepted, 1 + 256 + 65_536 + 16_777_216);
}

#[test]
fn base64_standard_accepts_only_canonical_text() {
    base64_canonical_only_quick(BASE64_PRESETS[0]);
}

#[test]
fn base64_standard_no_pad_accepts_only_canonical_text() {
    base64_canonical_only_quick(BASE64_PRESETS[1]);
}

#[test]
fn base64_url_safe_accepts_only_canonical_text() {
    base64_canonical_only_quick(BASE64_PRESETS[2]);
}

#[test]
fn base64_url_safe_no_pad_accepts_only_canonical_text() {
    base64_canonical_only_quick(BASE64_PRESETS[3]);
}

#[test]
#[ignore = "24 million texts, slow in a debug build; run with --ignored"]
fn base64_standard_accepts_only_canonical_text_full() {
    base64_canonical_only_full(BASE64_PRESETS[0]);
}

#[test]
#[ignore = "24 million texts, slow in a debug build; run with --ignored"]
fn base64_standard_no_pad_accepts_only_canonical_text_full() {
    base64_canonical_only_full(BASE64_PRESETS[1]);
}

#[test]
#[ignore = "24 million texts, slow in a debug build; run with --ignored"]
fn base64_url_safe_accepts_only_canonical_text_full() {
    base64_canonical_only_full(BASE64_PRESETS[2]);
}

#[test]
#[ignore = "24 million texts, slow in a debug build; run with --ignored"]
fn base64_url_safe_no_pad_accepts_only_canonical_text_full() {
    base64_canonical_only_full(BASE64_PRESETS[3]);
}

#[test]
fn hex_accepts_only_canonical_text() {
    // Every text of up to four symbols over the 22 digits, the six
    // characters right next to the ranges, a space and a high byte.
    let symbols = b"0123456789abcdefABCDEF/:@G`g \x80";
    assert_eq!(symbols.len(), 30);
    for preset in HEX_PRESETS {
        let (_, upper) = hex_reference(preset);
        let mut accepted = 0u64;
        for_every_text(symbols, 0, 4, |text| {
            let expected = reference_hex_decode(preset, text);
            let mut buf = [0x55u8; 2];
            match preset.decode_into(text, &mut buf) {
                Ok(bytes) => {
                    assert_eq!(Some(bytes), expected.as_deref(), "text {text:?}");
                    let again = preset.encode(bytes).unwrap();
                    if preset == hex::ANY_CASE {
                        // The one named exception: case is not kept.
                        assert!(again.as_bytes().eq_ignore_ascii_case(text));
                    } else {
                        assert_eq!(again.as_bytes(), text);
                    }
                    assert_eq!(again, reference_hex_encode(bytes, upper));
                    accepted += 1;
                }
                Err(error) => {
                    assert_eq!(expected, None, "text {text:?}");
                    assert!(HEX_DECODE_CODES.contains(&error.code()));
                    assert_eq!(buf, [0u8; 2]);
                }
            }
        });
        let digits: u64 = if preset == hex::ANY_CASE { 22 } else { 16 };
        assert_eq!(accepted, 1 + digits.pow(2) + digits.pow(4));
    }
}

#[test]
fn base64_ok_on_mutated_text_means_canonical() {
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 3);
    let tables = BASE64_PRESETS.map(|preset| value_table(preset.alphabet));
    let mut accepted = 0u32;
    for case in 0..common::DEFAULT_CASES {
        let data = rng.byte_string();
        for (preset, table) in BASE64_PRESETS.iter().zip(&tables) {
            let valid = preset.codec.encode(&data).unwrap();
            let mut text = mutate::any(&mut rng, valid.as_bytes());
            if rng.one_in(4) {
                text = mutate::any(&mut rng, &text);
            }
            let mut reference_buf = vec![0u8; text.len()];
            let expected = reference_base64_decode(*preset, table, &text, &mut reference_buf);
            match preset.codec.decode(&text) {
                Ok(bytes) => {
                    assert_eq!(Some(&bytes[..]), expected, "case {case}");
                    let again = preset.codec.encode(&bytes).unwrap();
                    assert_eq!(again.as_bytes(), text, "case {case}");
                    accepted += 1;
                }
                Err(error) => {
                    assert_eq!(expected, None, "case {case}: {text:?}");
                    assert!(BASE64_DECODE_CODES.contains(&error.code()));
                }
            }
        }
    }
    // Some changes give another valid text (a changed data character).
    assert!(accepted > 100, "{accepted}");
}

#[test]
fn hex_ok_on_mutated_text_means_canonical() {
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 4);
    for case in 0..common::DEFAULT_CASES {
        let data = rng.byte_string();
        for preset in HEX_PRESETS {
            let valid = preset.encode(&data).unwrap();
            let text = mutate::any(&mut rng, valid.as_bytes());
            let expected = reference_hex_decode(preset, &text);
            match preset.decode(&text) {
                Ok(bytes) => {
                    assert_eq!(Some(&bytes), expected.as_ref(), "case {case}");
                    let again = preset.encode(&bytes).unwrap();
                    if preset == hex::ANY_CASE {
                        assert!(again.as_bytes().eq_ignore_ascii_case(&text));
                    } else {
                        assert_eq!(again.as_bytes(), text, "case {case}");
                    }
                }
                Err(error) => {
                    assert_eq!(expected, None, "case {case}: {text:?}");
                    assert!(HEX_DECODE_CODES.contains(&error.code()));
                }
            }
        }
    }
}

#[test]
fn error_positions_point_at_the_first_bad_character() {
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 5);
    for case in 0..common::DEFAULT_CASES {
        // Whole blocks of valid text, then one to three bad bytes put in
        // place of characters, so the length rules stay satisfied.
        let blocks = rng.range(1, 12);
        let mut bad_places: Vec<usize> = (0..rng.range(1, 3))
            .map(|_| rng.range(0, blocks * 4 - 1))
            .collect();
        bad_places.sort_unstable();
        let first = bad_places[0] as u64;

        let mut text = rng.ascii_from(STANDARD_ALPHABET, blocks * 4).into_bytes();
        for &place in &bad_places {
            text[place] = *rng.pick(&[b'=', b'*', b' ', b'\n', 0x00, 0x7F, 0x80, 0xFF, b'-']);
        }
        // An `=` is padding, not a bad character, when only `=` follow it.
        text.push(b'A');
        text.extend_from_slice(b"AAA");
        let error = base64::decode(&text).unwrap_err();
        assert_eq!(error.code(), codes::BASE64_INVALID_CHAR, "case {case}");
        assert_eq!(error.position(), Some(first), "case {case}: {text:?}");

        let mut text = rng.ascii_from(b"0123456789abcdef", blocks * 4).into_bytes();
        for &place in &bad_places {
            text[place] = *rng.pick(&[b'g', b'G', b' ', b'\n', 0x00, 0x7F, 0x80, 0xFF, b'x']);
        }
        let error = hex::LOWER.decode(&text).unwrap_err();
        assert_eq!(error.code(), codes::HEX_INVALID_CHAR, "case {case}");
        assert_eq!(error.position(), Some(first), "case {case}: {text:?}");
    }
}

// ---------------------------------------------------------------------
// Property 3: the `_into` forms agree with the allocating forms, and
// the length functions with the real lengths.
// ---------------------------------------------------------------------

#[test]
fn into_forms_and_length_functions_agree() {
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 6);
    for case in 0..common::DEFAULT_CASES {
        let data = rng.byte_string();
        let spare = rng.range(0, 5);

        for preset in HEX_PRESETS {
            let text = preset.encode(&data).unwrap();
            assert_eq!(text.len(), hex::encoded_len(data.len()).unwrap());
            assert_eq!(hex::decoded_len(text.len()).unwrap(), data.len());

            let mut out = vec![0xA5u8; text.len() + spare];
            let written = preset.encode_into(&data, &mut out).unwrap();
            assert_eq!(written, text, "case {case}");
            assert!(out[text.len()..].iter().all(|&b| b == 0xA5));

            let mut out = vec![0xA5u8; data.len() + spare];
            let written = preset.decode_into(text.as_bytes(), &mut out).unwrap();
            assert_eq!(written, data, "case {case}");
            assert!(out[data.len()..].iter().all(|&b| b == 0xA5));
        }

        for preset in BASE64_PRESETS {
            let codec = preset.codec;
            let text = codec.encode(&data).unwrap();
            assert_eq!(text.len(), codec.encoded_len(data.len()).unwrap());
            assert!(codec.decoded_len_max(text.len()) >= data.len());

            let mut out = vec![0xA5u8; text.len() + spare];
            let written = codec.encode_into(&data, &mut out).unwrap();
            assert_eq!(written, text, "case {case}");
            assert!(out[text.len()..].iter().all(|&b| b == 0xA5));

            // The exact size is enough, and so is the upper bound.
            for room in [data.len(), codec.decoded_len_max(text.len()) + spare] {
                let mut out = vec![0xA5u8; room];
                let written = codec.decode_into(text.as_bytes(), &mut out).unwrap();
                assert_eq!(written, data, "case {case}");
                assert!(out[data.len()..].iter().all(|&b| b == 0xA5));
            }

            // One byte short: an error either way, and no data left.
            if !data.is_empty() {
                let mut out = vec![0xA5u8; text.len() - 1];
                let error = codec.encode_into(&data, &mut out).unwrap_err();
                assert_eq!(error.code(), codes::ENCODING_BUFFER_TOO_SMALL);
                assert!(out.iter().all(|&b| b == 0xA5));
                let mut out = vec![0xA5u8; data.len() - 1];
                let error = codec.decode_into(text.as_bytes(), &mut out).unwrap_err();
                assert_eq!(error.code(), codes::ENCODING_BUFFER_TOO_SMALL);
                assert!(out.iter().all(|&b| b == 0));
            }
        }
    }
}

#[test]
fn into_forms_agree_on_broken_text_too() {
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 7);
    for case in 0..common::DEFAULT_CASES {
        let data = rng.byte_string();
        for preset in BASE64_PRESETS {
            let lenient = preset
                .codec
                .decode_padding(*rng.pick(&[
                    Padding::Required,
                    Padding::Forbidden,
                    Padding::Optional,
                ]))
                .ignore_whitespace(rng.bool());
            let valid = preset.codec.encode(&data).unwrap();
            let text = mutate::any(&mut rng, valid.as_bytes());
            let mut out = vec![0xA5u8; lenient.decoded_len_max(text.len()) + 2];
            let allocated = lenient.decode(&text);
            match lenient.decode_into(&text, &mut out) {
                Ok(written) => assert_eq!(written, allocated.unwrap(), "case {case}"),
                Err(error) => {
                    let other = allocated.unwrap_err();
                    assert_eq!(error.code(), other.code(), "case {case}");
                    assert_eq!(error.position(), other.position(), "case {case}");
                    assert!(out.iter().all(|&b| b == 0), "case {case}");
                }
            }
        }
        for preset in HEX_PRESETS {
            let valid = preset.encode(&data).unwrap();
            let text = mutate::any(&mut rng, valid.as_bytes());
            let mut out = vec![0xA5u8; text.len() / 2 + 2];
            let allocated = preset.decode(&text);
            match preset.decode_into(&text, &mut out) {
                Ok(written) => assert_eq!(written, allocated.unwrap(), "case {case}"),
                Err(error) => {
                    let other = allocated.unwrap_err();
                    assert_eq!(error.code(), other.code(), "case {case}");
                    assert_eq!(error.position(), other.position(), "case {case}");
                    assert!(out.iter().all(|&b| b == 0), "case {case}");
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// Property 4: the arithmetic mapping equals a plain table.
// ---------------------------------------------------------------------

#[test]
fn base64_mapping_equals_the_table_for_all_256_bytes() {
    for preset in BASE64_PRESETS {
        let table = value_table(preset.alphabet);
        // Character to value: each byte as the first and as the last
        // character of a block.
        for byte in 0..=255u8 {
            let value = table[byte as usize];
            let first = preset.codec.decode([byte, b'A', b'A', b'A']);
            let last = preset.codec.decode([b'A', b'A', b'A', byte]);
            if value == 0xFF {
                assert_eq!(first.unwrap_err().code(), codes::BASE64_INVALID_CHAR);
                if byte == b'=' {
                    // `AAA=` is padded text; right or wrong by the preset.
                    assert_eq!(last.is_ok(), preset.padded);
                } else {
                    let error = last.unwrap_err();
                    assert_eq!(error.code(), codes::BASE64_INVALID_CHAR);
                    assert_eq!(error.position(), Some(3));
                }
            } else {
                assert_eq!(first.unwrap(), [value << 2, 0, 0], "byte {byte:#04x}");
                assert_eq!(last.unwrap(), [0, 0, value], "byte {byte:#04x}");
            }
        }
        // Value to character: each of the 64 values at each of the four
        // places of a block.
        for value in 0..64u32 {
            for place in 0..4 {
                let group = value << (18 - 6 * place);
                let text = preset.codec.encode(&group.to_be_bytes()[1..]).unwrap();
                let mut expected = [b'A'; 4];
                expected[place] = preset.alphabet[value as usize];
                assert_eq!(text.as_bytes(), expected);
            }
        }
        // And every byte value at each of the three places of a group.
        for byte in 0..=255u8 {
            for place in 0..3 {
                let mut data = [0u8; 3];
                data[place] = byte;
                let text = preset.codec.encode(data).unwrap();
                assert_eq!(text, reference_base64_encode(preset, &data));
                assert_eq!(preset.codec.decode(&text).unwrap(), data);
            }
        }
    }
}

#[test]
fn hex_mapping_equals_the_table_for_all_256_bytes() {
    for preset in HEX_PRESETS {
        let (digits, upper) = hex_reference(preset);
        for byte in 0..=255u8 {
            // Value to character.
            let text = preset.encode([byte]).unwrap();
            assert_eq!(text, reference_hex_encode(&[byte], upper));
            // Character to value, in both places of a pair.
            let expected = reference_hex_decode(preset, &[byte, byte]);
            assert_eq!(digits.contains(&byte), expected.is_some());
            for (text, place) in [([byte, b'0'], 0u64), ([b'0', byte], 1)] {
                match (preset.decode(text), reference_hex_decode(preset, &text)) {
                    (Ok(bytes), Some(reference)) => assert_eq!(bytes, reference),
                    (Err(error), None) => {
                        assert_eq!(error.code(), codes::HEX_INVALID_CHAR);
                        assert_eq!(error.position(), Some(place));
                    }
                    (library, reference) => {
                        panic!("byte {byte:#04x}: {library:?} but {reference:?}")
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// T13: never a panic. T15: no data left in the buffer. T16: no input in
// an error.
// ---------------------------------------------------------------------

/// Every base64 codec there is: 4 presets, 3 padding rules, white space
/// skipped or not.
fn every_base64_codec() -> Vec<Base64> {
    let mut all = Vec::new();
    for preset in BASE64_PRESETS {
        for padding in [Padding::Required, Padding::Forbidden, Padding::Optional] {
            for skip in [false, true] {
                all.push(preset.codec.decode_padding(padding).ignore_whitespace(skip));
            }
        }
    }
    assert_eq!(all.len(), 24);
    all
}

/// Feeds one input to every entry point. Nothing may panic; a failed
/// decode must leave a zeroed buffer and an error of a known code that
/// holds a position inside the text, or none.
fn feed_everything(input: &[u8], rng: &mut Rng) {
    let room = rng.range(0, input.len() + 2);
    for preset in HEX_PRESETS {
        let text = preset.encode(input).unwrap();
        assert_eq!(preset.decode(&text).unwrap(), input);
        let mut out = vec![0xA5u8; room];
        match preset.encode_into(input, &mut out) {
            Ok(written) => assert_eq!(written, text),
            Err(error) => {
                assert_eq!(error.code(), codes::ENCODING_BUFFER_TOO_SMALL);
                assert!(out.iter().all(|&b| b == 0xA5));
            }
        }
        if let Err(error) = preset.decode(input) {
            assert!(HEX_DECODE_CODES.contains(&error.code()));
            assert!(error.position().is_none_or(|p| p < input.len() as u64));
        }
        let mut out = vec![0xA5u8; room];
        if let Err(error) = preset.decode_into(input, &mut out) {
            assert!(
                HEX_DECODE_CODES.contains(&error.code())
                    || error.code() == codes::ENCODING_BUFFER_TOO_SMALL
            );
            assert!(out.iter().all(|&b| b == 0));
        }
    }
    let _ = hex::display(input).to_string();
    let _ = hex::encoded_len(input.len());
    let _ = hex::decoded_len(input.len());

    for codec in every_base64_codec() {
        let text = codec.encode(input).unwrap();
        // Canonical text with the padding the encoder writes; a codec
        // whose padding rule was turned against its own encoder says no.
        if let Ok(back) = codec.decode(&text) {
            assert_eq!(back, input);
        }
        let mut out = vec![0xA5u8; room];
        match codec.encode_into(input, &mut out) {
            Ok(written) => assert_eq!(written, text),
            Err(error) => {
                assert_eq!(error.code(), codes::ENCODING_BUFFER_TOO_SMALL);
                assert!(out.iter().all(|&b| b == 0xA5));
            }
        }
        match codec.decode(input) {
            Ok(bytes) => {
                assert!(bytes.len() <= codec.decoded_len_max(input.len()));
                assert!(bytes.len() <= input.len());
            }
            Err(error) => {
                assert!(BASE64_DECODE_CODES.contains(&error.code()));
                assert!(error.position().is_none_or(|p| p < input.len() as u64));
            }
        }
        let mut out = vec![0xA5u8; room];
        if let Err(error) = codec.decode_into(input, &mut out) {
            assert!(
                BASE64_DECODE_CODES.contains(&error.code())
                    || error.code() == codes::ENCODING_BUFFER_TOO_SMALL
            );
            assert!(out.iter().all(|&b| b == 0));
        }
        let _ = codec.encoded_len(input.len());
        let _ = codec.decoded_len_max(input.len());
    }
}

#[test]
fn nothing_panics_on_random_and_broken_input() {
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 8);
    let near_misses: [&[u8]; 3] = [
        b"0123456789abcdefABCDEF gG",
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/-_",
        b"AZaz09+/-_=== \t\r\n",
    ];
    for _ in 0..1_000 {
        // Random bytes: most are not UTF-8.
        let random = rng.byte_string();
        feed_everything(&random, &mut rng);
        // Text that is nearly right.
        let len = rng.len();
        let alphabet = *rng.pick(&near_misses);
        let near = rng.ascii_from(alphabet, len).into_bytes();
        feed_everything(&near, &mut rng);
        // Valid text, broken once or twice; `cut_in_char` gives text
        // that is not UTF-8.
        let valid = base64::encode(&random).unwrap();
        let mut broken = mutate::any(&mut rng, valid.as_bytes());
        if rng.bool() {
            broken = mutate::cut_in_char(&mut rng, &broken);
        }
        feed_everything(&broken, &mut rng);
        // Hostile strings.
        let hostile = rng.string(24);
        feed_everything(hostile.as_bytes(), &mut rng);
    }
    // Fixed edge inputs.
    let edges: [&[u8]; 12] = [
        b"",
        b"=",
        b"====",
        b"\0",
        b"\xff",
        b"\xff\xff\xff\xff",
        b"\xc3",
        b"\xe2\x80",
        b"\n",
        b" \t\r\n",
        b"A",
        b"0",
    ];
    for edge in edges {
        feed_everything(edge, &mut rng);
    }
}

#[test]
fn nothing_panics_on_a_large_input() {
    // One mebibyte of each kind: random, all padding, all white space.
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 9);
    let len = 1usize << 20;
    let inputs = [
        rng.bytes(len),
        vec![b'='; len],
        vec![b'\n'; len],
        vec![b'A'; len],
    ];
    assert_eq!(hex::decode(&inputs[3]).unwrap(), vec![0xAAu8; len / 2]);
    for input in &inputs {
        if input[0] != b'A' {
            assert!(hex::decode(input).is_err());
        }
        let codecs = [
            base64::STANDARD,
            base64::URL_SAFE_NO_PAD,
            base64::STANDARD.ignore_whitespace(true),
            base64::URL_SAFE_NO_PAD
                .decode_padding(Padding::Optional)
                .ignore_whitespace(true),
        ];
        for codec in codecs {
            if let Ok(bytes) = codec.decode(input) {
                assert!(bytes.len() <= codec.decoded_len_max(len));
            }
        }
    }
    let lenient = base64::STANDARD.ignore_whitespace(true);
    assert_eq!(lenient.decode(&inputs[2]).unwrap(), b"");
    assert_eq!(base64::decode(&inputs[3]).unwrap(), vec![0u8; len / 4 * 3]);
}

#[test]
fn a_failed_decode_leaves_a_zeroed_buffer() {
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 10);
    let mut failures = 0u32;
    for case in 0..common::DEFAULT_CASES {
        let data = rng.byte_string();
        let codec = *rng.pick(&every_base64_codec());
        let valid = codec.encode(&data).unwrap();
        let text = mutate::any(&mut rng, valid.as_bytes());
        // Any size: too small, exact, or with room to spare.
        let room = rng.range(0, data.len() + 8);
        let mut out = rng.bytes(room);
        let before = out.clone();
        match codec.decode_into(&text, &mut out) {
            Ok(written) => {
                let len = written.len();
                // The rest of the buffer is as it was.
                assert_eq!(&out[len..], &before[len..], "case {case}");
            }
            Err(_) => {
                assert!(out.iter().all(|&b| b == 0), "case {case}");
                failures += 1;
            }
        }

        let preset = *rng.pick(&HEX_PRESETS);
        let valid = preset.encode(&data).unwrap();
        let text = mutate::any(&mut rng, valid.as_bytes());
        let mut out = rng.bytes(room);
        let before = out.clone();
        match preset.decode_into(&text, &mut out) {
            Ok(written) => {
                let len = written.len();
                assert_eq!(&out[len..], &before[len..], "case {case}");
            }
            Err(_) => {
                assert!(out.iter().all(|&b| b == 0), "case {case}");
                failures += 1;
            }
        }
    }
    assert!(failures > 1_000, "{failures}");
}

#[test]
fn errors_never_hold_input_bytes() {
    // T16: marker bytes around every kind of failure.
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 11);
    for _ in 0..500 {
        let mut text = Vec::new();
        for _ in 0..rng.range(1, 6) {
            text.extend_from_slice(b"\x01SEC");
            let filler = rng.range(0, 5);
            text.extend(rng.ascii_from(b"Zm9v= \n!\x7f", filler).bytes());
        }
        let mut errors = Vec::new();
        for codec in every_base64_codec() {
            errors.extend(codec.decode(&text).err());
            let mut out = [0u8; 4];
            errors.extend(codec.decode_into(&text, &mut out).err());
        }
        for preset in HEX_PRESETS {
            errors.extend(preset.decode(&text).err());
            let mut out = [0u8; 4];
            errors.extend(preset.decode_into(&text, &mut out).err());
        }
        assert!(errors.len() >= 6);
        for error in errors {
            let attrs: Vec<_> = error.attrs().collect();
            let shown = format!("{error}|{error:?}|{}|{attrs:?}", error.report());
            assert!(!shown.contains("SEC"), "{shown}");
            assert!(!shown.contains('\u{1}'), "{shown}");
            assert!(common::first_unsafe_char(&error.to_string()).is_none());
            for (key, _) in attrs {
                assert!(["position", "needed", "got"].contains(&key), "{key}");
            }
        }
    }
}

// ---------------------------------------------------------------------
// T12: lengths at the top of the address space.
// ---------------------------------------------------------------------

#[test]
fn length_functions_at_the_top_of_usize() {
    let top = [
        usize::MAX,
        usize::MAX - 1,
        usize::MAX - 2,
        usize::MAX - 3,
        usize::MAX / 2 + 1,
        usize::MAX / 2,
        usize::MAX / 3 + 1,
        usize::MAX / 4 * 3 + 3,
        usize::MAX / 4 * 3 + 2,
        usize::MAX / 4 * 3 + 1,
        usize::MAX / 4 * 3,
        usize::MAX / 4,
    ];
    for len in top {
        // Hex: twice the length, or an error. Never a wrapped number.
        match hex::encoded_len(len) {
            Ok(text_len) => assert_eq!(text_len / 2, len),
            Err(error) => {
                assert_eq!(error.code(), codes::ENCODING_TOO_LONG);
                assert!(len > usize::MAX / 2);
            }
        }
        match hex::decoded_len(len) {
            Ok(data_len) => assert_eq!(data_len, len / 2),
            Err(error) => {
                assert_eq!(error.code(), codes::HEX_ODD_LENGTH);
                assert_eq!(len % 2, 1);
            }
        }
        for preset in BASE64_PRESETS {
            // The same sum in 128 bits, where it cannot overflow.
            let wide = len as u128;
            let exact = if preset.padded {
                wide.div_ceil(3) * 4
            } else {
                (wide * 4).div_ceil(3)
            };
            match preset.codec.encoded_len(len) {
                Ok(text_len) => assert_eq!(text_len as u128, exact),
                Err(error) => {
                    assert_eq!(error.code(), codes::ENCODING_TOO_LONG);
                    assert!(exact > usize::MAX as u128);
                }
            }
            let max = preset.codec.decoded_len_max(len);
            assert_eq!(max as u128, wide * 3 / 4);
            assert!(max <= len);
        }
    }
}

#[test]
fn length_functions_match_real_lengths_for_small_sizes() {
    for len in 0..=1_000usize {
        let data = vec![0xC3u8; len];
        assert_eq!(
            hex::encode(&data).unwrap().len(),
            hex::encoded_len(len).unwrap()
        );
        for preset in BASE64_PRESETS {
            let text = preset.codec.encode(&data).unwrap();
            assert_eq!(text.len(), preset.codec.encoded_len(len).unwrap());
            let max = preset.codec.decoded_len_max(text.len());
            assert!(max >= len && max <= len + 2);
            if !preset.padded {
                assert_eq!(max, len);
            }
        }
    }
}

// ---------------------------------------------------------------------
// Property 5: every option set gives the verdict of a plain reference
// decoder, down to the code and the position. The reference applies the
// rules in the order of the documents: first bad character, length,
// padding, unused bits. (Review of wave 1: the option matrix, and the
// order of checks pinned by tests.)
// ---------------------------------------------------------------------

/// What a decoder says about a text: the bytes, or the code of the
/// error and the position it carries.
type Verdict = Result<Vec<u8>, (&'static str, Option<u64>)>;

fn verdict_of(result: xbase::Result<Vec<u8>>) -> Verdict {
    result.map_err(|error| {
        let code = BASE64_DECODE_CODES
            .iter()
            .chain(&HEX_DECODE_CODES)
            .find(|&&code| code == error.code())
            .unwrap_or_else(|| panic!("a code no decoder may give: {error:?}"));
        (*code, error.position())
    })
}

fn reference_base64_verdict(
    alphabet: &[u8; 64],
    padding: Padding,
    skip_white_space: bool,
    text: &[u8],
) -> Verdict {
    // The characters that count, each with its place in the text.
    let chars: Vec<(usize, u8)> = text
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, c)| !(skip_white_space && matches!(c, b' ' | b'\t' | b'\r' | b'\n')))
        .collect();
    let pad = chars.iter().rev().take_while(|&&(_, c)| c == b'=').count();
    let data = &chars[..chars.len() - pad];
    // 1. The first bad character.
    let mut values = Vec::new();
    for &(place, c) in data {
        match alphabet.iter().position(|&symbol| symbol == c) {
            Some(value) => values.push(value as u32),
            None => return Err((codes::BASE64_INVALID_CHAR, Some(place as u64))),
        }
    }
    // 2. The length.
    if chars.len() % 4 == 1 {
        return Err((codes::BASE64_INVALID_LENGTH, None));
    }
    // 3. The padding.
    let complete = chars.len() % 4 == 0 && pad < 3 && data.len() % 4 != 1;
    let padding_ok = match padding {
        Padding::Required => complete,
        Padding::Forbidden => pad == 0,
        Padding::Optional => complete || pad == 0,
        _ => unreachable!("a padding rule this test does not know"),
    };
    if !padding_ok {
        return Err((codes::BASE64_INVALID_PADDING, None));
    }
    // 4. The bits: six for each value, whole bytes out, zeros left over.
    let mut bytes = Vec::new();
    let mut bits = 0u32;
    let mut count = 0;
    for value in values {
        bits = (bits << 6) | value;
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    if bits != 0 {
        return Err((codes::BASE64_TRAILING_BITS, None));
    }
    Ok(bytes)
}

fn reference_hex_verdict(preset: Hex, text: &[u8]) -> Verdict {
    let (digits, _) = hex_reference(preset);
    let mut values = Vec::new();
    for (place, &c) in text.iter().enumerate() {
        match digits.iter().position(|&digit| digit == c) {
            // Places 16 to 21 are `A` to `F` of the preset that reads both.
            Some(found) => values.push(if found >= 16 { found - 6 } else { found } as u8),
            None => return Err((codes::HEX_INVALID_CHAR, Some(place as u64))),
        }
    }
    if values.len() % 2 != 0 {
        return Err((codes::HEX_ODD_LENGTH, None));
    }
    Ok(values
        .chunks(2)
        .map(|pair| (pair[0] << 4) | pair[1])
        .collect())
}

/// A base64 codec for every option set, with what the reference needs.
fn every_base64_option_set() -> Vec<(Base64, &'static [u8; 64], Padding, bool)> {
    let mut all = Vec::new();
    for preset in BASE64_PRESETS {
        // The preset as it is, and then every rule set by name.
        let own = if preset.padded {
            Padding::Required
        } else {
            Padding::Forbidden
        };
        all.push((preset.codec, preset.alphabet, own, false));
        for padding in [Padding::Required, Padding::Forbidden, Padding::Optional] {
            for skip in [false, true] {
                let codec = preset.codec.decode_padding(padding).ignore_whitespace(skip);
                all.push((codec, preset.alphabet, padding, skip));
            }
        }
    }
    assert_eq!(all.len(), 28);
    all
}

/// Checks `decode` and `decode_into` of one codec against a verdict.
#[track_caller]
fn assert_verdict(
    expected: &Verdict,
    decoded: xbase::Result<Vec<u8>>,
    decode_into: impl Fn(&mut [u8]) -> xbase::Result<usize>,
    room: usize,
    what: &dyn std::fmt::Debug,
) {
    let got = verdict_of(decoded);
    assert_eq!(&got, expected, "decode of {what:?}");
    let mut out = vec![0x5Au8; room + 2];
    match decode_into(&mut out) {
        Ok(written) => {
            let bytes = expected.as_ref().expect("decode_into took bad text");
            assert_eq!(&out[..written], bytes.as_slice(), "decode_into of {what:?}");
            assert!(out[written..].iter().all(|&b| b == 0x5A), "{what:?}");
        }
        Err(error) => {
            let code_and_position = (error.code(), error.position());
            let wanted = expected
                .as_ref()
                .expect_err("decode_into refused good text");
            assert_eq!(code_and_position, (wanted.0, wanted.1), "{what:?}");
            assert!(out.iter().all(|&b| b == 0), "{what:?}");
        }
    }
}

/// One text through every base64 option set and the reference.
fn check_base64_option_sets(codecs: &[(Base64, &'static [u8; 64], Padding, bool)], text: &[u8]) {
    for &(codec, alphabet, padding, skip) in codecs {
        let expected = reference_base64_verdict(alphabet, padding, skip, text);
        assert_verdict(
            &expected,
            codec.decode(text),
            |out| codec.decode_into(text, out).map(<[u8]>::len),
            codec.decoded_len_max(text.len()),
            &(codec, text),
        );
    }
}

/// Bytes of every kind a base64 decoder tells apart: symbols of each
/// range with and without unused bits, the symbols next to the ranges,
/// the four that differ between the alphabets, padding, the four kinds
/// of white space and two that are not, and bytes that are not text.
const BASE64_KINDS: &[u8] = b"AQgwZaz019+/-_= \t\r\n\x0b\x0c\x00\x7f\x80\xff!@[`{:,.";

#[test]
fn every_base64_option_set_agrees_with_the_reference_on_two_bytes() {
    // Every text of one byte, and every text of two bytes where one of
    // the two is of a chosen kind and the other is any of the 256.
    let codecs = every_base64_option_set();
    for a in 0..=255u8 {
        check_base64_option_sets(&codecs, &[a]);
        for &b in BASE64_KINDS {
            check_base64_option_sets(&codecs, &[a, b]);
            check_base64_option_sets(&codecs, &[b, a]);
        }
    }
}

/// Every text of two bytes whose first byte is in `first`, over all 256
/// values. In parts, so that the parts run side by side.
fn base64_option_sets_on_all_two_bytes(first: std::ops::RangeInclusive<u8>) {
    let codecs = every_base64_option_set();
    for a in first {
        for b in 0..=255u8 {
            check_base64_option_sets(&codecs, &[a, b]);
        }
    }
}

#[test]
#[ignore = "65 536 texts for each of 28 codecs: run with --release -- --ignored"]
fn every_base64_option_set_agrees_with_the_reference_on_all_two_bytes_1() {
    base64_option_sets_on_all_two_bytes(0..=127);
}

#[test]
#[ignore = "65 536 texts for each of 28 codecs: run with --release -- --ignored"]
fn every_base64_option_set_agrees_with_the_reference_on_all_two_bytes_2() {
    base64_option_sets_on_all_two_bytes(128..=255);
}

#[test]
fn every_base64_option_set_agrees_with_the_reference_on_short_texts() {
    let codecs = every_base64_option_set();
    check_base64_option_sets(&codecs, b"");
    // Every text of three to five characters over a small set that has
    // each kind: symbols with and without unused bits, the two symbols
    // that differ between the alphabets, padding, white space, rubbish.
    for_every_text(b"Zgh=-+ \n!", 3, 5, |text| {
        check_base64_option_sets(&codecs, text);
    });
}

#[test]
fn every_base64_option_set_agrees_with_the_reference_on_changed_texts() {
    // Longer ones: valid text of each preset, changed a little.
    let codecs = every_base64_option_set();
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 21);
    for _ in 0..2_000 {
        let data = rng.byte_string();
        for preset in BASE64_PRESETS {
            let mut text = preset.codec.encode(&data).unwrap().into_bytes();
            for _ in 0..rng.range(0, 3) {
                text = mutate::any(&mut rng, &text);
            }
            check_base64_option_sets(&codecs, &text);
        }
    }
}

#[test]
fn every_hex_preset_agrees_with_the_reference() {
    let check = |text: &[u8]| {
        for preset in HEX_PRESETS {
            let expected = reference_hex_verdict(preset, text);
            assert_verdict(
                &expected,
                preset.decode(text),
                |out| preset.decode_into(text, out).map(<[u8]>::len),
                text.len() / 2,
                &(preset, text),
            );
        }
    };
    check(b"");
    for a in 0..=255u8 {
        check(&[a]);
        for b in 0..=255u8 {
            check(&[a, b]);
        }
    }
    for_every_text(b"09afAFgG \n", 3, 5, check);
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 22);
    for _ in 0..common::DEFAULT_CASES {
        let data = rng.byte_string();
        for preset in HEX_PRESETS {
            let mut text = preset.encode(&data).unwrap().into_bytes();
            for _ in 0..rng.range(0, 3) {
                text = mutate::any(&mut rng, &text);
            }
            check(&text);
        }
    }
}

// ---------------------------------------------------------------------
// Property 6: the buffer rules, for every size of buffer. Encoding into
// a buffer that is too small writes nothing. Decoding sets the whole
// buffer to zero on every error, a buffer that is too small included,
// and reports that error only for valid text.
// ---------------------------------------------------------------------

/// `encode_into` and `decode_into` of one codec with every buffer size
/// from 0 to two more than needed.
fn sweep_buffers(
    data: &[u8],
    text: &str,
    encode_into: impl Fn(&mut [u8]) -> xbase::Result<usize>,
    decode_into: impl Fn(&mut [u8]) -> xbase::Result<usize>,
    what: &dyn std::fmt::Debug,
) {
    for size in 0..=text.len() + 2 {
        let mut out = vec![0x5Au8; size];
        match encode_into(&mut out) {
            Ok(written) => {
                assert!(size >= text.len(), "{what:?} {size}");
                assert_eq!(&out[..written], text.as_bytes(), "{what:?} {size}");
                assert!(out[written..].iter().all(|&b| b == 0x5A), "{what:?} {size}");
            }
            Err(error) => {
                assert!(size < text.len(), "{what:?} {size}");
                assert_eq!(error.code(), codes::ENCODING_BUFFER_TOO_SMALL);
                assert_eq!(error.attr("needed"), Some(&xbase::Attr::from(text.len())));
                assert_eq!(error.attr("got"), Some(&xbase::Attr::from(size)));
                // Nothing was written.
                assert!(out.iter().all(|&b| b == 0x5A), "{what:?} {size}");
            }
        }
    }
    for size in 0..=data.len() + 2 {
        let mut out = vec![0x5Au8; size];
        match decode_into(&mut out) {
            Ok(written) => {
                assert!(size >= data.len(), "{what:?} {size}");
                assert_eq!(&out[..written], data, "{what:?} {size}");
                assert!(out[written..].iter().all(|&b| b == 0x5A), "{what:?} {size}");
            }
            Err(error) => {
                assert!(size < data.len(), "{what:?} {size}");
                assert_eq!(error.code(), codes::ENCODING_BUFFER_TOO_SMALL);
                assert_eq!(error.attr("needed"), Some(&xbase::Attr::from(data.len())));
                assert_eq!(error.attr("got"), Some(&xbase::Attr::from(size)));
                // The whole buffer is zero, not only the part in use.
                assert!(out.iter().all(|&b| b == 0), "{what:?} {size}");
            }
        }
    }
}

#[test]
fn every_buffer_size_from_nothing_to_more_than_enough() {
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 23);
    for len in 0..=23usize {
        let data = rng.bytes(len);
        for preset in HEX_PRESETS {
            let text = preset.encode(&data).unwrap();
            sweep_buffers(
                &data,
                &text,
                |out| preset.encode_into(&data, out).map(str::len),
                |out| preset.decode_into(text.as_bytes(), out).map(<[u8]>::len),
                &preset,
            );
        }
        for (codec, _, _, _) in every_base64_option_set() {
            let text = codec.encode(&data).unwrap();
            if codec.decode(&text).is_err() {
                // A padding rule set against the encoder of the codec:
                // its own text is bad text (see the next test).
                continue;
            }
            sweep_buffers(
                &data,
                &text,
                |out| codec.encode_into(&data, out).map(str::len),
                |out| codec.decode_into(text.as_bytes(), out).map(<[u8]>::len),
                &codec,
            );
        }
    }
}

#[test]
fn bad_text_is_bad_text_for_every_buffer_size() {
    // The buffer is looked at last: text that breaks a rule gives the
    // error of that rule with a buffer of any size, never
    // `buffer_too_small`. The buffer is zero afterwards.
    let base64_cases: [(Base64, &[u8], &str); 6] = [
        (base64::STANDARD, b"Zm9vYmF!", codes::BASE64_INVALID_CHAR),
        (base64::STANDARD, b"Zm9vYmFy\n", codes::BASE64_INVALID_CHAR),
        (base64::STANDARD, b"Zm9vYmFyZ", codes::BASE64_INVALID_LENGTH),
        (base64::STANDARD, b"Zm9vYmE", codes::BASE64_INVALID_PADDING),
        (
            base64::STANDARD_NO_PAD,
            b"Zm9vYmE=",
            codes::BASE64_INVALID_PADDING,
        ),
        (base64::STANDARD, b"Zm9vYmF=", codes::BASE64_TRAILING_BITS),
    ];
    for (codec, text, code) in base64_cases {
        for size in 0..=10usize {
            let mut out = vec![0x5Au8; size];
            let error = codec.decode_into(text, &mut out).unwrap_err();
            assert_eq!(error.code(), code, "{size}");
            assert!(out.iter().all(|&b| b == 0), "{size}");
        }
    }
    let hex_cases: [(&[u8], &str); 4] = [
        (b"deadbeeg", codes::HEX_INVALID_CHAR),
        (b"deadbee\n", codes::HEX_INVALID_CHAR),
        (b"deadbeefg", codes::HEX_INVALID_CHAR),
        (b"deadbeef0", codes::HEX_ODD_LENGTH),
    ];
    for (text, code) in hex_cases {
        for size in 0..=7usize {
            let mut out = vec![0x5Au8; size];
            let error = hex::LOWER.decode_into(text, &mut out).unwrap_err();
            assert_eq!(error.code(), code, "{size}");
            assert!(out.iter().all(|&b| b == 0), "{size}");
        }
    }
}

// ---------------------------------------------------------------------
// Property 7: one wording for each error of the `xbase.encoding` group,
// whatever codec gives it. (Review finding A7.)
// ---------------------------------------------------------------------

#[test]
fn hex_and_base64_word_the_shared_errors_alike() {
    let mut none = [0u8; 0];
    let messages = [
        hex::LOWER
            .encode_into(b"f", &mut none)
            .unwrap_err()
            .message()
            .to_owned(),
        hex::LOWER
            .decode_into(b"66", &mut none)
            .unwrap_err()
            .message()
            .to_owned(),
        base64::STANDARD
            .encode_into(b"f", &mut none)
            .unwrap_err()
            .message()
            .to_owned(),
        base64::STANDARD
            .decode_into(b"Zg==", &mut none)
            .unwrap_err()
            .message()
            .to_owned(),
    ];
    for message in &messages {
        assert_eq!(message, "the output buffer is too small");
    }
    let too_long = [
        hex::encoded_len(usize::MAX).unwrap_err(),
        base64::STANDARD.encoded_len(usize::MAX).unwrap_err(),
    ];
    for error in &too_long {
        assert_eq!(error.code(), codes::ENCODING_TOO_LONG);
        assert_eq!(
            error.message(),
            "the encoded length does not fit the address space"
        );
    }
}
