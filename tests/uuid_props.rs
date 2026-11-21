// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Property tests of `uuid` (proposal 8.4, properties 5 and 6; property
//! 7, the generator under random clocks, is in `uuid_v7.rs`):
//!
//! - text and binary forms round-trip, and the order of values is the
//!   order of text;
//! - the three parsers never panic, on mutated, random, huge and
//!   non-UTF-8 input, and say `Ok` exactly for well-formed text. "Well
//!   formed" is decided by a second reader written here, which shares no
//!   code with the library;
//! - generated UUIDs are unique.

mod common;

use std::collections::BTreeSet;

use common::{Rng, mutate};
use xbase::error::codes;
use xbase::{Error, Uuid};

// ------------------------------------------------------- the second reader

fn hex_number(digits: &[u8]) -> Option<u128> {
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    u128::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
}

/// The `8-4-4-4-12` form, read group by group.
fn reference_strict(text: &[u8]) -> Option<u128> {
    if text.len() != 36 {
        return None;
    }
    let groups: Vec<&[u8]> = text.split(|&b| b == b'-').collect();
    let lengths: Vec<usize> = groups.iter().map(|g| g.len()).collect();
    if lengths != [8, 4, 4, 4, 12] {
        return None;
    }
    let mut value = 0u128;
    for group in groups {
        value = (value << (4 * group.len())) | hex_number(group)?;
    }
    Some(value)
}

/// The rules of `parse_lenient` as its documentation states them.
fn reference_lenient(text: &[u8]) -> Option<u128> {
    if text.first() == Some(&b'{') || text.last() == Some(&b'}') {
        if text.len() < 2 || text[0] != b'{' || text[text.len() - 1] != b'}' {
            return None;
        }
        return reference_strict(&text[1..text.len() - 1]);
    }
    match text.len() {
        36 => reference_strict(text),
        32 => hex_number(text),
        45 => {
            let (prefix, rest) = text.split_at(9);
            if !prefix.eq_ignore_ascii_case(b"urn:uuid:") {
                return None;
            }
            reference_strict(rest)
        }
        _ => None,
    }
}

/// Checks one result against the second reader, and an error against
/// the rules for errors.
#[track_caller]
fn check(result: Result<Uuid, Error>, expected: Option<u128>, input: &[u8], lenient: bool) {
    match (result, expected) {
        (Ok(uuid), Some(value)) => assert_eq!(uuid.to_u128(), value),
        (Ok(uuid), None) => panic!("{uuid} was read from text that is not well formed: {input:?}"),
        (Err(error), Some(_)) => panic!("well-formed text was refused: {error}: {input:?}"),
        (Err(error), None) => {
            let code = error.code();
            if code == codes::UUID_INVALID_CHAR {
                // The position is inside the text and names a byte that
                // is not a hex digit; every digit before it, hyphens and
                // the lenient frame apart, is one.
                let position = error.position().expect("a position") as usize;
                let byte = *input.get(position).expect("a position inside the text");
                assert!(!byte.is_ascii_hexdigit() && byte != b'-');
                if !lenient {
                    assert!(
                        input[..position]
                            .iter()
                            .all(|b| b.is_ascii_hexdigit() || *b == b'-')
                    );
                }
            } else {
                assert!(
                    code == codes::UUID_INVALID_LENGTH || code == codes::UUID_INVALID_FORMAT,
                    "{code}"
                );
                assert_eq!(error.position(), None);
                if !lenient {
                    assert_eq!(code == codes::UUID_INVALID_LENGTH, input.len() != 36);
                }
            }
            // One line, and nothing that is not plain ASCII.
            let text = format!("{error} {error:?}");
            assert!(text.is_ascii() && !text.contains('\n'));
        }
    }
}

