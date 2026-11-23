// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Property-style tests of `base32` (proposal 8.4), against a plain
//! table-driven model written here. No dependencies: the generator is
//! the one in `tests/common`.

mod common;

use common::{Rng, mutate};
use xbase::base32::{
    Base32, CROCKFORD, CROCKFORD_STRICT, HEX, HEX_NO_PAD, Padding, STANDARD, STANDARD_NO_PAD,
};

const RFC4648_TABLE: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const HEX_TABLE: &[u8; 32] = b"0123456789ABCDEFGHIJKLMNOPQRSTUV";
const CROCKFORD_TABLE: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

const CODES: [&str; 4] = [
    "xbase.base32.invalid_length",
    "xbase.base32.invalid_char",
    "xbase.base32.invalid_padding",
    "xbase.base32.trailing_bits",
];

/// What a codec does, said again in plain terms, for the model below.
#[derive(Debug, Clone, Copy)]
struct Model {
    name: &'static str,
    codec: Base32,
    table: &'static [u8; 32],
    crockford: bool,
    writes_padding: bool,
    padding: Padding,
    any_case: bool,
    look_alikes: bool,
    skip_space: bool,
}

impl Model {
    /// Whether the codec accepts exactly the text its encoder writes.
    fn is_strict(&self) -> bool {
        !self.any_case
            && !self.look_alikes
            && !self.skip_space
            && self.padding != Padding::Optional
            && (self.padding == Padding::Required) == self.writes_padding
    }

    fn with_padding(mut self, padding: Padding) -> Model {
        // Crockford's base32 has no padding: the option is asked for
        // here all the same, and the model says that it does nothing
        // (C16, defect D7 of the edge-case audit).
        if !self.crockford {
            self.padding = padding;
        }
        self.codec = self.codec.decode_padding(padding);
        self
    }

    fn with_any_case(mut self, yes: bool) -> Model {
        self.any_case = yes;
        self.codec = self.codec.ignore_case(yes);
        self
    }

    fn with_skip_space(mut self, yes: bool) -> Model {
        self.skip_space = yes;
        self.codec = self.codec.ignore_whitespace(yes);
        self
    }

    /// The value of one character, by a search in the table.
    fn value(&self, byte: u8) -> Option<u8> {
        let read = if self.any_case {
            byte.to_ascii_uppercase()
        } else {
            byte
        };
        if self.look_alikes {
            match read {
                b'I' | b'L' => return Some(1),
                b'O' => return Some(0),
                _ => {}
            }
        }
        self.table.iter().position(|&c| c == read).map(|n| n as u8)
    }

    fn encode(&self, data: &[u8]) -> String {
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
                    out.push(char::from(self.table[value as usize]));
                } else if self.writes_padding {
                    out.push('=');
                }
            }
        }
        out
    }

    /// The bytes of a text, or `None` when the codec must refuse it.
    fn decode(&self, text: &[u8]) -> Option<Vec<u8>> {
        let mut text: Vec<u8> = text.to_vec();
        if self.skip_space {
            text.retain(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'));
        }
        // With Crockford's alphabet and padding forbidden, `=` is just a
        // character that is not in the alphabet.
        let reads_padding = !(self.crockford && self.padding == Padding::Forbidden);
        let mut pads = 0;
        if reads_padding {
            while text.last() == Some(&b'=') {
                text.pop();
                pads += 1;
            }
        }
        let rest = text.len() % 8;
        let right_pads = match rest {
            0 => 0,
            2 => 6,
            4 => 4,
            5 => 3,
            7 => 1,
            _ => return None,
        };
        match self.padding {
            Padding::Required if pads != right_pads => return None,
            Padding::Forbidden if pads != 0 => return None,
            Padding::Optional if pads != 0 && pads != right_pads => return None,
            _ => {}
        }
        let mut out = Vec::new();
        let mut bits = 0u32;
        let mut count = 0u32;
        for &byte in &text {
            let value = self.value(byte)?;
            bits = (bits << 5) | u32::from(value);
            count += 5;
            if count >= 8 {
                count -= 8;
                out.push((bits >> count) as u8);
                bits &= (1 << count) - 1;
            }
        }
        if bits != 0 {
            return None;
        }
        Some(out)
    }
}

/// The six presets.
fn presets() -> [Model; 6] {
    let base = |name, codec, table, crockford, pads: bool| Model {
        name,
        codec,
        table,
        crockford,
        writes_padding: pads,
        padding: if pads {
            Padding::Required
        } else {
            Padding::Forbidden
        },
        any_case: false,
        look_alikes: false,
        skip_space: false,
    };
    let mut crockford = base("CROCKFORD", CROCKFORD, CROCKFORD_TABLE, true, false);
    crockford.any_case = true;
    crockford.look_alikes = true;
    [
        base("STANDARD", STANDARD, RFC4648_TABLE, false, true),
        base(
            "STANDARD_NO_PAD",
            STANDARD_NO_PAD,
            RFC4648_TABLE,
            false,
            false,
        ),
        base("HEX", HEX, HEX_TABLE, false, true),
        base("HEX_NO_PAD", HEX_NO_PAD, HEX_TABLE, false, false),
        crockford,
        base(
            "CROCKFORD_STRICT",
            CROCKFORD_STRICT,
            CROCKFORD_TABLE,
            true,
            false,
        ),
    ]
}

