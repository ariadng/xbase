// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Tests of `uuid`: catalogue 7.7 of the proposal, items U1 to U5 and
//! U17 to U38 (the version 7 generator is in `uuid_v7.rs`), the vectors
//! of RFC 9562 (proposal 8.2), and the rule that no error holds input.
//!
//! Items U39 to U42 are not in the catalogue. They were added by this
//! package for cases the catalogue leaves open. U48 and U51 were added
//! after the wave 2 review.

mod common;

use std::collections::BTreeSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use common::Rng;
use xbase::error::codes;
use xbase::uuid::{Variant, Version};
use xbase::{Attr, Error, ErrorKind, Uuid};

/// The version 7 vector of RFC 9562 A.6, lower case.
const V7: &str = "017f22e2-79b0-7cc3-98c4-dc0c0c07398f";
/// The version 1 vector of RFC 9562 A.1, lower case.
const V1: &str = "c232ab00-9414-11ec-b3c8-9f6bdeced846";
/// The version 6 vector of RFC 9562 A.5, lower case.
const V6: &str = "1ec9414c-232a-6b00-b3c8-9f6bdeced846";
/// The version 4 vector of RFC 9562 A.3.
const V4: &str = "919108f7-52d1-4320-9bac-f847db4148a8";

/// The ten vectors of proposal 8.2, exactly as RFC 9562 prints them
/// (compared with the RFC text on 2026-11-21), and the version of each.
const RFC_VECTORS: [(&str, &str, Option<u8>); 10] = [
    ("A.1", "C232AB00-9414-11EC-B3C8-9F6BDECED846", Some(1)),
    ("A.2", "5df41881-3aed-3515-88a7-2f4a814cf09e", Some(3)),
    ("A.3", "919108f7-52d1-4320-9bac-f847db4148a8", Some(4)),
    ("A.4", "2ed6657d-e927-568b-95e1-2665a8aea6a2", Some(5)),
    ("A.5", "1EC9414C-232A-6B00-B3C8-9F6BDECED846", Some(6)),
    ("A.6", "017F22E2-79B0-7CC3-98C4-DC0C0C07398F", Some(7)),
    ("B.1", "2489E9AD-2EE2-8E00-8EC9-32D5F69181C0", Some(8)),
    ("B.2", "5c146b14-3c52-8afd-938a-375d0df1fbf6", Some(8)),
    ("5.9", "00000000-0000-0000-0000-000000000000", None),
    ("5.10", "FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF", None),
];

fn id(text: &str) -> Uuid {
    Uuid::parse(text).expect("the text is a UUID")
}

fn error_of<T: std::fmt::Debug>(result: xbase::Result<T>) -> Error {
    result.expect_err("the call must fail")
}

#[track_caller]
fn assert_length(error: &Error) {
    assert_eq!(error.code(), codes::UUID_INVALID_LENGTH);
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert_eq!(error.position(), None);
    // The length of what was given, and nothing else (U48 checks the
    // number).
    let keys: Vec<&str> = error.attrs().map(|(key, _)| key).collect();
    assert_eq!(keys, ["length"]);
}