/// Runs all three parsers on bytes. The two that take `&str` get the
/// bytes when they are UTF-8, and a lossy copy otherwise.
#[track_caller]
fn check_all(input: &[u8]) {
    check(
        Uuid::parse_bytes(input),
        reference_strict(input),
        input,
        false,
    );
    let lossy = String::from_utf8_lossy(input);
    let text = lossy.as_bytes();
    check(Uuid::parse(&lossy), reference_strict(text), text, false);
    check(
        Uuid::parse_lenient(&lossy),
        reference_lenient(text),
        text,
        true,
    );
    check(lossy.parse::<Uuid>(), reference_strict(text), text, false);
    // The slice form takes 16 bytes of anything, and nothing else.
    assert_eq!(Uuid::from_slice(input).is_ok(), input.len() == 16);
}

/// One of the text forms of a random UUID, in a random letter case.
fn some_form(rng: &mut Rng) -> String {
    let uuid = Uuid::from_u128(rng.next_u128());
    let text = match rng.below(6) {
        0 | 1 => uuid.to_string(),
        2 => uuid.to_upper(),
        3 => uuid.to_simple(),
        4 => uuid.to_urn(),
        _ => format!("{{{uuid}}}"),
    };
    match rng.below(3) {
        0 => text,
        1 => text.to_ascii_uppercase(),
        _ => String::from_utf8(mutate::swap_case(rng, text.as_bytes())).unwrap(),
    }
}

// ----------------------------------------------------------------- property 5

#[test]
fn text_and_binary_round_trip() {
    let mut rng = Rng::new(common::DEFAULT_SEED);
    for case in 0..common::DEFAULT_CASES {
        let value = match case % 5 {
            0 => rng.next_u128() >> rng.below(128),
            1 => !(rng.next_u128() >> rng.below(128)),
            _ => rng.next_u128(),
        };
        let uuid = Uuid::from_u128(value);
        // Binary.
        assert_eq!(uuid.to_u128(), value);
        assert_eq!(Uuid::from_bytes(uuid.to_bytes()), uuid);
        assert_eq!(Uuid::from_slice(uuid.as_ref()).unwrap(), uuid);
        assert_eq!(Uuid::from(u128::from(uuid)), uuid);
        // Text, every form, both parsers where the form allows.
        let text = uuid.to_string();
        assert_eq!(Uuid::parse(&text).unwrap(), uuid);
        assert_eq!(Uuid::parse_bytes(text.as_bytes()).unwrap(), uuid);
        assert_eq!(text.parse::<Uuid>().unwrap(), uuid);
        assert_eq!(Uuid::parse(&uuid.to_upper()).unwrap(), uuid);
        let mut buffer = [0u8; 36];
        assert_eq!(Uuid::parse(uuid.encode_into(&mut buffer)).unwrap(), uuid);
        for form in [
            text.clone(),
            uuid.to_upper(),
            uuid.to_simple(),
            uuid.to_simple().to_ascii_uppercase(),
            uuid.to_urn(),
            uuid.to_urn().to_ascii_uppercase(),
            format!("{{{text}}}"),
        ] {
            assert_eq!(Uuid::parse_lenient(&form).unwrap(), uuid, "{form}");
            assert_eq!(reference_lenient(form.as_bytes()), Some(value));
        }
        // Text to value to text: the canonical form comes back.
        assert_eq!(Uuid::parse(&text).unwrap().to_string(), text);
        assert_eq!(format!("{uuid:?}"), format!("Uuid({text})"));
    }
}

#[test]
fn order_of_values_is_order_of_text() {
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 0x55);
    let mut uuids: Vec<Uuid> = (0..2_000)
        .map(|n| match n % 3 {
            0 => Uuid::from_u128(rng.next_u128()),
            // Close neighbours: a shared prefix of random length.
            1 => Uuid::from_u128(u128::MAX >> rng.below(129).min(127) ^ rng.next_u128() >> 100),
            _ => Uuid::v7_from_parts(1_645_557_742_000 + rng.below(3), {
                let mut random = [0u8; 10];
                rng.fill(&mut random);
                random
            })
            .unwrap(),
        })
        .collect();
    uuids.extend([Uuid::NIL, Uuid::MAX]);

    let mut by_value = uuids.clone();
    by_value.sort();
    let mut by_text = uuids.clone();
    by_text.sort_by_key(|uuid| uuid.to_string());
    let mut by_bytes = uuids.clone();
    by_bytes.sort_by_key(|uuid| uuid.to_bytes());
    let mut by_number = uuids.clone();
    by_number.sort_by_key(|uuid| uuid.to_u128());
    assert_eq!(by_value, by_text);
    assert_eq!(by_value, by_bytes);
    assert_eq!(by_value, by_number);
    assert_eq!(by_value.first(), Some(&Uuid::NIL));
    assert_eq!(by_value.last(), Some(&Uuid::MAX));

    for _ in 0..common::DEFAULT_CASES {
        let (a, b) = (*rng.pick(&uuids), *rng.pick(&uuids));
        assert_eq!(a.cmp(&b), a.to_string().cmp(&b.to_string()));
        assert_eq!(a.cmp(&b), a.to_u128().cmp(&b.to_u128()));
    }
}