/// Every preset with every mix of the three options: 6 x 3 x 2 x 2.
fn all_codecs() -> Vec<Model> {
    let mut all = Vec::new();
    for preset in presets() {
        for padding in [Padding::Required, Padding::Forbidden, Padding::Optional] {
            for any_case in [false, true] {
                for skip_space in [false, true] {
                    all.push(
                        preset
                            .with_padding(padding)
                            .with_any_case(any_case)
                            .with_skip_space(skip_space),
                    );
                }
            }
        }
    }
    assert_eq!(all.len(), 72);
    all
}

/// Checks one text against the model, through `decode` and through
/// `decode_into`, and checks everything that must hold for any input.
#[track_caller]
fn check_text(model: &Model, text: &[u8], rng: &mut Rng) {
    let what = || format!("{} {:?} text {:?}", model.name, model.codec, text);
    let want = model.decode(text);
    let got = model.codec.decode(text);
    match (&want, &got) {
        (Some(want), Ok(got)) => {
            assert_eq!(got, want, "{}", what());
            if model.is_strict() {
                // Canonical: the one text of these bytes is this text.
                assert_eq!(
                    model.codec.encode(got).unwrap().as_bytes(),
                    text,
                    "{}",
                    what()
                );
            }
            assert!(
                got.len() <= model.codec.decoded_len_max(text.len()),
                "{}",
                what()
            );
        }
        (None, Err(error)) => {
            assert!(CODES.contains(&error.code()), "{} {error:?}", what());
            assert!(error.is(xbase::ErrorKind::InvalidInput));
            // A position is given exactly for a bad character, and it
            // points into the text.
            match error.position() {
                Some(position) => {
                    assert_eq!(error.code(), "xbase.base32.invalid_char");
                    assert!((position as usize) < text.len(), "{}", what());
                }
                None => assert_ne!(error.code(), "xbase.base32.invalid_char"),
            }
            // The message is fixed text: one of a few lines, whatever the
            // input was.
            assert!(error.message().is_ascii());
            assert!(error.attrs().all(|(key, _)| key == "position"));
        }
        _ => panic!("{}: model {want:?}, codec {got:?}", what()),
    }

    // `decode_into` with a buffer that is large enough agrees, byte for
    // byte and code for code.
    let room = model.codec.decoded_len_max(text.len()) + rng.range(0, 3);
    let mut buf = vec![0xD7u8; room];
    match (&got, model.codec.decode_into(text, &mut buf)) {
        (Ok(bytes), Ok(part)) => {
            assert_eq!(part, bytes.as_slice(), "{}", what());
            let len = part.len();
            assert_eq!(&buf[..len], bytes.as_slice());
            assert!(
                buf[len..].iter().all(|&b| b == 0xD7),
                "past the end: {}",
                what()
            );
        }
        (Err(a), Err(b)) => {
            assert_eq!(a.code(), b.code(), "{}", what());
            assert_eq!(a.position(), b.position(), "{}", what());
            assert!(buf.iter().all(|&b| b == 0), "not zeroed: {}", what());
        }
        (a, b) => panic!("{}: decode {a:?}, decode_into {b:?}", what()),
    }

    // A buffer of any other size: never a panic; an error leaves zeros.
    let size = rng.range(0, room);
    let mut buf = vec![0xD7u8; size];
    match (&got, model.codec.decode_into(text, &mut buf)) {
        (Ok(bytes), Ok(part)) => {
            assert!(size >= bytes.len());
            assert_eq!(part, bytes.as_slice(), "{}", what());
        }
        (Ok(bytes), Err(error)) => {
            assert!(size < bytes.len(), "{}", what());
            assert_eq!(error.code(), "xbase.encoding.buffer_too_small");
            assert!(buf.iter().all(|&b| b == 0), "not zeroed: {}", what());
        }
        (Err(_), Ok(part)) => panic!("{}: decode_into gave {part:?}", what()),
        (Err(_), Err(_)) => {
            assert!(buf.iter().all(|&b| b == 0), "not zeroed: {}", what());
        }
    }
}