/// What a parser must answer: the value, or the code with the
/// attribute `position` or `length`.
type Answer = Result<u128, (&'static str, Option<u64>, Option<usize>)>;

/// The rules of the `8-4-4-4-12` form, written a second time. `offset`
/// is where `text` begins in what was given, `given` is the length of
/// what was given.
fn model_hyphenated(text: &[u8], offset: usize, given: usize) -> Answer {
    if text.len() != 36 {
        return Err((codes::UUID_INVALID_LENGTH, None, Some(given)));
    }
    let hyphen_places = [8usize, 13, 18, 23];
    for (index, &byte) in text.iter().enumerate() {
        if (byte == b'-') != hyphen_places.contains(&index) {
            return Err((codes::UUID_INVALID_FORMAT, None, None));
        }
    }
    let mut value = 0u128;
    for (index, &byte) in text.iter().enumerate() {
        if hyphen_places.contains(&index) {
            continue;
        }
        match (byte as char).to_digit(16) {
            Some(digit) => value = value * 16 + u128::from(digit),
            None => {
                return Err((
                    codes::UUID_INVALID_CHAR,
                    Some((offset + index) as u64),
                    None,
                ));
            }
        }
    }
    Ok(value)
}

/// The rules of `parse_lenient`, written a second time from its docs:
/// braces first, then the length, then the prefix, then hyphens, then
/// digits.
fn model_lenient(text: &[u8]) -> Answer {
    let given = text.len();
    if text.first() == Some(&b'{') || text.last() == Some(&b'}') {
        if given < 2 || text[0] != b'{' || text[given - 1] != b'}' {
            return Err((codes::UUID_INVALID_FORMAT, None, None));
        }
        return model_hyphenated(&text[1..given - 1], 1, given);
    }
    match given {
        36 => model_hyphenated(text, 0, given),
        32 => {
            if text.contains(&b'-') {
                return Err((codes::UUID_INVALID_FORMAT, None, None));
            }
            let mut value = 0u128;
            for (index, &byte) in text.iter().enumerate() {
                match (byte as char).to_digit(16) {
                    Some(digit) => value = value * 16 + u128::from(digit),
                    None => return Err((codes::UUID_INVALID_CHAR, Some(index as u64), None)),
                }
            }
            Ok(value)
        }
        45 => {
            if !text[..9].eq_ignore_ascii_case(b"urn:uuid:") {
                return Err((codes::UUID_INVALID_FORMAT, None, None));
            }
            model_hyphenated(&text[9..], 9, given)
        }
        _ => Err((codes::UUID_INVALID_LENGTH, None, Some(given))),
    }
}

#[track_caller]
fn assert_answer(result: xbase::Result<Uuid>, want: &Answer, what: &dyn std::fmt::Debug) {
    match (result, want) {
        (Ok(uuid), Ok(value)) => assert_eq!(uuid.to_u128(), *value, "{what:?}"),
        (Err(error), Err((code, position, length))) => {
            assert_eq!(error.code(), *code, "{what:?}");
            assert_eq!(error.kind(), ErrorKind::InvalidInput, "{what:?}");
            assert_eq!(error.position(), *position, "{what:?}");
            assert_eq!(
                error.attr("length"),
                length.map(Attr::from).as_ref(),
                "{what:?}"
            );
            assert_eq!(
                error.attrs().count(),
                usize::from(position.is_some()) + usize::from(length.is_some()),
                "{what:?}"
            );
        }
        (got, want) => panic!("{what:?}: got {got:?}, want {want:?}"),
    }
}

#[track_caller]
fn assert_format(error: &Error) {
    assert_eq!(error.code(), codes::UUID_INVALID_FORMAT);
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert_eq!(error.position(), None);
}

#[track_caller]
fn assert_char(error: &Error, position: u64) {
    assert_eq!(error.code(), codes::UUID_INVALID_CHAR);
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert_eq!(error.position(), Some(position));
}

/// `text` with the byte at `at` replaced.
fn with_byte(text: &str, at: usize, byte: u8) -> Vec<u8> {
    let mut bytes = text.as_bytes().to_vec();
    bytes[at] = byte;
    bytes
}

/// The three strict entry points and the two traits must agree.
#[track_caller]
fn strict_error(text: &[u8]) -> Error {
    let from_bytes = error_of(Uuid::parse_bytes(text));
    if let Ok(text) = std::str::from_utf8(text) {
        for other in [
            error_of(Uuid::parse(text)),
            error_of(text.parse::<Uuid>()),
            error_of(Uuid::try_from(text)),
        ] {
            assert_eq!(other.code(), from_bytes.code());
            assert_eq!(other.position(), from_bytes.position());
        }
    }
    from_bytes
}

/// Days from 1970-01-01 to a date of the Gregorian calendar, counted
/// with plain loops: a second opinion that shares nothing with the
/// library.
fn days_from_1970(year: i64, month: u32, day: u32) -> i64 {
    fn leap(year: i64) -> bool {
        (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
    }
    fn days_in_year(year: i64) -> i64 {
        if leap(year) { 366 } else { 365 }
    }
    let mut days = 0i64;
    if year >= 1970 {
        for y in 1970..year {
            days += days_in_year(y);
        }
    } else {
        for y in year..1970 {
            days -= days_in_year(y);
        }
    }
    let lengths = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    for m in 1..month {
        days += lengths[(m - 1) as usize];
        if m == 2 && leap(year) {
            days += 1;
        }
    }
    days + i64::from(day) - 1
}

// ---------------------------------------------------------------- generation

#[cfg(unix)]
#[test]
fn v4_is_random_with_version_and_variant() {
    // U1
    let mut seen = BTreeSet::new();
    for _ in 0..1_000 {
        let uuid = Uuid::v4().unwrap();
        assert_eq!(uuid.version(), Some(Version::V4));
        assert_eq!(uuid.version_number(), 4);
        assert_eq!(uuid.variant(), Variant::Rfc);
        assert_eq!(uuid.unix_millis(), None);
        seen.insert(uuid);
    }
    // 1 000 UUIDs with 122 random bits: a repeat has a chance below 2^-100.
    assert_eq!(seen.len(), 1_000);
}

#[cfg(not(unix))]
#[test]
fn generation_is_an_error_without_a_source() {
    // U1
    for error in [
        error_of(Uuid::v4()),
        error_of(Uuid::v7()),
        error_of(xbase::uuid::UuidV7Generator::new().next()),
    ] {
        assert_eq!(error.code(), codes::RANDOM_UNSUPPORTED);
    }
}

#[test]
fn v4_from_bytes_sets_six_bits() {
    // U2
    assert_eq!(
        Uuid::v4_from_bytes([0; 16]).to_string(),
        "00000000-0000-4000-8000-000000000000"
    );
    assert_eq!(
        Uuid::v4_from_bytes([0xFF; 16]).to_string(),
        "ffffffff-ffff-4fff-bfff-ffffffffffff"
    );
    const IN_CONST: Uuid = Uuid::v4_from_bytes([0x55; 16]);
    assert_eq!(IN_CONST.to_string(), "55555555-5555-4555-9555-555555555555");

    let mut rng = Rng::new(common::DEFAULT_SEED);
    let keep: u128 = !((0xF << 76) | (0x3 << 62));
    for _ in 0..1_000 {
        let value = rng.next_u128();
        let uuid = Uuid::v4_from_bytes(value.to_be_bytes());
        assert_eq!(uuid.to_u128() & keep, value & keep);
        assert_eq!(uuid.version(), Some(Version::V4));
        assert_eq!(uuid.variant(), Variant::Rfc);
    }
}

#[test]
fn v7_from_parts_places_the_fields() {
    // U3
    assert_eq!(
        Uuid::v7_from_parts(0, [0; 10]).unwrap().to_string(),
        "00000000-0000-7000-8000-000000000000"
    );
    // rand_a 0xCC3 and rand_b 0x18C4DC0C0C07398F.
    let random = [0x0C, 0xC3, 0x18, 0xC4, 0xDC, 0x0C, 0x0C, 0x07, 0x39, 0x8F];
    let uuid = Uuid::v7_from_parts(0x017F_22E2_79B0, random).unwrap();
    assert_eq!(uuid.to_string(), V7);
    // The four bits above rand_a and the two above rand_b are dropped.
    let noisy = [0xFC, 0xC3, 0xD8, 0xC4, 0xDC, 0x0C, 0x0C, 0x07, 0x39, 0x8F];
    assert_eq!(Uuid::v7_from_parts(0x017F_22E2_79B0, noisy).unwrap(), uuid);
    // No state: the same arguments give the same UUID.
    assert_eq!(Uuid::v7_from_parts(0x017F_22E2_79B0, random).unwrap(), uuid);

    let mut rng = Rng::new(common::DEFAULT_SEED);
    for _ in 0..1_000 {
        let millis = rng.next_u64() >> 16;
        let mut random = [0u8; 10];
        rng.fill(&mut random);
        let uuid = Uuid::v7_from_parts(millis, random).unwrap();
        let value = uuid.to_u128();
        assert_eq!((value >> 80) as u64, millis);
        assert_eq!((value >> 76) & 0xF, 7);
        let rand_a = u16::from_be_bytes([random[0], random[1]]) & 0x0FFF;
        assert_eq!(((value >> 64) & 0xFFF) as u16, rand_a);
        assert_eq!((value >> 62) & 0x3, 0b10);
        let rand_b = u64::from_be_bytes(random[2..].try_into().unwrap()) & (u64::MAX >> 2);
        assert_eq!((value as u64) & (u64::MAX >> 2), rand_b);
        assert_eq!(uuid.version(), Some(Version::V7));
        assert_eq!(uuid.unix_millis(), Some(millis as i64));
    }
}

#[test]
fn v7_from_parts_time_limits() {
    // U4
    let last = (1u64 << 48) - 1;
    let uuid = Uuid::v7_from_parts(last, [0; 10]).unwrap();
    assert_eq!(uuid.to_string(), "ffffffff-ffff-7000-8000-000000000000");
    assert_eq!(uuid.unix_millis(), Some(last as i64));
    for millis in [1u64 << 48, (1 << 48) + 1, 1 << 63, u64::MAX] {
        let error = error_of(Uuid::v7_from_parts(millis, [0xFF; 10]));
        assert_eq!(error.code(), codes::CLOCK_TOO_FAR);
        assert_eq!(error.kind(), ErrorKind::OutOfRange);
    }
}

#[test]
fn v8_from_bytes_sets_six_bits() {
    // U5
    assert_eq!(
        Uuid::v8_from_bytes([0; 16]).to_string(),
        "00000000-0000-8000-8000-000000000000"
    );
    assert_eq!(
        Uuid::v8_from_bytes([0xFF; 16]).to_string(),
        "ffffffff-ffff-8fff-bfff-ffffffffffff"
    );
    const IN_CONST: Uuid = Uuid::v8_from_bytes([0x55; 16]);
    assert_eq!(IN_CONST.to_string(), "55555555-5555-8555-9555-555555555555");

    let mut rng = Rng::new(common::DEFAULT_SEED);
    let changed: u128 = (0xF << 76) | (0x3 << 62);
    for _ in 0..1_000 {
        let value = rng.next_u128();
        let uuid = Uuid::v8_from_bytes(value.to_be_bytes());
        assert_eq!(uuid.to_u128() & !changed, value & !changed);
        assert_eq!(uuid.to_u128() & changed, (0x8 << 76) | (0x2 << 62));
        assert_eq!(uuid.version(), Some(Version::V8));
        assert_eq!(uuid.variant(), Variant::Rfc);
        assert_eq!(uuid.unix_millis(), None);
    }
}

// ------------------------------------------------------------------- vectors

#[test]
fn rfc_vectors_parse_and_print() {
    // U17
    for (name, text, version) in RFC_VECTORS {
        let uuid = Uuid::parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(uuid.to_string(), text.to_ascii_lowercase(), "{name}");
        assert_eq!(uuid.to_upper(), text.to_ascii_uppercase(), "{name}");
        assert_eq!(uuid.version().map(|v| v as u8), version, "{name}");
        // Independent reading: the hex digits as one number.
        let number = u128::from_str_radix(&text.replace('-', ""), 16).unwrap();
        assert_eq!(uuid.to_u128(), number, "{name}");
        match version {
            Some(v) => {
                assert_eq!(uuid.variant(), Variant::Rfc, "{name}");
                assert_eq!(u128::from(v), (number >> 76) & 0xF, "{name}");
                assert_eq!((number >> 62) & 0x3, 0b10, "{name}");
            }
            None => assert_ne!(uuid.variant(), Variant::Rfc, "{name}"),
        }
        assert_eq!(Uuid::parse_bytes(text.as_bytes()).unwrap(), uuid);
        assert_eq!(Uuid::parse_lenient(text).unwrap(), uuid);
    }
}

#[test]
fn rfc_vectors_agree_with_their_own_facts() {
    // U17
    // Every fact below is computed here from the text of the vector with
    // plain shifts, and from the date the RFC names, not through the
    // library. A vector that was written down wrongly would fail here.
    let number = |text: &str| u128::from_str_radix(&text.replace('-', ""), 16).unwrap();

    // The time all the time-based vectors share: 2022-02-22T19:22:22Z.
    let unix_seconds = days_from_1970(2022, 2, 22) * 86_400 + 19 * 3_600 + 22 * 60 + 22;
    assert_eq!(unix_seconds, 1_645_557_742);
    // 1582-10-15 lies this many seconds before 1970.
    let gregorian_offset = -days_from_1970(1582, 10, 15) * 86_400;
    assert_eq!(gregorian_offset, 12_219_292_800);
    let ticks = ((unix_seconds + gregorian_offset) * 10_000_000) as u128;
    assert_eq!(ticks, 0x1EC_9414_C232_AB00);

    // A.1, version 1: time_low, time_mid, version, time_high.
    let v1 = number("C232AB00-9414-11EC-B3C8-9F6BDECED846");
    let (low, mid, high) = (v1 >> 96, (v1 >> 80) & 0xFFFF, (v1 >> 64) & 0x0FFF);
    assert_eq!((high << 48) | (mid << 32) | low, ticks);
    assert_eq!((v1 >> 48) & 0x3FFF, 0x33C8);
    assert_eq!(v1 & 0xFFFF_FFFF_FFFF, 0x9F6B_DECE_D846);

    // A.5, version 6: the same time in reading order, same clock
    // sequence and node.
    let v6 = number("1EC9414C-232A-6B00-B3C8-9F6BDECED846");
    assert_eq!(((v6 >> 80) << 12) | ((v6 >> 64) & 0x0FFF), ticks);
    assert_eq!(v6 & u128::from(u64::MAX), v1 & u128::from(u64::MAX));

    // A.6, version 7.
    let v7 = number("017F22E2-79B0-7CC3-98C4-DC0C0C07398F");
    assert_eq!(v7 >> 80, (unix_seconds * 1_000) as u128);
    assert_eq!(v7 >> 80, 0x017F_22E2_79B0);
    assert_eq!((v7 >> 64) & 0x0FFF, 0xCC3);
    assert_eq!(v7 & u128::from(u64::MAX >> 2), 0x18C4_DC0C_0C07_398F);

    // B.1, version 8: the RFC fills custom_a and custom_b with the same
    // moment in steps of 10 nanoseconds.
    let b1 = number("2489E9AD-2EE2-8E00-8EC9-32D5F69181C0");
    assert_eq!(
        ((b1 >> 80) << 12) | ((b1 >> 64) & 0x0FFF),
        (unix_seconds * 100_000_000) as u128
    );
    assert_eq!(b1 & u128::from(u64::MAX >> 2), 0x0EC9_32D5_F691_81C0);

    // A.2, A.4, B.2: the RFC prints the hash each one is cut from (MD5,
    // SHA-1, SHA-256 of the DNS namespace and "www.example.com"). xbase
    // has no hash, so the test starts from those printed digests; they
    // were recomputed with Python's hashlib and uuid when this test was
    // written. A.3: the RFC prints the random bytes it started from.
    let from_hash = |hash: u128, version: u128| -> u128 {
        (hash & !((0xF << 76) | (0x3 << 62))) | (version << 76) | (0x2 << 62)
    };
    assert_eq!(
        from_hash(0x5df418813aed051548a72f4a814cf09e, 3),
        number("5df41881-3aed-3515-88a7-2f4a814cf09e")
    );
    assert_eq!(
        from_hash(0x2ed6657de927468b55e12665a8aea6a2, 5),
        number("2ed6657d-e927-568b-95e1-2665a8aea6a2")
    );
    assert_eq!(
        Uuid::v8_from_bytes(0x5c146b143c524afd938a375d0df1fbf6u128.to_be_bytes()),
        id("5c146b14-3c52-8afd-938a-375d0df1fbf6")
    );
    assert_eq!(
        Uuid::v4_from_bytes(0x919108f752d133205bacf847db4148a8u128.to_be_bytes()),
        id("919108f7-52d1-4320-9bac-f847db4148a8")
    );
}

// ------------------------------------------------------------------- parsing

#[test]
fn every_letter_case_is_read() {
    // U18
    let expected = id(V7);
    for text in [
        "017f22e2-79b0-7cc3-98c4-dc0c0c07398f",
        "017F22E2-79B0-7CC3-98C4-DC0C0C07398F",
        "017f22E2-79b0-7Cc3-98C4-dC0c0C07398F",
    ] {
        for parsed in [
            Uuid::parse(text).unwrap(),
            Uuid::parse_bytes(text.as_bytes()).unwrap(),
            Uuid::parse_lenient(text).unwrap(),
        ] {
            assert_eq!(parsed, expected);
            assert_eq!(parsed.to_string(), V7);
        }
    }
    assert_eq!(
        Uuid::parse("abcdefab-cdef-abcd-efab-cdefabcdefab").unwrap(),
        Uuid::parse("ABCDEFAB-CDEF-ABCD-EFAB-CDEFABCDEFAB").unwrap()
    );
}

#[test]
fn lengths() {
    // U19
    let simple = "017f22e279b07cc398c4dc0c0c07398f";
    let braced = "{017f22e2-79b0-7cc3-98c4-dc0c0c07398f}";
    let urn = "urn:uuid:017f22e2-79b0-7cc3-98c4-dc0c0c07398f";
    assert_eq!((simple.len(), braced.len(), urn.len()), (32, 38, 45));
    for text in ["", &V7[..35], &format!("{V7}0"), simple, braced, urn] {
        assert_length(&strict_error(text.as_bytes()));
    }
    for text in [simple, braced, urn, V7] {
        assert_eq!(Uuid::parse_lenient(text).unwrap(), id(V7));
    }
    for text in ["", &V7[..35], &format!("{V7}0")] {
        assert_length(&error_of(Uuid::parse_lenient(text)));
    }
    // Every length but the right ones, with digits only.
    for len in (0..200).chain([1_000, 65_536]) {
        let text = "0".repeat(len);
        if len == 36 {
            assert_format(&strict_error(text.as_bytes()));
        } else {
            assert_length(&strict_error(text.as_bytes()));
        }
        match len {
            32 => assert_eq!(Uuid::parse_lenient(&text).unwrap(), Uuid::NIL),
            36 => assert_format(&error_of(Uuid::parse_lenient(&text))),
            45 => assert_format(&error_of(Uuid::parse_lenient(&text))),
            _ => assert_length(&error_of(Uuid::parse_lenient(&text))),
        }
    }
}

#[test]
fn hyphens_in_wrong_places() {
    // U20
    for text in [
        // A hyphen one place early, or late.
        "0123456-789ab-cdef-0123-456789abcdef",
        "012345678-9ab-cdef-0123-456789abcdef",
        // A hyphen replaced by a digit, a space, an underscore.
        "0123456789ab-cdef-0123-456789abcdef0",
        "01234567089ab-cdef-0123-456789abcdef",
        "01234567 89ab-cdef-0123-456789abcdef",
        "01234567-89ab_cdef-0123-456789abcdef",
        // A hyphen where a digit belongs.
        "-1234567-89ab-cdef-0123-456789abcdef",
        "01234567-89ab-cd-f-0123-456789abcdef",
        "01234567-89ab-cdef-0123-456789abcde-",
        "01234567--9ab-cdef-0123-456789abcdef",
        // No hyphens at all, and nothing but hyphens.
        "0123456789abcdef0123456789abcdef0123",
        "------------------------------------",
        // The groups in another order: 12-4-4-4-8.
        "0123456789ab-cdef-0123-4567-89abcdef",
    ] {
        assert_eq!(text.len(), 36);
        assert_format(&strict_error(text.as_bytes()));
        assert_format(&error_of(Uuid::parse_lenient(text)));
    }
    // Hyphens are checked before digits: a bad digit early in the text
    // does not hide a misplaced hyphen later on.
    assert_format(&strict_error(b"g1234567-89ab-cdef-0123-456789abcde-"));
    assert_format(&strict_error(b"g123456-789ab-cdef-0123-456789abcdef"));
}

#[test]
fn a_byte_that_is_no_hex_digit() {
    // U21
    let digit_places: Vec<usize> = (0..36).filter(|i| ![8, 13, 18, 23].contains(i)).collect();
    assert_eq!(digit_places.len(), 32);
    let bad = [
        b'g', b'G', b' ', b'+', 0x00, b'/', b':', b'@', b'`', b'x', b'_', b'.', 0x7F, 0x80, 0xFF,
    ];
    for &place in &digit_places {
        for byte in bad {
            let text = with_byte(V7, place, byte);
            assert_char(&strict_error(&text), place as u64);
            if let Ok(text) = std::str::from_utf8(&text) {
                assert_char(&error_of(Uuid::parse_lenient(text)), place as u64);
            }
        }
    }
    // The lowest position is reported.
    assert_char(&strict_error(b"017f22e2-7zb0-7cc3-98c4-dc0c0c0z398f"), 10);
    // All 256 byte values at one place: only the 22 hex digits pass.
    let passed = (0..=255u8)
        .filter(|&byte| Uuid::parse_bytes(&with_byte(V7, 5, byte)).is_ok())
        .collect::<Vec<u8>>();
    assert_eq!(passed, b"0123456789ABCDEFabcdef");
}

#[test]
fn no_white_space_anywhere() {
    // U22
    for space in [
        " ", "\t", "\n", "\r", "\r\n", "\u{0B}", "\u{0C}", "\u{A0}", "\u{2028}", "\u{FEFF}",
    ] {
        for form in [
            V7.to_string(),
            id(V7).to_simple(),
            id(V7).to_urn(),
            format!("{{{V7}}}"),
        ] {
            let mut texts = vec![format!("{space}{form}"), format!("{form}{space}")];
            texts.push(format!("{space}{form}{space}"));
            // In the middle too, also in place of one character.
            let (left, right) = form.split_at(form.len() / 2);
            texts.push(format!("{left}{space}{right}"));
            texts.push(format!("{left}{space}{}", &right[1..]));
            for text in texts {
                assert!(Uuid::parse(&text).is_err());
                assert!(Uuid::parse_bytes(text.as_bytes()).is_err());
                let error = error_of(Uuid::parse_lenient(&text));
                assert!(
                    [
                        codes::UUID_INVALID_LENGTH,
                        codes::UUID_INVALID_CHAR,
                        codes::UUID_INVALID_FORMAT
                    ]
                    .contains(&error.code())
                );
            }
        }
    }
    // The plain cases, with their exact errors.
    assert_length(&strict_error(format!(" {V7}").as_bytes()));
    assert_length(&strict_error(format!("{V7}\n").as_bytes()));
    assert_char(&strict_error(format!(" {}", &V7[1..]).as_bytes()), 0);
    assert_char(&strict_error(format!("{}\t", &V7[..35]).as_bytes()), 35);
    assert_length(&error_of(Uuid::parse_lenient(&format!("{V7} "))));
    let simple = id(V7).to_simple();
    assert_char(
        &error_of(Uuid::parse_lenient(&format!(" {}", &simple[1..]))),
        0,
    );
}

#[test]
fn text_that_is_not_ascii() {
    // U23
    // 36 characters, one of them two bytes long: 37 bytes.
    let text = format!("é{}", &V7[1..]);
    assert_eq!((text.chars().count(), text.len()), (36, 37));
    assert_length(&strict_error(text.as_bytes()));
    assert_length(&error_of(Uuid::parse_lenient(&text)));

    // 36 bytes with a two-byte character in place of two digits.
    let text = format!("é{}", &V7[2..]);
    assert_eq!(text.len(), 36);
    assert_char(&strict_error(text.as_bytes()), 0);
    assert_char(&error_of(Uuid::parse_lenient(&text)), 0);
    let text = format!("{}é{}", &V7[..30], &V7[32..]);
    assert_eq!(text.len(), 36);
    assert_char(&strict_error(text.as_bytes()), 30);
    // Three and four bytes long, and at the very end.
    let text = format!("{}€{}", &V7[..14], &V7[17..]);
    assert_char(&strict_error(text.as_bytes()), 14);
    let text = format!("{}😀", &V7[..32]);
    assert_eq!(text.len(), 36);
    assert_char(&strict_error(text.as_bytes()), 32);

    // Full-width digits (three bytes each) are not digits.
    let wide = "０１７ｆ２２ｅ２-79b0-7cc3-98c4-dc0c0c07398f";
    assert_length(&strict_error(wide.as_bytes()));
    assert!(Uuid::parse_lenient(wide).is_err());
    let wide_36 = "０１７ｆ２２ｅ２７９ｂ０";
    assert_eq!(wide_36.len(), 36);
    // 36 bytes, so the length is right; the four hyphen places hold
    // parts of wide characters, and the hyphen rule comes before the
    // digit rule (U39): `invalid_format`, not the `invalid_char` the
    // catalogue names for U23. (The edge-case audit found only
    // `is_err()` here.)
    assert_format(&strict_error(wide_36.as_bytes()));
    assert_format(&error_of(Uuid::parse_lenient(wide_36)));
    assert_format(&error_of(wide_36.parse::<Uuid>()));
    let wide_32 = format!("０{}", &id(V7).to_simple()[3..]);
    assert_eq!(wide_32.len(), 32);
    assert_char(&error_of(Uuid::parse_lenient(&wide_32)), 0);
    // Other digits and look-alikes.
    for look_alike in ["٣", "०", "а", "Ａ", "ⅰ"] {
        let text = format!("{look_alike}{}", &V7[look_alike.len()..]);
        assert_eq!(text.len(), 36);
        assert_char(&strict_error(text.as_bytes()), 0);
    }
}

#[test]
fn a_wide_character_over_a_hyphen_place() {
    // U39
    // Not in the catalogue: U23 asks for `invalid_char` for 36 bytes with
    // a multi-byte character, U20 says hyphens are checked first. When
    // the character covers a hyphen place, the hyphen rule decides.
    let text = format!("{}é{}", &V7[..8], &V7[10..]);
    assert_eq!(text.len(), 36);
    assert_format(&strict_error(text.as_bytes()));
    assert_format(&error_of(Uuid::parse_lenient(&text)));
    let text = format!("{}é{}", &V7[..7], &V7[9..]);
    assert_format(&strict_error(text.as_bytes()));
}

#[test]
fn lenient_forms() {
    // U24
    let expected = id(V7);
    let simple = expected.to_simple();
    let upper = V7.to_ascii_uppercase();

    // The URN prefix in any letter case.
    for prefix in [
        "urn:uuid:",
        "URN:UUID:",
        "Urn:Uuid:",
        "uRN:uuID:",
        "urn:UUID:",
    ] {
        assert_eq!(
            Uuid::parse_lenient(&format!("{prefix}{V7}")).unwrap(),
            expected
        );
        assert_eq!(
            Uuid::parse_lenient(&format!("{prefix}{upper}")).unwrap(),
            expected
        );
        // The prefix before the simple form is refused.
        assert_length(&error_of(Uuid::parse_lenient(&format!("{prefix}{simple}"))));
    }
    // Braces.
    assert_eq!(Uuid::parse_lenient(&format!("{{{V7}}}")).unwrap(), expected);
    assert_eq!(
        Uuid::parse_lenient(&format!("{{{upper}}}")).unwrap(),
        expected
    );
    // One brace without the other.
    assert_format(&error_of(Uuid::parse_lenient(&format!("{{{V7}"))));
    assert_format(&error_of(Uuid::parse_lenient(&format!("{V7}}}"))));
    assert_format(&error_of(Uuid::parse_lenient(&format!("{{{simple}"))));
    assert_format(&error_of(Uuid::parse_lenient(&format!("{simple}}}"))));
    assert_format(&error_of(Uuid::parse_lenient("{")));
    assert_format(&error_of(Uuid::parse_lenient("}")));
    // Braces the wrong way round are not braces: 38 bytes of nothing.
    assert_length(&error_of(Uuid::parse_lenient(&format!("}}{V7}{{"))));
    // Braces around a URN, in both nestings.
    assert_length(&error_of(Uuid::parse_lenient(&format!(
        "{{urn:uuid:{V7}}}"
    ))));
    // Ends with a brace and does not begin with one.
    assert_format(&error_of(Uuid::parse_lenient(&format!(
        "urn:uuid:{{{V7}}}"
    ))));
    // The simple form with one hyphen: left in, or in place of a digit.
    assert_length(&error_of(Uuid::parse_lenient(&format!(
        "{}-{}",
        &simple[..8],
        &simple[8..]
    ))));
    assert_format(&error_of(Uuid::parse_lenient(&format!(
        "{}-{}",
        &simple[..8],
        &simple[9..]
    ))));
    // None of these is read by the strict parser.
    for text in [
        simple.clone(),
        format!("urn:uuid:{V7}"),
        format!("{{{V7}}}"),
    ] {
        assert_length(&strict_error(text.as_bytes()));
    }
}

#[test]
fn lenient_forms_the_catalogue_leaves_open() {
    // U40
    // Not in the catalogue: the exact answers of `parse_lenient` for the
    // combinations U24 does not name.
    let simple = id(V7).to_simple();
    // Braces hold the hyphenated form only.
    assert_length(&error_of(Uuid::parse_lenient(&format!("{{{simple}}}"))));
    assert_length(&error_of(Uuid::parse_lenient(&format!("{{{{{V7}}}}}"))));
    assert_length(&error_of(Uuid::parse_lenient("{}")));
    assert_length(&error_of(Uuid::parse_lenient(&format!("{{ {V7}}}"))));
    // 45 bytes need the prefix, exactly.
    for prefix in [
        "urn:uuix:",
        "urn-uuid:",
        "uuid:urn:",
        "urn:uuid ",
        "urn:guid:",
        "ｕrn:uu:",
    ] {
        assert_eq!(prefix.len(), 9);
        assert_format(&error_of(Uuid::parse_lenient(&format!("{prefix}{V7}"))));
    }
    // A double prefix, half a prefix, the prefix alone, or at the end.
    assert_length(&error_of(Uuid::parse_lenient(&format!(
        "urn:uuid:urn:uuid:{V7}"
    ))));
    assert_length(&error_of(Uuid::parse_lenient(&format!("uuid:{V7}"))));
    assert_length(&error_of(Uuid::parse_lenient("urn:uuid:")));
    assert_format(&error_of(Uuid::parse_lenient(&format!("{V7}urn:uuid:"))));
    // Positions count from the start of the whole text.
    let bad = V7.replace('f', "g");
    let first = bad.find('g').unwrap() as u64;
    assert_char(&error_of(Uuid::parse_lenient(&bad)), first);
    assert_char(
        &error_of(Uuid::parse_lenient(&format!("{{{bad}}}"))),
        first + 1,
    );
    assert_char(
        &error_of(Uuid::parse_lenient(&format!("URN:uuid:{bad}"))),
        first + 9,
    );
    assert_char(&error_of(Uuid::parse_lenient(&simple.replace('f', "G"))), 3);
    // A misplaced hyphen inside braces or after the prefix.
    let moved = "017f22e-279b0-7cc3-98c4-dc0c0c07398f";
    assert_format(&error_of(Uuid::parse_lenient(&format!("{{{moved}}}"))));
    assert_format(&error_of(Uuid::parse_lenient(&format!("urn:uuid:{moved}"))));
}

#[test]
fn parse_bytes_with_invalid_utf8() {
    // U25
    let cases: [&[u8]; 6] = [
        b"\xFF17f22e2-79b0-7cc3-98c4-dc0c0c07398f",
        b"017f22e2-79b0-7cc3-98c4-dc0c0c07398\xC3",
        b"017f22e2-79b0-7cc3-98c4-\xED\xA0\x80c0c07398f",
        b"\x80\x80\x80\x80\x80\x80\x80\x80-\x80\x80\x80\x80-\x80\x80\x80\x80-\x80\x80\x80\x80-\x80\x80\x80\x80\x80\x80\x80\x80\x80\x80\x80\x80",
        b"\xF0\x9F\x98",
        b"017f22e2-79b0-7cc3-98c4-dc0c0c07398f\xFF",
    ];
    let expected = [Some(0), Some(35), Some(24), Some(0), None, None];
    for (text, position) in cases.iter().zip(expected) {
        assert!(std::str::from_utf8(text).is_err());
        let error = error_of(Uuid::parse_bytes(text));
        match position {
            Some(position) => assert_char(&error, position),
            None => assert_length(&error),
        }
    }
    // An invalid byte on a hyphen place.
    assert_format(&error_of(Uuid::parse_bytes(
        b"017f22e2\xFF79b0-7cc3-98c4-dc0c0c07398f",
    )));
    // And valid text is read as by `parse`.
    assert_eq!(Uuid::parse_bytes(V7.as_bytes()).unwrap(), id(V7));
    // As by `parse`, and not as by `parse_lenient`: the three other
    // forms are refused for their length. (The edge-case audit found
    // that this test passed when `parse_bytes` read them.)
    parse_bytes_refuses_the_lenient_forms();
}

#[test]
fn parse_bytes_refuses_the_lenient_forms() {
    // U52 (a new item; see docs/plan/catalogue-additions.md. The
    // edge-case audit proposed it as "U46", a number the wave 2 fix
    // round had already used.) Also U25.
    let value = id(V7);
    let forms = [
        value.to_simple(),
        value.to_urn(),
        format!("{{{V7}}}"),
        V7.to_uppercase().replace('-', ""),
        format!("URN:UUID:{V7}"),
    ];
    for form in &forms {
        // The lenient parser reads it ...
        assert_eq!(Uuid::parse_lenient(form).unwrap(), value, "{form}");
        // ... and `parse_bytes`, like `parse`, does not: it has not the
        // length of the one form they read.
        assert_ne!(form.len(), 36);
        let error = error_of(Uuid::parse_bytes(form.as_bytes()));
        assert_length(&error);
        assert_eq!(
            error.attrs().next().map(|(_, value)| format!("{value:?}")),
            Some(format!("{:?}", xbase::Attr::from(form.len()))),
            "{form}"
        );
        assert_length(&error_of(Uuid::parse(form)));
        assert_length(&error_of(Uuid::try_from(form.as_str())));
    }
    // Upper case of the one form is read, as by `parse`.
    assert_eq!(
        Uuid::parse_bytes(V7.to_uppercase().as_bytes()).unwrap(),
        value
    );
}

#[test]
fn from_slice_wants_16_bytes() {
    // U26
    let bytes: Vec<u8> = (0u8..32).collect();
    for len in [0usize, 1, 15, 17, 32] {
        let error = error_of(Uuid::from_slice(&bytes[..len]));
        assert_length(&error);
        assert_length(&error_of(Uuid::try_from(&bytes[..len])));
    }
    let uuid = Uuid::from_slice(&bytes[..16]).unwrap();
    assert_eq!(uuid.as_bytes(), &bytes[..16]);
    assert_eq!(uuid.to_string(), "00010203-0405-0607-0809-0a0b0c0d0e0f");
    assert_eq!(Uuid::try_from(&bytes[..16]).unwrap(), uuid);
    // The text of a UUID is not its bytes.
    assert_length(&error_of(Uuid::from_slice(V7.as_bytes())));
}

#[test]
fn the_traits_parse_like_parse() {
    // U27
    let expected = id(V7);
    assert_eq!(V7.parse::<Uuid>().unwrap(), expected);
    assert_eq!(<Uuid as std::str::FromStr>::from_str(V7).unwrap(), expected);
    assert_eq!(Uuid::try_from(V7).unwrap(), expected);
    let lenient_only = [
        expected.to_simple(),
        expected.to_urn(),
        format!("{{{V7}}}"),
        format!(" {V7}"),
        String::new(),
        V7.replace('-', "_"),
        V7.replace('7', "x"),
    ];
    for text in &lenient_only {
        let by_parse = error_of(Uuid::parse(text));
        for other in [
            error_of(text.parse::<Uuid>()),
            error_of(Uuid::try_from(text.as_str())),
        ] {
            assert_eq!(other.code(), by_parse.code());
            assert_eq!(other.position(), by_parse.position());
            assert_eq!(other.to_string(), by_parse.to_string());
        }
    }
}

// ---------------------------------------------------------------- formatting

#[test]
fn the_text_forms() {
    // U28
    let mut rng = Rng::new(common::DEFAULT_SEED);
    let mut samples = vec![Uuid::NIL, Uuid::MAX, id(V7), id(V1)];
    samples.extend((0..500).map(|_| Uuid::from_u128(rng.next_u128())));
    for uuid in samples {
        let text = uuid.to_string();
        assert_eq!(text.len(), 36);
        assert_eq!(
            text,
            format!("{:032x}", uuid.to_u128()).chars().enumerate().fold(
                String::new(),
                |mut out, (i, c)| {
                    if [8, 12, 16, 20].contains(&i) {
                        out.push('-');
                    }
                    out.push(c);
                    out
                }
            )
        );
        assert!(
            text.bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f' | b'-'))
        );

        let simple = uuid.to_simple();
        assert_eq!(simple.len(), 32);
        assert_eq!(simple, format!("{:032x}", uuid.to_u128()));

        let urn = uuid.to_urn();
        assert_eq!(urn.len(), 45);
        assert_eq!(urn, format!("urn:uuid:{text}"));

        let upper = uuid.to_upper();
        assert_eq!(upper, text.to_ascii_uppercase());
        assert!(!upper.bytes().any(|b| b.is_ascii_lowercase()));

        let mut buffer = [0xAAu8; 36];
        assert_eq!(uuid.encode_into(&mut buffer), text);
        assert_eq!(&buffer[..], text.as_bytes());

        // Each parses back.
        assert_eq!(Uuid::parse(&text).unwrap(), uuid);
        assert_eq!(Uuid::parse(&upper).unwrap(), uuid);
        assert_eq!(Uuid::parse_bytes(&buffer).unwrap(), uuid);
        for form in [&text, &simple, &urn, &upper] {
            assert_eq!(Uuid::parse_lenient(form).unwrap(), uuid);
        }
        assert!(Uuid::parse(&simple).is_err());
        assert!(Uuid::parse(&urn).is_err());
    }
}

#[test]
fn debug_and_format_flags() {
    // U29
    let uuid = id(V7);
    assert_eq!(format!("{uuid:?}"), format!("Uuid({V7})"));
    assert_eq!(
        format!("{:?}", Uuid::NIL),
        "Uuid(00000000-0000-0000-0000-000000000000)"
    );
    // Debug is one line whatever the flags say.
    assert_eq!(format!("{uuid:#?}"), format!("Uuid({V7})"));
    assert_eq!(format!("{uuid:60?}"), format!("Uuid({V7})"));
    assert_eq!(format!("{:?}", Some(uuid)), format!("Some(Uuid({V7}))"));

    // Display: width, fill and alignment as for a `str`.
    assert_eq!(format!("{uuid}"), V7);
    assert_eq!(format!("{uuid:40}"), format!("{V7}    "));
    assert_eq!(format!("{uuid:<40}"), format!("{V7}    "));
    assert_eq!(format!("{uuid:>40}"), format!("    {V7}"));
    assert_eq!(format!("{uuid:^40}"), format!("  {V7}  "));
    assert_eq!(format!("{uuid:*^40}"), format!("**{V7}**"));
    assert_eq!(format!("{uuid:é>38}"), format!("éé{V7}"));
    // A width that is too small changes nothing.
    assert_eq!(format!("{uuid:10}"), V7);
    assert_eq!(format!("{uuid:0}"), V7);
    // `#`, `+` and `0` change nothing.
    assert_eq!(format!("{uuid:#}"), V7);
    assert_eq!(format!("{uuid:+}"), V7);
    assert_eq!(format!("{uuid:040}"), format!("{V7}    "));
    // A width from an argument.
    assert_eq!(format!("{uuid:>width$}", width = 37), format!(" {V7}"));
    // The same as the text itself would give.
    for width in 0..60 {
        assert_eq!(format!("{uuid:>width$}"), format!("{V7:>width$}"));
        assert_eq!(format!("{uuid:-^width$}"), format!("{V7:-^width$}"));
    }
}

#[test]
fn display_precision_cuts_like_a_str() {
    // U41
    // Not in the catalogue: `Formatter::pad` also honours a precision.
    let uuid = id(V7);
    assert_eq!(format!("{uuid:.8}"), "017f22e2");
    assert_eq!(format!("{uuid:.0}"), "");
    assert_eq!(format!("{uuid:.36}"), V7);
    assert_eq!(format!("{uuid:.100}"), V7);
    assert_eq!(format!("{uuid:>12.8}"), "    017f22e2");
    for precision in 0..40 {
        assert_eq!(format!("{uuid:.precision$}"), format!("{V7:.precision$}"));
    }
}

#[test]
fn display_flags_are_those_of_a_str() {
    // U51
    // Not in the catalogue (wave 2 review, missing test 7): a precision
    // and the flags `+`, `0` and `#`, alone and together, give exactly
    // what the same format gives for the text as a `str`.
    for uuid in [id(V7), Uuid::NIL, Uuid::MAX, id(V4), id(V1)] {
        let text = uuid.to_string();
        let text = text.as_str();
        assert_eq!(format!("{uuid:+}"), format!("{text:+}"));
        assert_eq!(format!("{uuid:#}"), format!("{text:#}"));
        assert_eq!(format!("{uuid:040}"), format!("{text:040}"));
        assert_eq!(format!("{uuid:+040}"), format!("{text:+040}"));
        assert_eq!(format!("{uuid:+#040.7}"), format!("{text:+#040.7}"));
        assert_eq!(format!("{uuid:.0}"), format!("{text:.0}"));
        assert_eq!(format!("{uuid:.65535}"), format!("{text:.65535}"));
        assert_eq!(format!("{uuid:<40.3}|"), format!("{text:<40.3}|"));
        assert_eq!(format!("{uuid:^+40.50}|"), format!("{text:^+40.50}|"));
        assert_eq!(format!("{uuid:>#012.4}|"), format!("{text:>#012.4}|"));
        assert_eq!(format!("{uuid:\0^40}"), format!("{text:\0^40}"));
        assert_eq!(format!("{uuid:é<+41.35}"), format!("{text:é<+41.35}"));
        assert_eq!(format!("{uuid:😀>040.36}"), format!("{text:😀>040.36}"));
        for width in 0..45 {
            for precision in 0..40 {
                assert_eq!(
                    format!("{uuid:width$.precision$}"),
                    format!("{text:width$.precision$}")
                );
                assert_eq!(
                    format!("{uuid:*>+0width$.precision$}"),
                    format!("{text:*>+0width$.precision$}")
                );
            }
        }
        // `Debug` takes no flag.
        let debug = format!("Uuid({text})");
        assert_eq!(format!("{uuid:+?}"), debug);
        assert_eq!(format!("{uuid:060.3?}"), debug);
        assert_eq!(format!("{uuid:*^60?}"), debug);
    }
}

// ---------------------------------------------------------------- inspection

#[test]
fn nil_and_max() {
    // U30
    assert!(Uuid::NIL.is_nil());
    assert!(!Uuid::NIL.is_max());
    assert_eq!(Uuid::NIL.version(), None);
    assert_eq!(Uuid::NIL.version_number(), 0);
    assert_eq!(Uuid::NIL.variant(), Variant::Ncs);
    assert_eq!(Uuid::NIL.to_u128(), 0);
    assert_eq!(Uuid::NIL.as_bytes(), &[0u8; 16]);

    assert!(Uuid::MAX.is_max());
    assert!(!Uuid::MAX.is_nil());
    assert_eq!(Uuid::MAX.version(), None);
    assert_eq!(Uuid::MAX.version_number(), 15);
    assert_eq!(Uuid::MAX.variant(), Variant::Future);
    assert_eq!(Uuid::MAX.to_u128(), u128::MAX);
    assert_eq!(Uuid::MAX.to_bytes(), [0xFFu8; 16]);

    // One bit away from each is neither.
    for bit in 0..128 {
        let near_nil = Uuid::from_u128(1 << bit);
        let near_max = Uuid::from_u128(!(1 << bit));
        assert!(!near_nil.is_nil() && !near_nil.is_max());
        assert!(!near_max.is_nil() && !near_max.is_max());
    }
    assert!(Uuid::NIL < Uuid::MAX);
}

#[test]
fn variant_from_byte_8() {
    // U31
    for byte in 0..=255u8 {
        let expected = match byte >> 4 {
            0x0..=0x7 => Variant::Ncs,
            0x8..=0xB => Variant::Rfc,
            0xC | 0xD => Variant::Microsoft,
            _ => Variant::Future,
        };
        for filler in [0x00u8, 0xFF, 0x5A] {
            let mut bytes = [filler; 16];
            bytes[8] = byte;
            assert_eq!(
                Uuid::from_bytes(bytes).variant(),
                expected,
                "byte {byte:#04x}"
            );
        }
    }
    // The borders, by name.
    let variant_of = |byte: u8| {
        let mut bytes = [0u8; 16];
        bytes[8] = byte;
        Uuid::from_bytes(bytes).variant()
    };
    assert_eq!(variant_of(0x7F), Variant::Ncs);
    assert_eq!(variant_of(0x80), Variant::Rfc);
    assert_eq!(variant_of(0xBF), Variant::Rfc);
    assert_eq!(variant_of(0xC0), Variant::Microsoft);
    assert_eq!(variant_of(0xDF), Variant::Microsoft);
    assert_eq!(variant_of(0xE0), Variant::Future);
    const IN_CONST: Variant = Uuid::MAX.variant();
    assert_eq!(IN_CONST, Variant::Future);
}

#[test]
fn version_needs_the_rfc_variant() {
    // U32
    let all = [
        Version::V1,
        Version::V2,
        Version::V3,
        Version::V4,
        Version::V5,
        Version::V6,
        Version::V7,
        Version::V8,
    ];
    for nibble in 0..16u8 {
        for byte_8 in 0..=255u8 {
            let mut bytes = [0x33u8; 16];
            bytes[6] = (nibble << 4) | 0x0A;
            bytes[8] = byte_8;
            let uuid = Uuid::from_bytes(bytes);
            assert_eq!(uuid.version_number(), nibble);
            let rfc = (0x80..=0xBF).contains(&byte_8);
            let expected = if rfc && (1..=8).contains(&nibble) {
                Some(all[usize::from(nibble) - 1])
            } else {
                None
            };
            assert_eq!(
                uuid.version(),
                expected,
                "nibble {nibble}, byte 8 {byte_8:#04x}"
            );
            if let Some(version) = expected {
                assert_eq!(version as u8, nibble);
            }
        }
    }
    const IN_CONST: u8 = Uuid::MAX.version_number();
    assert_eq!(IN_CONST, 15);
}

#[test]
fn unix_millis_of_the_vectors() {
    // U33
    assert_eq!(id(V7).unix_millis(), Some(1_645_557_742_000));
    assert_eq!(id(V1).unix_millis(), Some(1_645_557_742_000));
    assert_eq!(id(V6).unix_millis(), Some(1_645_557_742_000));
    for other in [
        id(V4),
        id("5df41881-3aed-3515-88a7-2f4a814cf09e"),
        id("2ed6657d-e927-568b-95e1-2665a8aea6a2"),
        id("2489e9ad-2ee2-8e00-8ec9-32d5f69181c0"),
        id("5c146b14-3c52-8afd-938a-375d0df1fbf6"),
        id("00000000-0000-2000-8000-000000000000"),
        Uuid::NIL,
        Uuid::MAX,
    ] {
        assert_eq!(other.unix_millis(), None, "{other}");
    }
    // The bits of a version 7, 1 or 6 with another variant mean nothing.
    for text in [V7, V1, V6] {
        for variant_digit in ["0", "7", "c", "d", "e", "f"] {
            let other = format!("{}{variant_digit}{}", &text[..19], &text[20..]);
            assert_eq!(id(&other).unix_millis(), None, "{other}");
            assert_eq!(id(&other).gregorian_ticks(), None);
            assert_eq!(id(&other).clock_sequence(), None);
            assert_eq!(id(&other).node(), None);
        }
    }
    // Version 7 at both ends of its 48 bits.
    assert_eq!(
        id("00000000-0000-7000-8000-000000000000").unix_millis(),
        Some(0)
    );
    assert_eq!(
        id("ffffffff-ffff-7fff-bfff-ffffffffffff").unix_millis(),
        Some((1i64 << 48) - 1)
    );
}

/// A version 1 and a version 6 UUID with the given 60-bit time.
fn v1_and_v6(ticks: u64) -> (Uuid, Uuid) {
    assert!(ticks < 1 << 60);
    let ticks = u128::from(ticks);
    let tail: u128 = 0xB3C8_9F6B_DECE_D846;
    let v1 = ((ticks & 0xFFFF_FFFF) << 96)
        | (((ticks >> 32) & 0xFFFF) << 80)
        | (0x1 << 76)
        | ((ticks >> 48) << 64)
        | tail;
    let v6 = ((ticks >> 12) << 80) | (0x6 << 76) | ((ticks & 0xFFF) << 64) | tail;
    (Uuid::from_u128(v1), Uuid::from_u128(v6))
}

#[test]
fn gregorian_time_borders() {
    // U34
    const EPOCH_TICKS: u64 = 0x01B2_1DD2_1381_4000;
    assert_eq!(EPOCH_TICKS, 12_219_292_800 * 10_000_000);
    let cases: [(u64, i64); 13] = [
        // 1582-10-15.
        (0, -12_219_292_800_000),
        (1, -12_219_292_800_000),
        (9_999, -12_219_292_800_000),
        (10_000, -12_219_292_799_999),
        // Half a millisecond before 1970 rounds down, away from zero.
        (EPOCH_TICKS - 5_000, -1),
        (EPOCH_TICKS - 1, -1),
        (EPOCH_TICKS - 10_000, -1),
        (EPOCH_TICKS - 10_001, -2),
        (EPOCH_TICKS, 0),
        (EPOCH_TICKS + 9_999, 0),
        (EPOCH_TICKS + 10_000, 1),
        // The largest time: no overflow.
        ((1 << 60) - 1, 103_072_857_660_684),
        (1 << 59, 45_426_782_430_342),
    ];
    for (ticks, millis) in cases {
        // The expected value once more, in wide arithmetic.
        let wide = (i128::from(ticks) - i128::from(EPOCH_TICKS)).div_euclid(10_000);
        assert_eq!(i128::from(millis), wide, "ticks {ticks}");
        let (v1, v6) = v1_and_v6(ticks);
        for uuid in [v1, v6] {
            assert_eq!(uuid.gregorian_ticks(), Some(ticks), "{uuid}");
            assert_eq!(uuid.unix_millis(), Some(millis), "{uuid}");
        }
        assert_eq!(v1.version(), Some(Version::V1));
        assert_eq!(v6.version(), Some(Version::V6));
    }
    assert_eq!(
        id("00000000-0000-1000-8000-000000000000").unix_millis(),
        Some(-12_219_292_800_000)
    );
    assert_eq!(
        id("ffffffff-ffff-1fff-bfff-ffffffffffff").gregorian_ticks(),
        Some((1 << 60) - 1)
    );
    assert_eq!(
        id("ffffffff-ffff-6fff-bfff-ffffffffffff").gregorian_ticks(),
        Some((1 << 60) - 1)
    );

    // Random times: version 1 and 6 hold the same number, and the
    // millisecond is the floor.
    let mut rng = Rng::new(common::DEFAULT_SEED);
    for _ in 0..common::DEFAULT_CASES {
        let ticks = rng.next_u64() >> 4;
        let (v1, v6) = v1_and_v6(ticks);
        let wide = (i128::from(ticks) - i128::from(EPOCH_TICKS)).div_euclid(10_000);
        assert_eq!(v1.gregorian_ticks(), Some(ticks));
        assert_eq!(v6.gregorian_ticks(), Some(ticks));
        assert_eq!(v1.unix_millis().map(i128::from), Some(wide));
        assert_eq!(v6.unix_millis().map(i128::from), Some(wide));
        // The time order of version 6 is its byte order.
        let (_, next) = v1_and_v6((ticks + 1).min((1 << 60) - 1));
        assert!(v6 <= next);
    }
}

#[test]
fn fields_of_version_1_and_6() {
    // U35
    for text in [V1, V6] {
        let uuid = id(text);
        assert_eq!(uuid.gregorian_ticks(), Some(0x1EC_9414_C232_AB00));
        assert_eq!(uuid.clock_sequence(), Some(0x33C8));
        assert_eq!(uuid.node(), Some([0x9F, 0x6B, 0xDE, 0xCE, 0xD8, 0x46]));
    }
    for other in [
        id(V7),
        id(V4),
        id("5df41881-3aed-3515-88a7-2f4a814cf09e"),
        id("2ed6657d-e927-568b-95e1-2665a8aea6a2"),
        id("2489e9ad-2ee2-8e00-8ec9-32d5f69181c0"),
        id("c232ab00-9414-21ec-b3c8-9f6bdeced846"),
        id("c232ab00-9414-91ec-b3c8-9f6bdeced846"),
        Uuid::NIL,
        Uuid::MAX,
    ] {
        assert_eq!(other.gregorian_ticks(), None, "{other}");
        assert_eq!(other.clock_sequence(), None, "{other}");
        assert_eq!(other.node(), None, "{other}");
    }
    // The clock sequence is 14 bits: the variant bits are not part of it.
    assert_eq!(
        id("00000000-0000-1000-bfff-000000000000").clock_sequence(),
        Some(0x3FFF)
    );
    assert_eq!(
        id("00000000-0000-6000-8000-ffffffffffff").clock_sequence(),
        Some(0)
    );
    assert_eq!(
        id("00000000-0000-6000-8000-0123456789ab").node(),
        Some([0x01, 0x23, 0x45, 0x67, 0x89, 0xAB])
    );
}

#[test]
fn numbers_are_big_endian() {
    // U36
    assert_eq!(
        Uuid::from_u128(1).to_string(),
        "00000000-0000-0000-0000-000000000001"
    );
    assert_eq!(
        Uuid::from_u128(1 << 127).to_string(),
        "80000000-0000-0000-0000-000000000000"
    );
    let value = 0x0011_2233_4455_6677_8899_AABB_CCDD_EEFFu128;
    let uuid = Uuid::from_u128(value);
    assert_eq!(uuid.to_string(), "00112233-4455-6677-8899-aabbccddeeff");
    assert_eq!(
        uuid.to_bytes(),
        [
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD,
            0xEE, 0xFF
        ]
    );
    assert_eq!(uuid.to_u128(), value);
    assert_eq!(u128::from(uuid), value);
    assert_eq!(Uuid::from(value), uuid);
    assert_eq!(Uuid::from(uuid.to_bytes()), uuid);
    assert_eq!(<[u8; 16]>::from(uuid), value.to_be_bytes());
    assert_eq!(uuid.as_ref(), &value.to_be_bytes()[..]);
    assert_eq!(Uuid::from_bytes(*uuid.as_bytes()), uuid);
    const IN_CONST: u128 = Uuid::from_u128(7).to_u128();
    assert_eq!(IN_CONST, 7);
}

#[test]
fn order_is_the_order_of_bytes_and_text() {
    // U37
    let mut rng = Rng::new(common::DEFAULT_SEED);
    for case in 0..common::DEFAULT_CASES {
        let a = rng.next_u128();
        // Often close to `a`: equal, one bit away, or equal up to a byte.
        let b = match case % 4 {
            0 => rng.next_u128(),
            1 => a ^ (1 << rng.below(128)),
            2 => {
                let keep = rng.below(128) as u32;
                (a & !(u128::MAX >> keep)) | (rng.next_u128() & (u128::MAX >> keep))
            }
            _ => a,
        };
        let (x, y) = (Uuid::from_u128(a), Uuid::from_u128(b));
        let order = x.cmp(&y);
        assert_eq!(order, a.cmp(&b));
        assert_eq!(order, x.to_bytes().cmp(&y.to_bytes()));
        assert_eq!(order, x.as_bytes().as_slice().cmp(y.as_ref()));
        assert_eq!(order, x.to_string().cmp(&y.to_string()));
        assert_eq!(order, x.to_simple().cmp(&y.to_simple()));
        assert_eq!(order, x.to_u128().cmp(&y.to_u128()));
        assert_eq!(x.partial_cmp(&y), Some(order));
        assert_eq!(x == y, a == b);
    }
}

fn hash_of(uuid: &Uuid) -> u64 {
    let mut hasher = DefaultHasher::new();
    uuid.hash(&mut hasher);
    hasher.finish()
}

#[test]
fn default_hash_and_eq() {
    // U38
    assert_eq!(Uuid::default(), Uuid::NIL);
    assert!(Uuid::default().is_nil());

    let a = id(V7);
    let b = Uuid::parse(&V7.to_ascii_uppercase()).unwrap();
    let c = Uuid::parse_lenient(&a.to_urn()).unwrap();
    assert_eq!(a, b);
    assert_eq!(a, c);
    assert_eq!(hash_of(&a), hash_of(&b));
    assert_eq!(hash_of(&a), hash_of(&c));
    // The hash is that of the 16 bytes.
    let mut hasher = DefaultHasher::new();
    a.to_bytes().hash(&mut hasher);
    assert_eq!(hash_of(&a), hasher.finish());

    let mut rng = Rng::new(common::DEFAULT_SEED);
    let mut set = std::collections::HashSet::new();
    for _ in 0..1_000 {
        let uuid = Uuid::from_u128(rng.next_u128());
        let copy = Uuid::from_bytes(uuid.to_bytes());
        assert_eq!(uuid, copy);
        assert_eq!(hash_of(&uuid), hash_of(&copy));
        set.insert(uuid);
        assert!(set.contains(&copy));
        let other = Uuid::from_u128(uuid.to_u128() ^ (1 << rng.below(128)));
        assert_ne!(uuid, other);
        assert!(!set.contains(&other) || other != uuid);
    }
    assert_eq!(set.len(), 1_000);
}

#[test]
fn a_length_error_says_the_length() {
    // U48
    // Not in the catalogue (wave 2 review, C2): `invalid_length` has
    // the attribute `length`, the length in bytes of what was given,
    // as the ULID error has. A length is not content.
    let length_of = |error: &Error| {
        assert_length(error);
        error.attr("length").cloned()
    };
    for len in (0..120usize).chain([1_000, 65_536, 1 << 20]) {
        if matches!(len, 32 | 36 | 45) {
            continue;
        }
        let text = "0".repeat(len);
        let want = Some(Attr::from(len));
        assert_eq!(length_of(&strict_error(text.as_bytes())), want);
        assert_eq!(length_of(&error_of(Uuid::parse_lenient(&text))), want);
    }
    // The strict form refuses the lengths of the other forms too.
    for len in [32usize, 45] {
        let text = "0".repeat(len);
        assert_eq!(
            length_of(&strict_error(text.as_bytes())),
            Some(Attr::from(len))
        );
    }
    // Braces: the length is the length of the whole text.
    for (text, len) in [
        ("{}".to_string(), 2usize),
        (format!("{{{}}}", id(V7).to_simple()), 34),
        (format!("{{{V7}0}}"), 39),
        (format!("{{urn:uuid:{V7}}}"), 47),
        (format!("{{{}}}", "0".repeat(1 << 20)), (1 << 20) + 2),
    ] {
        assert_eq!(text.len(), len);
        assert_eq!(
            length_of(&error_of(Uuid::parse_lenient(&text))),
            Some(Attr::from(len))
        );
    }
    // Bytes, not characters.
    let wide = format!("{}é", &V7[..35]);
    assert_eq!((wide.chars().count(), wide.len()), (36, 37));
    assert_eq!(
        length_of(&strict_error(wide.as_bytes())),
        Some(Attr::from(37usize))
    );
    // Slices.
    let bytes = [7u8; 40];
    for len in (0..=40usize).filter(|&len| len != 16) {
        let want = Some(Attr::from(len));
        assert_eq!(length_of(&error_of(Uuid::from_slice(&bytes[..len]))), want);
        assert_eq!(length_of(&error_of(Uuid::try_from(&bytes[..len]))), want);
    }
    // The two modules answer in the same shape.
    let uuid_error = error_of(Uuid::parse("0"));
    let ulid_error = xbase::Ulid::parse("0").unwrap_err();
    assert_eq!(uuid_error.attr("length"), ulid_error.attr("length"));
    assert_eq!(
        uuid_error.message().replace("UUID", "ULID"),
        ulid_error.message()
    );
    let uuid_error = error_of(Uuid::parse(&V7.replace('f', "g")));
    let ulid_error = xbase::Ulid::parse("01ARZ3NDEKTSV4RRFFQ69G5FAU").unwrap_err();
    assert!(
        uuid_error
            .message()
            .starts_with("the text has a byte that is not ")
    );
    assert!(
        ulid_error
            .message()
            .starts_with("the text has a byte that is not ")
    );
}

#[test]
fn every_byte_at_every_place_of_every_form_against_a_model() {
    // U48
    // Wave 2 review, missing test 6: the nine spellings, with every
    // byte value written over every position, one byte taken out and
    // one put in at every position. The code, the position and the
    // length must be the ones of the model, for the lenient and for the
    // strict parsers.
    let uuid = id(V7);
    let simple = uuid.to_simple();
    let forms = [
        V7.to_string(),
        simple.clone(),
        format!("urn:uuid:{V7}"),
        format!("{{{V7}}}"),
        format!("URN:UUID:{{{V7}}}"),
        format!("{{{simple}}}"),
        format!("{{urn:uuid:{V7}}}"),
        format!("urn:uuid:{simple}"),
        V7.to_ascii_uppercase(),
    ];
    let checked = std::cell::Cell::new(0u32);
    let check = |text: &[u8]| {
        let strict = model_hyphenated(text, 0, text.len());
        assert_answer(Uuid::parse_bytes(text), &strict, &text);
        if let Ok(text) = std::str::from_utf8(text) {
            assert_answer(Uuid::parse(text), &strict, &text);
            assert_answer(text.parse(), &strict, &text);
            assert_answer(Uuid::try_from(text), &strict, &text);
            assert_answer(
                Uuid::parse_lenient(text),
                &model_lenient(text.as_bytes()),
                &text,
            );
        }
        checked.set(checked.get() + 1);
    };
    for form in &forms {
        let form = form.as_bytes();
        check(form);
        for place in 0..=form.len() {
            for byte in 0..=255u8 {
                if place < form.len() {
                    let mut text = form.to_vec();
                    text[place] = byte;
                    check(&text);
                }
                let mut text = form.to_vec();
                text.insert(place, byte);
                check(&text);
            }
            if place < form.len() {
                let mut text = form.to_vec();
                text.remove(place);
                check(&text);
                // A character of two bytes and one of four, over the
                // byte and before it.
                for wide in ["é", "😀"] {
                    let mut text = form.to_vec();
                    text.splice(place..place + 1, wide.bytes());
                    check(&text);
                    let mut text = form.to_vec();
                    text.splice(place..place, wide.bytes());
                    check(&text);
                }
            }
        }
    }
    assert!(checked.get() > 180_000, "{}", checked.get());
    // The four spellings that are read give the value.
    for form in [&forms[0], &forms[1], &forms[2], &forms[3], &forms[8]] {
        assert_eq!(model_lenient(form.as_bytes()), Ok(uuid.to_u128()));
    }
    for form in [&forms[4], &forms[5], &forms[6], &forms[7]] {
        assert!(model_lenient(form.as_bytes()).is_err());
    }

    // Text of 1 MiB: an error at once, with its length.
    const MIB: usize = 1 << 20;
    for fill in ["0", "-", "{", "}", " ", "\0"] {
        check(fill.repeat(MIB).as_bytes());
        check(format!("{{{}}}", fill.repeat(MIB)).as_bytes());
        check(format!("urn:uuid:{}", fill.repeat(MIB)).as_bytes());
        check(format!("{V7}{}", fill.repeat(MIB)).as_bytes());
    }
    check(&vec![0xFF; MIB]);
}

// --------------------------------------------------------------------- leaks

/// Everything an error can show.
fn all_text_of(error: &Error) -> String {
    let mut text = format!(
        "{error}\n{error:?}\n{error:#?}\n{}\n{:?}\n{}\n",
        error.report(),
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

#[test]
fn no_error_holds_input() {
    // U42
    // Not in the catalogue as an item of its own (threat T16): marker
    // text is put into every kind of bad input, and nothing an error can
    // print may hold it.
    let markers = ["5ca1ab1e", "ZQXJKVWY", "s3cr3t!?", "c0ffee42"];
    let mut checked = 0;
    for marker in markers {
        let hex_marker = marker.bytes().all(|b| b.is_ascii_hexdigit());
        let mut inputs = vec![
            // Wrong lengths.
            marker.to_string(),
            format!("{V7}{marker}"),
            format!("{marker}{V7}"),
            marker.repeat(1_000),
            // Wrong hyphens.
            format!("{marker}{}", &V7[8..]).replace('-', "_"),
            format!("{marker}0-{}", &V7[10..]),
            // Wrong digits, in every form.
            format!("{marker}{}g", &V7[8..35]),
            format!("{}g{marker}", &V7[..27]),
            format!("{marker}{}g", &id(V7).to_simple()[8..31]),
            format!("urn:uuid:{marker}{}g", &V7[8..35]),
            format!("{{{marker}{}g}}", &V7[8..35]),
            // Wrong prefix and braces.
            format!("urn:{marker}{}", &V7[4..]),
            format!("{marker}:{V7}"),
            format!("{{{marker}{}", &V7[8..]),
            format!("{marker}{}}}", &V7[8..]),
            format!("{{urn:uuid:{marker}{}}}", &V7[8..]),
        ];
        if !hex_marker {
            inputs.push(format!("{marker}{}", &V7[8..]));
            inputs.push(format!("{}{marker}", &V7[..28]));
        }
        for input in inputs {
            let results = [
                Uuid::parse(&input),
                Uuid::parse_lenient(&input),
                Uuid::parse_bytes(input.as_bytes()),
                input.parse::<Uuid>(),
                Uuid::try_from(input.as_str()),
                Uuid::from_slice(input.as_bytes()),
                Uuid::try_from(input.as_bytes()),
            ];
            for result in results {
                let error = error_of(result);
                let text = all_text_of(&error);
                assert!(!text.contains(marker), "{marker} leaked: {text}");
                assert!(
                    !text
                        .to_ascii_lowercase()
                        .contains(&marker.to_ascii_lowercase()),
                    "{marker} leaked: {text}"
                );
                assert_eq!(common::first_unsafe_char(&error.to_string()), None);
                checked += 1;
            }
        }
    }
    assert!(checked > 400);

    // Bytes that are not text at all.
    let error = error_of(Uuid::parse_bytes(&[0xDE, 0xAD, 0xBE, 0xEF].repeat(9)));
    let text = all_text_of(&error);
    for needle in [
        "dead", "beef", "DEAD", "BEEF", "222", "173", "190", "239", "\u{FFFD}",
    ] {
        assert!(!text.contains(needle), "{needle} in {text}");
    }
    // A valid UUID next to the fault is input too.
    let error = error_of(Uuid::parse_lenient(&format!("{V7} ")));
    let text = all_text_of(&error);
    assert!(!text.contains("017f") && !text.contains("398f"));
}