// ----------------------------------------------------------------- property 6

#[test]
fn mutated_text_never_panics_and_ok_means_well_formed() {
    let mut rng = Rng::new(common::DEFAULT_SEED);
    let (mut accepted, mut refused) = (0u32, 0u32);
    for _ in 0..common::DEFAULT_CASES {
        let mut text = some_form(&mut rng).into_bytes();
        for _ in 0..rng.range(0, 3) {
            text = mutate::any(&mut rng, &text);
        }
        check_all(&text);
        match reference_lenient(String::from_utf8_lossy(&text).as_bytes()) {
            Some(_) => accepted += 1,
            None => refused += 1,
        }
    }
    // Both sides of the property were met.
    assert!(accepted > 500, "{accepted}");
    assert!(refused > 500, "{refused}");
}

#[test]
fn each_mutator_on_each_form() {
    type Mutator = fn(&mut Rng, &[u8]) -> Vec<u8>;
    let mutators: [Mutator; 8] = [
        mutate::flip_bit,
        mutate::delete,
        mutate::insert,
        mutate::repeat,
        mutate::swap_case,
        mutate::add_padding,
        mutate::add_whitespace,
        mutate::cut_in_char,
    ];
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 0xAA);
    for mutator in mutators {
        for _ in 0..1_000 {
            let text = some_form(&mut rng);
            check_all(&mutator(&mut rng, text.as_bytes()));
        }
    }
}

#[test]
fn random_bytes_never_panic() {
    let mut rng = Rng::new(common::DEFAULT_SEED);
    for _ in 0..common::DEFAULT_CASES {
        check_all(&rng.byte_string());
    }
    // The lengths that matter, with random bytes and with bytes from the
    // alphabet a UUID text is made of.
    let alphabet = b"0123456789abcdefABCDEF---{}urn:uid: gG\n";
    for len in [
        0usize, 1, 15, 16, 17, 31, 32, 33, 35, 36, 37, 38, 39, 44, 45, 46, 47,
    ] {
        for _ in 0..300 {
            check_all(&rng.bytes(len));
            check_all(rng.ascii_from(alphabet, len).as_bytes());
        }
    }
    // Random strings, often with hostile characters.
    for _ in 0..common::DEFAULT_CASES {
        let text = rng.string(48);
        check_all(text.as_bytes());
    }
}

#[test]
fn every_single_byte_change_of_a_valid_text() {
    // All 256 values at all places of all forms: 41 216 texts.
    let uuid = Uuid::from_u128(0x017f22e2_79b0_7cc3_98c4_dc0c0c07398f);
    for form in [
        uuid.to_string(),
        uuid.to_simple(),
        uuid.to_urn(),
        format!("{{{uuid}}}"),
    ] {
        for place in 0..form.len() {
            for byte in 0..=255u8 {
                let mut text = form.clone().into_bytes();
                text[place] = byte;
                check_all(&text);
            }
        }
    }
}