#[test]
fn round_trip_all_presets() {
    // Property 1 and 3: decode(encode(x)) == x; the `*_into` forms and
    // the length functions agree with the allocating forms.
    let mut rng = Rng::new(common::DEFAULT_SEED);
    for case in 0..common::DEFAULT_CASES {
        let data = rng.byte_string();
        for model in presets() {
            let codec = model.codec;
            let text = codec.encode(&data).unwrap();
            assert_eq!(text, model.encode(&data), "{} case {case}", model.name);
            assert_eq!(text.len(), codec.encoded_len(data.len()).unwrap());
            assert!(text.is_ascii());
            assert_eq!(codec.decode(&text).unwrap(), data, "{} {case}", model.name);

            let mut out = vec![0x11u8; text.len() + rng.range(0, 2)];
            let written = codec.encode_into(&data, &mut out).unwrap();
            assert_eq!(written, text, "{} case {case}", model.name);
            assert!(out[text.len()..].iter().all(|&b| b == 0x11));

            let max = codec.decoded_len_max(text.len());
            assert!(max >= data.len());
            if !model.writes_padding {
                assert_eq!(max, data.len(), "exact without padding");
            }
            let mut out = vec![0x11u8; max];
            assert_eq!(codec.decode_into(text.as_bytes(), &mut out).unwrap(), data);
            let mut exact = vec![0x11u8; data.len()];
            assert_eq!(
                codec.decode_into(text.as_bytes(), &mut exact).unwrap(),
                data
            );
        }
    }
}

#[test]
fn round_trip_with_every_option_mix() {
    // Property 1: the lenient options never refuse canonical text of
    // their padding rule, and never change what it means.
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 1);
    for case in 0..300 {
        let data = rng.byte_string();
        for model in all_codecs() {
            let text = model.codec.encode(&data).unwrap();
            let bare = text.trim_end_matches('=');
            let padded = format!("{bare}{}", "=".repeat((8 - bare.len() % 8) % 8));
            for candidate in [bare, padded.as_str()] {
                let want = model.decode(candidate.as_bytes());
                let got = model.codec.decode(candidate).ok();
                assert_eq!(got, want, "{} {:?} case {case}", model.name, model.codec);
                if let Some(bytes) = got {
                    assert_eq!(bytes, data);
                }
            }
        }
    }
}

#[test]
fn mutated_text_matches_the_model() {
    // Property 2: for random and mutated text, the codec accepts exactly
    // what the model accepts, and a strict preset accepts only the text
    // its encoder writes.
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 2);
    let codecs = all_codecs();
    for _ in 0..common::DEFAULT_CASES {
        let data = rng.byte_string();
        let model = rng.pick(&presets()).to_owned();
        let mut text = model.codec.encode(&data).unwrap().into_bytes();
        for _ in 0..rng.range(1, 3) {
            text = mutate::any(&mut rng, &text);
        }
        // The preset that wrote the text, its lenient forms, and one
        // codec picked from all of them.
        check_text(&model, &text, &mut rng);
        check_text(&model.with_any_case(true), &text, &mut rng);
        check_text(&model.with_skip_space(true), &text, &mut rng);
        check_text(&model.with_padding(Padding::Optional), &text, &mut rng);
        let other = *rng.pick(&codecs);
        check_text(&other, &text, &mut rng);
    }
}

#[test]
fn each_mutation_of_valid_text() {
    // Property 2: each mutator alone, so that every kind of damage is
    // surely tried on every preset.
    type Mutator = fn(&mut Rng, &[u8]) -> Vec<u8>;
    let mutators: [(&str, Mutator); 8] = [
        ("flip_bit", mutate::flip_bit),
        ("delete", mutate::delete),
        ("insert", mutate::insert),
        ("repeat", mutate::repeat),
        ("swap_case", mutate::swap_case),
        ("add_padding", mutate::add_padding),
        ("add_whitespace", mutate::add_whitespace),
        ("cut_in_char", mutate::cut_in_char),
    ];
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 3);
    let codecs = all_codecs();
    for (_, mutator) in mutators {
        for _ in 0..500 {
            let data = rng.byte_string();
            for model in presets() {
                let text = model.codec.encode(&data).unwrap().into_bytes();
                let changed = mutator(&mut rng, &text);
                check_text(&model, &changed, &mut rng);
                let other = *rng.pick(&codecs);
                check_text(&other, &changed, &mut rng);
            }
        }
    }
}

#[test]
fn random_bytes_never_panic() {
    // Property 12: random bytes, text over the alphabet with a few bad
    // characters, and bytes that are not UTF-8, on every entry point.
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 4);
    let codecs = all_codecs();
    let near: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789== \n-";
    for _ in 0..common::DEFAULT_CASES {
        let text = match rng.below(4) {
            0 => rng.byte_string(),
            1 => {
                let len = rng.len();
                rng.ascii_from(near, len).into_bytes()
            }
            2 => {
                let len = rng.range(0, 24);
                rng.ascii_from(b"MY=Z7A", len).into_bytes()
            }
            _ => rng.string(40).into_bytes(),
        };
        assert!(text.len() < 5_000);
        for _ in 0..4 {
            let model = *rng.pick(&codecs);
            check_text(&model, &text, &mut rng);
        }
    }
    // Bytes that are not UTF-8, in every place of a short text.
    for model in &codecs {
        for bad in [0x80u8, 0xC0, 0xE2, 0xF5, 0xFF] {
            for len in 0..=9usize {
                for at in 0..len {
                    let mut text = vec![model.table[0]; len];
                    text[at] = bad;
                    assert!(std::str::from_utf8(&text).is_err());
                    check_text(model, &text, &mut rng);
                }
            }
        }
    }
}

