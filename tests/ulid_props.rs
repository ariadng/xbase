// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Property tests for `Ulid` and `UlidGenerator`: properties 5 to 7 of
//! proposal 8.4, and the never-panic runs.
//!
//! The generator of `tests/common` gives the same values on every run.

mod common;

use common::{DEFAULT_CASES, DEFAULT_SEED, Rng, mutate};
use xbase::ulid::UlidGenerator;
use xbase::{Ulid, Uuid};

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const BOTH_CASES: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZabcdefghjkmnpqrstvwxyz";
const MAX_MILLIS: u64 = (1 << 48) - 1;
const MAX_RANDOM: u128 = (1 << 80) - 1;

/// Values that sit on the borders, and random ones.
fn value(rng: &mut Rng) -> u128 {
    match rng.below(8) {
        0 => rng.next_u128() >> rng.below(128),
        1 => u128::MAX - (rng.next_u128() >> rng.below(128)),
        2 => (rng.next_u128() >> 48) | (u128::from(rng.below(4)) << 80),
        3 => 1u128 << rng.below(128),
        _ => rng.next_u128(),
    }
}

/// True for text the strict parser must read: 26 symbols, the first
/// one `0` to `7`.
fn well_formed(text: &[u8], lenient: bool) -> bool {
    let is_symbol = |b: u8| {
        ALPHABET.contains(&b.to_ascii_uppercase())
            || (lenient && matches!(b, b'I' | b'i' | b'L' | b'l' | b'O' | b'o'))
    };
    text.len() == 26
        && text.iter().all(|&b| is_symbol(b))
        && (matches!(text[0], b'0'..=b'7')
            || (lenient && matches!(text[0], b'I' | b'i' | b'L' | b'l' | b'O' | b'o')))
}

/// The text by division, as a second opinion.
fn slow_text(mut value: u128) -> String {
    let mut out = [0u8; 26];
    for slot in out.iter_mut().rev() {
        *slot = ALPHABET[(value % 32) as usize];
        value /= 32;
    }
    String::from_utf8(out.to_vec()).unwrap()
}

const DOCUMENTED: [&str; 3] = [
    "xbase.ulid.invalid_length",
    "xbase.ulid.invalid_char",
    "xbase.ulid.overflow",
];

#[test]
fn text_and_binary_round_trip() {
    // L5
    // Property 5: parse(to_string(x)) == x, in every form.
    let mut rng = Rng::new(DEFAULT_SEED);
    for case in 0..DEFAULT_CASES {
        let number = value(&mut rng);
        let id = Ulid::from_u128(number);
        let text = id.to_string();
        assert_eq!(text, slow_text(number), "case {case}");
        assert_eq!(text.len(), 26);
        assert_eq!(Ulid::parse(&text).unwrap(), id, "case {case}");
        assert_eq!(Ulid::parse_lenient(&text).unwrap(), id);
        assert_eq!(Ulid::parse_bytes(text.as_bytes()).unwrap(), id);
        assert_eq!(text.parse::<Ulid>().unwrap(), id);
        assert_eq!(Ulid::parse(&text.to_ascii_lowercase()).unwrap(), id);
        let mixed = String::from_utf8(mutate::swap_case(&mut rng, text.as_bytes())).unwrap();
        assert_eq!(Ulid::parse(&mixed).unwrap(), id, "{mixed}");

        // Binary forms.
        assert_eq!(Ulid::from_bytes(id.to_bytes()), id);
        assert_eq!(id.to_bytes(), number.to_be_bytes());
        assert_eq!(id.to_u128(), number);
        assert_eq!(Ulid::from(Uuid::from(id)), id);
        // The parts, and back from the parts.
        assert_eq!(u128::from(id.unix_millis()), number >> 80);
        assert_eq!(id.random(), number & MAX_RANDOM);
        assert_eq!(Ulid::from_parts(id.unix_millis(), id.random()).unwrap(), id);
        let mut buf = [0u8; 26];
        assert_eq!(id.encode_into(&mut buf), text);
    }
}

#[test]
fn text_round_trips_from_the_text_side() {
    // L6
    // Any 26 symbols in any case with a first character of 0 to 7 are a
    // ULID, and it prints as the same text in upper case.
    let mut rng = Rng::new(DEFAULT_SEED ^ 1);
    for _ in 0..DEFAULT_CASES {
        let mut text = rng.ascii_from(BOTH_CASES, 26).into_bytes();
        text[0] = b'0' + rng.below(8) as u8;
        let text = String::from_utf8(text).unwrap();
        let id = Ulid::parse(&text).unwrap();
        assert_eq!(id.to_string(), text.to_ascii_uppercase());
        assert_eq!(Ulid::parse_lenient(&text).unwrap(), id);
    }
}