#[test]
fn huge_and_odd_input_never_panics() {
    const MIB: usize = 1 << 20;
    let valid = "017f22e2-79b0-7cc3-98c4-dc0c0c07398f";
    let mut inputs: Vec<Vec<u8>> = vec![
        vec![b'a'; MIB],
        vec![b'-'; MIB],
        vec![b'{'; MIB],
        vec![b'}'; MIB],
        vec![0x00; MIB],
        vec![0xFF; MIB],
        vec![b' '; MIB],
        "é".repeat(MIB / 2).into_bytes(),
        "😀".repeat(MIB / 4).into_bytes(),
        "urn:uuid:".repeat(MIB / 9).into_bytes(),
        valid.repeat(MIB / 36).into_bytes(),
        format!("{{{}}}", "0".repeat(MIB)).into_bytes(),
        format!("urn:uuid:{}", "0".repeat(MIB)).into_bytes(),
        format!("{valid}{}", " ".repeat(MIB)).into_bytes(),
        format!("{}{valid}", "\n".repeat(MIB)).into_bytes(),
    ];
    // Short and odd.
    for text in [
        "",
        "-",
        "----",
        "{",
        "}",
        "{}",
        "}{",
        "{{}}",
        "urn:uuid:",
        "URN:UUID:",
        "urn:uuid:{}",
        "{urn:uuid:}",
        "\0",
        "\u{FEFF}",
        "0",
        "g",
    ] {
        inputs.push(text.as_bytes().to_vec());
    }
    // Non-UTF-8 of the lengths that matter: lone continuation bytes, cut
    // characters, surrogates, overlong forms.
    for len in [1usize, 16, 32, 36, 38, 45] {
        for pattern in [
            &b"\x80"[..],
            b"\xC3",
            b"\xE2\x82",
            b"\xF0\x9F\x98",
            b"\xED\xA0\x80",
            b"\xC0\xAF",
        ] {
            let bytes: Vec<u8> = pattern.iter().copied().cycle().take(len).collect();
            inputs.push(bytes);
        }
    }
    for input in &inputs {
        check_all(input);
    }
    // Every input above is refused by the strict parsers.
    for input in &inputs {
        assert!(Uuid::parse_bytes(input).is_err());
    }
}

// ----------------------------------------------------------------- uniqueness

#[cfg(unix)]
#[test]
fn generated_ids_are_unique() {
    // 10 000 of each kind. For version 4, a repeat among 122 random bits
    // has a chance below 2^-90. Version 7 cannot repeat by design.
    let mut seen = BTreeSet::new();
    for _ in 0..common::DEFAULT_CASES {
        assert!(seen.insert(Uuid::v4().unwrap()));
    }
    for _ in 0..common::DEFAULT_CASES {
        assert!(seen.insert(Uuid::v7().unwrap()));
    }
    let mut generator = xbase::uuid::UuidV7Generator::new();
    let mut own = BTreeSet::new();
    for _ in 0..common::DEFAULT_CASES {
        assert!(own.insert(generator.next().unwrap()));
    }
    assert_eq!(seen.len(), 2 * common::DEFAULT_CASES);
    // Each text form is unique too, and reads back to its UUID.
    let texts: BTreeSet<String> = seen.iter().map(Uuid::to_string).collect();
    assert_eq!(texts.len(), seen.len());
    // The random part of version 7 is fresh each time: among 10 000
    // values of 62 bits a repeat has a chance below 2^-35 per run. This
    // is the one check here with a real chance of a false failure, so
    // it only asks that almost all differ.
    let tails: BTreeSet<u64> = own.iter().map(|u| (u.to_u128() as u64) << 2).collect();
    assert!(tails.len() > common::DEFAULT_CASES - 3);
}

#[test]
fn ids_from_parts_are_unique_when_the_parts_differ() {
    let mut rng = Rng::new(common::DEFAULT_SEED);
    let mut seen = BTreeSet::new();
    for _ in 0..common::DEFAULT_CASES {
        // 122 bits of the test generator: no repeat in 10 000.
        assert!(seen.insert(Uuid::v4_from_bytes(rng.next_u128().to_be_bytes())));
        assert!(seen.insert(Uuid::v8_from_bytes(rng.next_u128().to_be_bytes())));
    }
    // One generator, one clock value, the same random bytes every time:
    // the counter alone keeps the UUIDs apart.
    let mut generator = xbase::uuid::UuidV7Generator::new();
    let mut own = BTreeSet::new();
    for _ in 0..common::DEFAULT_CASES {
        assert!(own.insert(generator.next_from_parts(1_000, [0x42; 10]).unwrap()));
    }
}