#[test]
fn large_and_boundary_input_never_panics() {
    // Property 12: empty, one byte, and 1 MiB of text that is bad at the
    // very end, at the very start, or everywhere.
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 5);
    let size = 1usize << 20;
    for model in presets() {
        let zero = model.table[0];
        let mut text = vec![zero; size];
        assert_eq!(model.codec.decode(&text).unwrap(), vec![0u8; size / 8 * 5]);

        *text.last_mut().unwrap() = b'!';
        let error = model.codec.decode(&text).unwrap_err();
        assert_eq!(error.position(), Some(size as u64 - 1));
        let mut buf = vec![0xD7u8; size / 8 * 5];
        assert!(model.codec.decode_into(&text, &mut buf).is_err());
        assert!(buf.iter().all(|&b| b == 0), "{}", model.name);

        text[0] = 0xFF;
        let error = model.codec.decode(&text).unwrap_err();
        assert_eq!(error.position(), Some(0));

        let noise = rng.bytes(size / 16);
        assert!(model.codec.decode(&noise).is_err());
        let spaces = vec![b' '; size / 16];
        assert!(model.codec.decode(&spaces).is_err());
        assert_eq!(
            model.codec.ignore_whitespace(true).decode(&spaces).unwrap(),
            b""
        );
        let pads = vec![b'='; size / 16];
        assert!(model.codec.decode(&pads).is_err());

        for text in [&b""[..], b"=", b" ", b"\0", b"\xFF", &[zero]] {
            check_text(&model, text, &mut rng);
        }
    }
}

#[test]
fn canonical_only_over_all_short_texts() {
    // Property 2, threat T11: every text of up to three characters over
    // a set of 70, and every text of four over a set of 34. `decode`
    // succeeds only if `encode(decode(t)) == t`.
    let mut wide: Vec<u8> = Vec::new();
    wide.extend(b'A'..=b'Z');
    wide.extend(b'a'..=b'z');
    wide.extend(b'0'..=b'9');
    wide.extend(b"=+/-_ \n\0");
    assert_eq!(wide.len(), 70);
    let narrow: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567=a";
    let narrow_other: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ=a";

    let strict = [
        presets()[0],
        presets()[1],
        presets()[2],
        presets()[3],
        presets()[5],
    ];
    for model in strict {
        assert!(model.is_strict());
        let mut accepted = 0usize;
        let mut check = |text: &[u8]| {
            let want = model.decode(text);
            match model.codec.decode(text) {
                Ok(bytes) => {
                    assert_eq!(
                        model.codec.encode(&bytes).unwrap().as_bytes(),
                        text,
                        "{}",
                        model.name
                    );
                    assert_eq!(Some(bytes), want, "{} {text:?}", model.name);
                    accepted += 1;
                }
                Err(_) => assert_eq!(want, None, "{} {text:?}", model.name),
            }
        };
        check(b"");
        for &a in &wide {
            check(&[a]);
            for &b in &wide {
                check(&[a, b]);
                for &c in &wide {
                    check(&[a, b, c]);
                }
            }
        }
        let set = if model.table == RFC4648_TABLE {
            narrow
        } else {
            narrow_other
        };
        for &a in set {
            for &b in set {
                for &c in set {
                    for &d in set {
                        check(&[a, b, c, d]);
                    }
                }
            }
        }
        // Without padding: the empty text, one text for each byte value
        // (two symbols; seen twice for the bytes whose text is in both
        // sets), and the four-symbol texts over the narrow set. With
        // padding only the empty text is that short.
        if model.writes_padding {
            assert_eq!(accepted, 1, "{}", model.name);
        } else {
            assert!(accepted > 256, "{} {accepted}", model.name);
        }
    }
}