#[test]
fn order_of_values_is_order_of_text_and_bytes() {
    // L20
    // Property 5, second half.
    let mut rng = Rng::new(DEFAULT_SEED ^ 2);
    for case in 0..DEFAULT_CASES {
        let a = value(&mut rng);
        // Often a close neighbour, so that single low digits decide.
        let b = match rng.below(4) {
            0 => a.wrapping_add(1u128 << rng.below(128)),
            1 => a ^ (1u128 << rng.below(128)),
            2 => a,
            _ => value(&mut rng),
        };
        let (x, y) = (Ulid::from_u128(a), Ulid::from_u128(b));
        let by_value = a.cmp(&b);
        assert_eq!(x.cmp(&y), by_value, "case {case}");
        assert_eq!(x.partial_cmp(&y), Some(by_value));
        assert_eq!(x.to_string().cmp(&y.to_string()), by_value, "case {case}");
        assert_eq!(x.to_bytes().cmp(&y.to_bytes()), by_value);
        assert_eq!(x == y, a == b);
        // The time decides first, then the random part.
        let by_parts = (x.unix_millis(), x.random()).cmp(&(y.unix_millis(), y.random()));
        assert_eq!(by_parts, by_value);
    }
    // A sorted list of texts is a sorted list of values.
    let mut ids: Vec<Ulid> = (0..2_000)
        .map(|_| Ulid::from_u128(value(&mut rng)))
        .collect();
    let mut texts: Vec<String> = ids.iter().map(Ulid::to_string).collect();
    ids.sort();
    texts.sort();
    let from_ids: Vec<String> = ids.iter().map(Ulid::to_string).collect();
    assert_eq!(from_ids, texts);
}

#[test]
fn parsers_on_mutated_text_never_panic_and_accept_only_well_formed_text() {
    // L22
    // Property 6.
    let mut rng = Rng::new(DEFAULT_SEED ^ 3);
    let mut accepted = 0usize;
    let mut refused = 0usize;
    for case in 0..DEFAULT_CASES * 3 {
        let good = Ulid::from_u128(value(&mut rng)).to_string();
        let mut text = mutate::any(&mut rng, good.as_bytes());
        if rng.one_in(3) {
            text = mutate::any(&mut rng, &text);
        }
        let strict = Ulid::parse_bytes(&text);
        assert_eq!(
            strict.is_ok(),
            well_formed(&text, false),
            "case {case}: {text:?}"
        );
        match &strict {
            Ok(id) => {
                accepted += 1;
                // What was read is what would be written, but for case.
                assert_eq!(id.to_string().as_bytes(), text.to_ascii_uppercase());
            }
            Err(error) => {
                refused += 1;
                assert!(DOCUMENTED.contains(&error.code()), "{}", error.code());
                if error.code() == "xbase.ulid.invalid_char" {
                    let position = error.position().unwrap() as usize;
                    assert!(position < 26);
                    assert!(!ALPHABET.contains(&text[position].to_ascii_uppercase()));
                    assert!(
                        text[..position]
                            .iter()
                            .all(|b| ALPHABET.contains(&b.to_ascii_uppercase()))
                    );
                } else {
                    assert_eq!(error.position(), None);
                }
            }
        }
        if let Ok(text) = std::str::from_utf8(&text) {
            let by_str = Ulid::parse(text);
            assert_eq!(by_str.as_ref().ok(), strict.as_ref().ok());
            assert_eq!(
                by_str.err().map(|e| e.code()),
                strict.err().map(|e| e.code())
            );
            let lenient = Ulid::parse_lenient(text);
            assert_eq!(
                lenient.is_ok(),
                well_formed(text.as_bytes(), true),
                "{text:?}"
            );
            if let Err(error) = lenient {
                assert!(DOCUMENTED.contains(&error.code()));
            }
            let _ = text.parse::<Ulid>();
            let _ = Ulid::try_from(text);
        }
    }
    // The run saw both outcomes often.
    assert!(accepted > 1_000, "{accepted}");
    assert!(refused > 1_000, "{refused}");
}

#[test]
fn parsers_on_random_bytes_never_panic() {
    // L22
    // Property 6, and the never-panic rule: random bytes, random text
    // with hostile characters, and long input.
    let mut rng = Rng::new(DEFAULT_SEED ^ 4);
    for _ in 0..DEFAULT_CASES {
        let bytes = if rng.bool() {
            rng.byte_string()
        } else {
            rng.bytes(26)
        };
        let result = Ulid::parse_bytes(&bytes);
        assert_eq!(result.is_ok(), well_formed(&bytes, false));
        if let Err(error) = result {
            assert!(DOCUMENTED.contains(&error.code()));
        }
        let text = rng.string(40);
        assert_eq!(
            Ulid::parse(&text).is_ok(),
            well_formed(text.as_bytes(), false)
        );
        assert_eq!(
            Ulid::parse_lenient(&text).is_ok(),
            well_formed(text.as_bytes(), true)
        );
        let _ = text.parse::<Ulid>();
        let _ = Ulid::try_from(text.as_str());
    }
    // 26 bytes drawn from symbols and near misses: many are accepted.
    let near = b"0123456789ABCDEFGHJKMNPQRSTVWXYZabcdefghjkmnpqrstvwxyzILOUilou-";
    let mut accepted = 0;
    for _ in 0..DEFAULT_CASES {
        let text = rng.ascii_from(near, 26);
        let strict = Ulid::parse(&text);
        assert_eq!(
            strict.is_ok(),
            well_formed(text.as_bytes(), false),
            "{text}"
        );
        let lenient = Ulid::parse_lenient(&text);
        assert_eq!(
            lenient.is_ok(),
            well_formed(text.as_bytes(), true),
            "{text}"
        );
        if let (Ok(strict), Ok(lenient)) = (&strict, &lenient) {
            assert_eq!(strict, lenient);
            accepted += 1;
        }
    }
    assert!(accepted > 0);

    // 1 MiB, as text and as bytes that are not UTF-8.
    let long = "7".repeat(1 << 20);
    assert_eq!(
        Ulid::parse(&long).unwrap_err().code(),
        "xbase.ulid.invalid_length"
    );
    assert_eq!(
        Ulid::parse_lenient(&long).unwrap_err().code(),
        "xbase.ulid.invalid_length"
    );
    let long = vec![0xFFu8; 1 << 20];
    let error = Ulid::parse_bytes(&long).unwrap_err();
    assert_eq!(error.code(), "xbase.ulid.invalid_length");
    // The error is small: it does not hold the megabyte.
    assert!(format!("{error:?}").len() < 400);
    assert!(Ulid::parse_bytes(&[]).is_err());
    assert!(Ulid::parse("").is_err());
}

#[test]
fn numbers_never_panic() {
    // L3
    // Every number is fine for every function that takes numbers.
    let mut rng = Rng::new(DEFAULT_SEED ^ 5);
    let mut ids = UlidGenerator::new();
    for _ in 0..DEFAULT_CASES {
        let millis = match rng.below(4) {
            0 => rng.next_u64(),
            1 => MAX_MILLIS.wrapping_add(rng.below(3)).wrapping_sub(1),
            _ => rng.next_u64() >> 16,
        };
        let random = match rng.below(4) {
            0 => rng.next_u128(),
            1 => MAX_RANDOM
                .wrapping_add(u128::from(rng.below(3)))
                .wrapping_sub(1),
            _ => rng.next_u128() >> 48,
        };
        let fits = millis <= MAX_MILLIS && random <= MAX_RANDOM;
        let made = Ulid::from_parts(millis, random);
        assert_eq!(made.is_ok(), fits);
        match made {
            Ok(id) => assert_eq!((id.unix_millis(), id.random()), (millis, random)),
            Err(error) => {
                let want = if millis > MAX_MILLIS {
                    "xbase.clock.too_far"
                } else {
                    "xbase.ulid.invalid_parts"
                };
                assert_eq!(error.code(), want);
            }
        }
        let _ = ids.next_from_parts(millis, random);
        let id = Ulid::from_u128(rng.next_u128());
        let _ = (id.unix_millis(), id.random(), id.to_bytes(), id.to_u128());
        let _ = format!("{id} {id:?} {id:40} {id:.3}");
    }
}

/// The rule of the spec, written a second time as plainly as possible:
/// the state is the last ULID and the largest time given so far.
fn model(last: &mut Option<(u128, u64)>, millis: u64, random: u128) -> Result<u128, &'static str> {
    if millis > MAX_MILLIS {
        return Err("xbase.clock.too_far");
    }
    if random > MAX_RANDOM {
        return Err("xbase.ulid.invalid_parts");
    }
    let fresh = (u128::from(millis) << 80) | random;
    let next = match *last {
        // More than 10 seconds below the largest time given: a clock
        // that was wrong and has been set right. The generator starts
        // again (finding S4 of the security review).
        Some((_, high)) if high - millis.min(high) > 10_000 => {
            *last = Some((fresh, millis));
            return Ok(fresh);
        }
        Some((value, high)) if u128::from(millis) <= value >> 80 => {
            if value & MAX_RANDOM == MAX_RANDOM {
                return Err("xbase.ulid.exhausted");
            }
            *last = Some((value + 1, high.max(millis)));
            return Ok(value + 1);
        }
        Some((_, high)) => (fresh, high.max(millis)),
        None => (fresh, millis),
    };
    *last = Some(next);
    Ok(next.0)
}