#[test]
#[ignore = "24 million texts for each of five presets: run with --release -- --ignored"]
fn canonical_only_over_all_texts_of_four() {
    // Threat T11 in full: every text of four characters over the set of
    // 70. The test above covers four characters over a smaller set.
    let mut wide: Vec<u8> = Vec::new();
    wide.extend(b'A'..=b'Z');
    wide.extend(b'a'..=b'z');
    wide.extend(b'0'..=b'9');
    wide.extend(b"=+/-_ \n\0");
    let all = presets();
    for model in [all[0], all[1], all[2], all[3], all[5]] {
        for &a in &wide {
            for &b in &wide {
                for &c in &wide {
                    for &d in &wide {
                        let text = [a, b, c, d];
                        let want = model.decode(&text);
                        match model.codec.decode(text) {
                            Ok(bytes) => {
                                assert_eq!(model.codec.encode(&bytes).unwrap().as_bytes(), text);
                                assert_eq!(Some(bytes), want, "{} {text:?}", model.name);
                            }
                            Err(_) => assert_eq!(want, None, "{} {text:?}", model.name),
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn canonical_only_over_all_padded_blocks() {
    // Property 2, threat T11, for the padded presets, whose shortest
    // texts have eight characters: every text of eight over a set of five.
    for (model, set) in [(presets()[0], b"MYZ=7"), (presets()[2], b"CO0=P")] {
        let mut accepted = 0usize;
        let mut text = [0u8; 8];
        for index in 0..5usize.pow(8) {
            let mut rest = index;
            for slot in &mut text {
                *slot = set[rest % 5];
                rest /= 5;
            }
            let want = model.decode(&text);
            match model.codec.decode(text) {
                Ok(bytes) => {
                    assert_eq!(model.codec.encode(&bytes).unwrap().as_bytes(), text);
                    assert_eq!(Some(bytes), want);
                    accepted += 1;
                }
                Err(_) => assert_eq!(want, None, "{} {text:?}", model.name),
            }
        }
        assert!(accepted > 100, "{} {accepted}", model.name);
    }
}

#[test]
fn every_two_symbol_text_gives_one_byte_or_nothing() {
    // Property 2: all 256 x 256 texts of two bytes. Exactly 256 of them
    // are accepted by a strict preset: one for each byte value.
    for model in presets() {
        let mut seen = [0u32; 256];
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                let text = if model.writes_padding {
                    vec![a, b, b'=', b'=', b'=', b'=', b'=', b'=']
                } else {
                    vec![a, b]
                };
                let want = model.decode(&text);
                let got = model.codec.decode(&text).ok();
                assert_eq!(got, want, "{} {text:?}", model.name);
                if let Some(bytes) = got {
                    assert_eq!(bytes.len(), 1);
                    seen[usize::from(bytes[0])] += 1;
                }
            }
        }
        if model.is_strict() {
            assert!(seen.iter().all(|&n| n == 1), "{}", model.name);
        } else {
            // CROCKFORD: more than one text for a byte, by design.
            assert!(seen.iter().all(|&n| n >= 1), "{}", model.name);
            assert!(seen.iter().any(|&n| n > 1), "{}", model.name);
        }
    }
}

#[test]
fn character_mapping_matches_a_plain_table() {
    // Property 4: all 256 byte values, every preset and every option
    // mix, as the first and as the second symbol of a text.
    for model in all_codecs() {
        let zero = model.table[0];
        let tail: &[u8] = match model.padding {
            Padding::Required => b"======",
            _ => b"",
        };
        let mut known = 0;
        for byte in 0..=255u8 {
            if byte == b'=' || (model.skip_space && b" \t\r\n".contains(&byte)) {
                // Padding and skipped white space are not symbols; the
                // other tests cover them.
                continue;
            }
            // First symbol: its value is the top five bits of the byte.
            let mut text = vec![byte, zero];
            text.extend_from_slice(tail);
            let got = model.codec.decode(&text);
            match model.value(byte) {
                Some(value) => {
                    known += 1;
                    assert_eq!(got.unwrap(), [value << 3], "{} {byte:#04x}", model.name);
                }
                None => {
                    let error = got.unwrap_err();
                    assert_eq!(error.code(), "xbase.base32.invalid_char");
                    assert_eq!(error.position(), Some(0), "{} {byte:#04x}", model.name);
                }
            }
            // Second symbol: its top three bits are the low bits of the
            // byte, and its other two must be zero.
            let mut text = vec![zero, byte];
            text.extend_from_slice(tail);
            let got = model.codec.decode(&text);
            match model.value(byte) {
                Some(value) if value & 3 == 0 => {
                    assert_eq!(got.unwrap(), [value >> 2], "{} {byte:#04x}", model.name);
                }
                Some(_) => {
                    assert_eq!(got.unwrap_err().code(), "xbase.base32.trailing_bits");
                }
                None => {
                    let error = got.unwrap_err();
                    assert_eq!(error.code(), "xbase.base32.invalid_char");
                    assert_eq!(error.position(), Some(1), "{} {byte:#04x}", model.name);
                }
            }
        }
        // The 32 symbols; their letters once more in lower case; the
        // look-alikes `I`, `L`, `O` in one case or two.
        let letters = model
            .table
            .iter()
            .filter(|c| c.is_ascii_alphabetic())
            .count();
        let cases = if model.any_case { 2 } else { 1 };
        let extra = if model.look_alikes { 3 } else { 0 };
        let want = 32 + (cases - 1) * letters + cases * extra;
        assert_eq!(known, want, "{} {:?}", model.name, model.codec);
    }

    // The other way: every value from 0 to 31, at each of the eight
    // places of a group, is written as the character of the table.
    for model in presets() {
        for place in 0..8u32 {
            for value in 0..32u64 {
                let bits = value << (35 - 5 * place);
                let data = &bits.to_be_bytes()[3..];
                let text = model.codec.encode(data).unwrap().into_bytes();
                assert_eq!(text.len(), 8);
                for (index, &character) in text.iter().enumerate() {
                    let want = if index as u32 == place {
                        model.table[value as usize]
                    } else {
                        model.table[0]
                    };
                    assert_eq!(character, want, "{} {place} {value}", model.name);
                }
            }
        }
    }
}

#[test]
fn encode_into_agrees_and_never_writes_on_error() {
    // Property 3: any data, any buffer size.
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 6);
    for _ in 0..common::DEFAULT_CASES {
        let data = rng.byte_string();
        let model = *rng.pick(&presets());
        let text = model.codec.encode(&data).unwrap();
        let size = if rng.bool() {
            rng.range(0, text.len() + 4)
        } else {
            text.len()
        };
        let mut out = vec![0x3Cu8; size];
        match model.codec.encode_into(&data, &mut out) {
            Ok(written) => {
                assert!(size >= text.len());
                assert_eq!(written, text);
                assert!(out[text.len()..].iter().all(|&b| b == 0x3C));
            }
            Err(error) => {
                assert!(size < text.len());
                assert_eq!(error.code(), "xbase.encoding.buffer_too_small");
                assert!(out.iter().all(|&b| b == 0x3C), "written on error");
            }
        }
    }
}

#[test]
fn output_buffer_is_zeroed_on_error() {
    // Threat T15: a text that is good up to its last character leaves
    // nothing of what was decoded before the error was known.
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 7);
    for _ in 0..2_000 {
        let len = rng.range(1, 80);
        let data = rng.bytes(len);
        for model in presets() {
            let good = model.codec.encode(&data).unwrap().into_bytes();
            let mut bad = good.clone();
            // Break one character, anywhere.
            let at = rng.range(0, bad.len() - 1);
            bad[at] = *rng.pick(&[b'!', b'*', 0x00, 0xFF, b'~']);
            let mut buf = vec![0xD7u8; len + rng.range(0, 8)];
            assert!(
                model.codec.decode_into(&bad, &mut buf).is_err(),
                "{}",
                model.name
            );
            assert!(buf.iter().all(|&b| b == 0), "{}", model.name);
            // And the good text still decodes into the same buffer.
            assert_eq!(model.codec.decode_into(&good, &mut buf).unwrap(), data);
        }
    }
}

#[test]
fn length_functions_at_the_limits() {
    // Threat T12: no overflow and no panic for any length.
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 8);
    let mut lengths = vec![
        0,
        1,
        4,
        5,
        7,
        8,
        usize::MAX,
        usize::MAX - 1,
        usize::MAX - 7,
        usize::MAX / 2,
        usize::MAX / 2 + 1,
        usize::MAX / 5,
        usize::MAX / 5 * 4,
        usize::MAX / 8,
        usize::MAX / 8 * 5,
        usize::MAX / 8 * 5 + 4,
        usize::MAX / 8 * 5 + 5,
        isize::MAX as usize,
        isize::MAX as usize + 1,
    ];
    for _ in 0..common::DEFAULT_CASES {
        lengths.push(rng.next_u64() as usize >> rng.range(0, 63));
    }
    for model in all_codecs() {
        for &len in &lengths {
            // The real length, in wider numbers.
            let len_wide = len as u128;
            let want = if model.writes_padding {
                len_wide.div_ceil(5) * 8
            } else {
                (len_wide * 8).div_ceil(5)
            };
            match model.codec.encoded_len(len) {
                Ok(got) => assert_eq!(got as u128, want, "{} {len}", model.name),
                Err(error) => {
                    assert!(want > usize::MAX as u128, "{} {len}", model.name);
                    assert_eq!(error.code(), "xbase.encoding.too_long");
                    assert!(error.is(xbase::ErrorKind::LimitExceeded));
                }
            }
            let max = model.codec.decoded_len_max(len);
            assert_eq!(max as u128, len_wide * 5 / 8, "{} {len}", model.name);
        }
    }
}

// ---------------------------------------------------------------------
// Every option set against a plain reference that also names the error:
// the code and the position, with the rules in the order of the
// documents (first bad character, length, padding, unused bits). And
// the rules for output buffers, for every size of buffer. (Review of
// wave 1: the option matrix, the buffer sweep, and the order of checks
// pinned by tests.)
// ---------------------------------------------------------------------

/// What a decoder says about a text: the bytes, or the code of the
/// error and the position it carries.
type Verdict = Result<Vec<u8>, (&'static str, Option<u64>)>;

impl Model {
    /// The verdict on a text, rule by rule, in plain code.
    fn verdict(&self, text: &[u8]) -> Verdict {
        // The characters that count, each with its place in the text.
        let chars: Vec<(usize, u8)> = text
            .iter()
            .copied()
            .enumerate()
            .filter(|&(_, c)| !(self.skip_space && matches!(c, b' ' | b'\t' | b'\r' | b'\n')))
            .collect();
        // With Crockford's alphabet and padding forbidden, `=` is just a
        // character that is not in the alphabet.
        let reads_padding = !(self.crockford && self.padding == Padding::Forbidden);
        let pads = if reads_padding {
            chars.iter().rev().take_while(|&&(_, c)| c == b'=').count()
        } else {
            0
        };
        let symbols = &chars[..chars.len() - pads];
        // 1. The first bad character.
        let mut values = Vec::new();
        for &(place, c) in symbols {
            match self.value(c) {
                Some(value) => values.push(u32::from(value)),
                None => return Err((CODES[1], Some(place as u64))),
            }
        }
        // 2. The length, padding counted.
        if matches!(chars.len() % 8, 1 | 3 | 6) {
            return Err((CODES[0], None));
        }
        // 3. The padding.
        let right_pads = match symbols.len() % 8 {
            0 => Some(0),
            2 => Some(6),
            4 => Some(4),
            5 => Some(3),
            7 => Some(1),
            _ => None,
        };
        let complete = right_pads == Some(pads);
        let padding_ok = match self.padding {
            Padding::Required => complete,
            Padding::Forbidden => pads == 0,
            Padding::Optional => complete || pads == 0,
            _ => unreachable!("a padding rule this test does not know"),
        };
        if !padding_ok {
            return Err((CODES[2], None));
        }
        // 4. The bits: five for each value, whole bytes out, zeros left.
        let mut out = Vec::new();
        let mut bits = 0u32;
        let mut count = 0u32;
        for value in values {
            bits = (bits << 5) | value;
            count += 5;
            if count >= 8 {
                count -= 8;
                out.push((bits >> count) as u8);
                bits &= (1 << count) - 1;
            }
        }
        if bits != 0 {
            return Err((CODES[3], None));
        }
        Ok(out)
    }
}

/// The six presets as they are, and every mix of options: 78 codecs.
fn every_option_set() -> Vec<Model> {
    let mut all = presets().to_vec();
    all.extend(all_codecs());
    assert_eq!(all.len(), 78);
    all
}

/// One text through every option set: `decode` and `decode_into` give
/// the verdict of the reference, and a failed `decode_into` leaves
/// zeros in the whole buffer.
fn check_option_sets(models: &[Model], text: &[u8]) {
    for model in models {
        let expected = model.verdict(text);
        // The older model of this file must say the same about "valid".
        assert_eq!(model.decode(text), expected.clone().ok(), "{model:?}");
        let got = model.codec.decode(text).map_err(|error| {
            let code = CODES
                .iter()
                .find(|&&code| code == error.code())
                .unwrap_or_else(|| panic!("a code no decoder may give: {error:?}"));
            (*code, error.position())
        });
        assert_eq!(got, expected, "{} {:?} {text:?}", model.name, model.codec);
        let mut out = vec![0x5Au8; model.codec.decoded_len_max(text.len()) + 2];
        match model.codec.decode_into(text, &mut out).map(<[u8]>::len) {
            Ok(written) => {
                let bytes = expected.expect("decode_into took bad text");
                assert_eq!(&out[..written], bytes.as_slice(), "{model:?} {text:?}");
                assert!(out[written..].iter().all(|&b| b == 0x5A), "{model:?}");
            }
            Err(error) => {
                let wanted = expected.expect_err("decode_into refused good text");
                assert_eq!(
                    (error.code(), error.position()),
                    wanted,
                    "{model:?} {text:?}"
                );
                assert!(out.iter().all(|&b| b == 0), "{model:?} {text:?}");
            }
        }
    }
}

/// Bytes of every kind a decoder tells apart: symbols of each alphabet
/// with and without unused bits, the symbols next to the ranges, lower
/// case, Crockford's look-alikes and `U`, padding, the four kinds of
/// white space and two that are not, and bytes that are not text.
const KINDS: &[u8] = b"AMZ0123789IiLlOoUuVWaz=- \t\r\n\x0b\x0c\x00\x7f\x80\xff!@[`{/:";

#[test]
fn every_option_set_agrees_with_the_reference_on_two_bytes() {
    // Every text of one byte, and every text of two bytes where one of
    // the two is of a chosen kind and the other is any of the 256.
    let models = every_option_set();
    for a in 0..=255u8 {
        check_option_sets(&models, &[a]);
        for &b in KINDS {
            check_option_sets(&models, &[a, b]);
            check_option_sets(&models, &[b, a]);
        }
    }
}

/// Every text of two bytes whose first byte is in `first`, over all 256
/// values. In parts, so that the parts run side by side.
fn option_sets_on_all_two_bytes(first: std::ops::RangeInclusive<u8>) {
    let models = every_option_set();
    for a in first {
        for b in 0..=255u8 {
            check_option_sets(&models, &[a, b]);
        }
    }
}

#[test]
#[ignore = "65 536 texts for each of 78 codecs: run with --release -- --ignored"]
fn every_option_set_agrees_with_the_reference_on_all_two_bytes_1() {
    option_sets_on_all_two_bytes(0..=127);
}

#[test]
#[ignore = "65 536 texts for each of 78 codecs: run with --release -- --ignored"]
fn every_option_set_agrees_with_the_reference_on_all_two_bytes_2() {
    option_sets_on_all_two_bytes(128..=255);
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

#[test]
fn every_option_set_agrees_with_the_reference_on_short_texts() {
    let models = every_option_set();
    check_option_sets(&models, b"");
    // A small set with each kind of character: a symbol of every
    // alphabet with unused bits (`M`), one with none in two alphabets
    // (`0`) and in the third (`A`), padding, white space, rubbish, and a
    // lower-case letter that is also one of Crockford's look-alikes.
    for_every_text(b"M0A= !l", 3, 5, |text| check_option_sets(&models, text));
    // Six to nine characters, the other lengths that the rule for
    // lengths is about, over fewer symbols.
    for_every_text(b"M0=!", 6, 6, |text| check_option_sets(&models, text));
    for_every_text(b"M=", 7, 9, |text| check_option_sets(&models, text));
}

#[test]
fn every_option_set_agrees_with_the_reference_on_changed_texts() {
    // Longer ones: valid text of each preset, changed a little.
    let models = every_option_set();
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 21);
    for _ in 0..150 {
        let data = rng.byte_string();
        for preset in presets() {
            let mut text = preset.codec.encode(&data).unwrap().into_bytes();
            for _ in 0..rng.range(0, 3) {
                text = mutate::any(&mut rng, &text);
            }
            check_option_sets(&models, &text);
        }
    }
}

#[test]
fn every_buffer_size_from_nothing_to_more_than_enough() {
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 23);
    for len in 0..=23usize {
        let data = rng.bytes(len);
        for model in every_option_set() {
            let codec = model.codec;
            let text = codec.encode(&data).unwrap();
            // Encoding: a buffer that is too small is left as it was.
            for size in 0..=text.len() + 2 {
                let mut out = vec![0x5Au8; size];
                match codec.encode_into(&data, &mut out).map(str::len) {
                    Ok(written) => {
                        assert!(size >= text.len(), "{model:?} {size}");
                        assert_eq!(&out[..written], text.as_bytes(), "{model:?}");
                        assert!(out[written..].iter().all(|&b| b == 0x5A), "{model:?}");
                    }
                    Err(error) => {
                        assert!(size < text.len(), "{model:?} {size}");
                        assert_eq!(error.code(), "xbase.encoding.buffer_too_small");
                        assert_eq!(error.attr("needed"), Some(&xbase::Attr::from(text.len())));
                        assert_eq!(error.attr("got"), Some(&xbase::Attr::from(size)));
                        assert!(out.iter().all(|&b| b == 0x5A), "{model:?} {size}");
                    }
                }
            }
            // Decoding. A codec whose padding rule was set against its
            // own encoder refuses its own text: that is bad text, and
            // bad text is never told that its buffer is too small.
            let own_text_is_read = codec.decode(&text).is_ok();
            for size in 0..=len + 2 {
                let mut out = vec![0x5Au8; size];
                match codec
                    .decode_into(text.as_bytes(), &mut out)
                    .map(<[u8]>::len)
                {
                    Ok(written) => {
                        assert!(own_text_is_read && size >= len, "{model:?} {size}");
                        assert_eq!(&out[..written], data.as_slice(), "{model:?}");
                        assert!(out[written..].iter().all(|&b| b == 0x5A), "{model:?}");
                    }
                    Err(error) if own_text_is_read => {
                        assert!(size < len, "{model:?} {size}");
                        assert_eq!(error.code(), "xbase.encoding.buffer_too_small");
                        assert_eq!(error.attr("needed"), Some(&xbase::Attr::from(len)));
                        assert_eq!(error.attr("got"), Some(&xbase::Attr::from(size)));
                        assert!(out.iter().all(|&b| b == 0), "{model:?} {size}");
                    }
                    Err(error) => {
                        assert_eq!(error.code(), "xbase.base32.invalid_padding");
                        assert!(out.iter().all(|&b| b == 0), "{model:?} {size}");
                    }
                }
            }
        }
    }
}

#[test]
fn the_shared_errors_have_the_wording_of_the_other_codecs() {
    // Review finding A7: one text for each code of the `xbase.encoding`
    // group, whatever codec gives it.
    let mut none = [0u8; 0];
    let error = STANDARD.encode_into(b"f", &mut none).unwrap_err();
    assert_eq!(error.message(), "the output buffer is too small");
    assert_eq!(
        error.message(),
        xbase::hex::LOWER
            .encode_into(b"f", &mut none)
            .unwrap_err()
            .message()
    );
    let error = STANDARD.decode_into(b"MY======", &mut none).unwrap_err();
    assert_eq!(error.message(), "the output buffer is too small");
    assert_eq!(
        error.message(),
        xbase::base64::STANDARD
            .decode_into(b"Zg==", &mut none)
            .unwrap_err()
            .message()
    );
    let error = STANDARD.encoded_len(usize::MAX).unwrap_err();
    assert_eq!(error.code(), "xbase.encoding.too_long");
    assert_eq!(
        error.message(),
        "the encoded length does not fit the address space"
    );
    assert_eq!(
        error.message(),
        xbase::hex::encoded_len(usize::MAX).unwrap_err().message()
    );
}