#[test]
fn generator_with_random_clocks_only_goes_up() {
    // L13, L14, L15, L16, L17
    // Property 7: clocks that go forward, stand still, go back and sit
    // at the limits. The output is strictly increasing, every error is
    // a documented one, and both agree with the model above.
    let mut rng = Rng::new(DEFAULT_SEED ^ 6);
    let mut errors = [0usize; 3];
    let mut corrections = 0usize;
    for run in 0..200 {
        let mut ids = UlidGenerator::new();
        let mut last_model = None;
        let mut last: Option<Ulid> = None;
        let mut high = 0u64;
        let mut clock: u64 = match rng.below(4) {
            0 => 0,
            1 => MAX_MILLIS - rng.below(3),
            _ => rng.next_u64() >> 16,
        };
        for step in 0..200 {
            clock = match rng.below(10) {
                0..=3 => clock,
                4 | 5 => clock.saturating_add(1),
                6 => clock.saturating_add(rng.below(1 << 20)),
                7 => clock.saturating_sub(rng.below(1 << 20)),
                8 => *rng.pick(&[0, MAX_MILLIS - 1, MAX_MILLIS, MAX_MILLIS + 1, u64::MAX]),
                _ => rng.next_u64() >> 16,
            };
            let random = match rng.below(8) {
                0 => MAX_RANDOM,
                1 => MAX_RANDOM - u128::from(rng.below(3)),
                2 => MAX_RANDOM + 1 + u128::from(rng.below(2)),
                3 => (rng.next_u128() & MAX_RANDOM) | 0xFFFF_FFFF,
                _ => rng.next_u128() & MAX_RANDOM,
            };
            let got = ids.next_from_parts(clock, random);
            let want = model(&mut last_model, clock, random);
            match (got, want) {
                (Ok(id), Ok(value)) => {
                    assert_eq!(id.to_u128(), value, "run {run} step {step}");
                    // The order holds except across a corrected clock.
                    let corrected = high.saturating_sub(clock) > 10_000;
                    if corrected {
                        corrections += 1;
                        assert_eq!(id.unix_millis(), clock);
                        high = clock;
                    } else {
                        high = high.max(clock);
                    }
                    if let Some(last) = last.filter(|_| !corrected) {
                        assert!(id > last, "run {run} step {step}");
                        assert!(id.to_string() > last.to_string());
                        assert!(id.unix_millis() >= last.unix_millis());
                    }
                    last = Some(id);
                }
                (Err(error), Err(code)) => {
                    assert_eq!(error.code(), code, "run {run} step {step}");
                    let slot = match code {
                        "xbase.clock.too_far" => 0,
                        "xbase.ulid.invalid_parts" => 1,
                        _ => 2,
                    };
                    errors[slot] += 1;
                }
                (got, want) => panic!("run {run} step {step}: {got:?} against {want:?}"),
            }
        }
    }
    // Each documented error was met, and so were corrected clocks and
    // steps back that are not corrections.
    assert!(errors.iter().all(|&n| n > 0), "{errors:?}");
    assert!(corrections > 1_000, "{corrections}");
}

#[cfg(unix)]
#[test]
fn ids_are_unique() {
    // L1, L18
    // `new`: 1 000 IDs; two are equal with a chance below 2^-61 even if
    // all fall into one millisecond. `monotonic` and a generator: never
    // equal, by the rule.
    use std::collections::BTreeSet;
    let mut seen = BTreeSet::new();
    for _ in 0..1_000 {
        assert!(seen.insert(Ulid::new().unwrap()));
    }
    let mut seen = BTreeSet::new();
    let mut last = Ulid::monotonic().unwrap();
    let mut ids = UlidGenerator::new();
    let mut last_own = ids.next().unwrap();
    for _ in 0..DEFAULT_CASES {
        let id = Ulid::monotonic().unwrap();
        assert!(id > last);
        assert!(seen.insert(id));
        last = id;
        let own = ids.next().unwrap();
        assert!(own > last_own);
        last_own = own;
    }
}
