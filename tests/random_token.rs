// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `random::token` and `random::token_hex`: item 16 of catalogue 7.6.
//!
//! Every test that depends on chance says how unlikely a false failure
//! is.

/// The tests for platforms with a random source.
#[cfg(unix)]
mod with_a_source {
    use std::collections::BTreeSet;
    use xbase::{ErrorKind, base64, ct, hex, random};

    const URL_SAFE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    const HEX: &[u8] = b"0123456789abcdef";

    #[test]
    fn the_catalogue_cases() {
        // R16
        assert_eq!(random::token(0).unwrap(), "");
        let token = random::token(32).unwrap();
        assert_eq!(token.len(), 43);
        assert!(token.bytes().all(|c| URL_SAFE.contains(&c)), "{token}");
        let token = random::token_hex(16).unwrap();
        assert_eq!(token.len(), 32);
        assert!(token.bytes().all(|c| HEX.contains(&c)), "{token}");
        assert!(random::token(usize::MAX).is_err());
        // The same for the hex form.
        assert_eq!(random::token_hex(0).unwrap(), "");
        assert!(random::token_hex(usize::MAX).is_err());
    }

    #[test]
    fn an_empty_token_still_asks_the_source() {
        // R16
        // The ruling for this package: `Ok` must not depend on the
        // length, so a request for 0 bytes checks the source too. With a
        // working source that is `Ok("")`, as the catalogue says; with
        // none it is the error of the source (the test for other
        // platforms below, and the unit test in `src/random/token.rs`).
        random::ready().unwrap();
        assert_eq!(random::token(0).unwrap(), "");
        assert_eq!(random::token_hex(0).unwrap(), "");
    }

    #[test]
    fn lengths() {
        // R16
        // base64 without padding: 4 characters for 3 bytes, and 2 or 3
        // for a rest of 1 or 2. Hex: 2 for 1.
        for (bytes, base64_len) in [
            (0usize, 0usize),
            (1, 2),
            (2, 3),
            (3, 4),
            (4, 6),
            (15, 20),
            (16, 22),
            (17, 23),
            (32, 43),
            (33, 44),
            (64, 86),
            (1_000, 1_334),
            (1 << 20, 1_398_102),
        ] {
            let token = random::token(bytes).unwrap();
            assert_eq!(token.len(), base64_len, "{bytes} bytes");
            assert!(token.bytes().all(|c| URL_SAFE.contains(&c)));
            assert!(!token.contains('='));
            // It is the canonical text of exactly that many bytes.
            let raw = base64::URL_SAFE_NO_PAD.decode(&token).unwrap();
            assert_eq!(raw.len(), bytes);
            assert_eq!(base64::URL_SAFE_NO_PAD.encode(&raw).unwrap(), token);

            let token = random::token_hex(bytes).unwrap();
            assert_eq!(token.len(), bytes * 2, "{bytes} bytes");
            assert!(token.bytes().all(|c| HEX.contains(&c)));
            let raw = hex::LOWER.decode(&token).unwrap();
            assert_eq!(raw.len(), bytes);
        }
    }

    #[test]
    fn sizes_that_cannot_be_had_are_errors() {
        // R16
        // No abort and no panic: an error of the length check or of the
        // allocator.
        for bytes in [
            usize::MAX,
            usize::MAX - 1,
            usize::MAX / 2 + 1,
            usize::MAX / 2,
            usize::MAX / 4 * 3,
            usize::MAX / 4 * 3 + 1,
        ] {
            for error in [
                random::token(bytes).unwrap_err(),
                random::token_hex(bytes).unwrap_err(),
            ] {
                assert!(
                    matches!(
                        error.code(),
                        "xbase.encoding.too_long" | "xbase.alloc.failed"
                    ),
                    "{bytes}: {}",
                    error.code()
                );
                assert!(matches!(
                    error.kind(),
                    ErrorKind::LimitExceeded | ErrorKind::OutOfMemory
                ));
            }
        }
        // The text would not fit a `usize` although the bytes would.
        assert_eq!(
            random::token_hex(usize::MAX / 2 + 1).unwrap_err().code(),
            "xbase.encoding.too_long"
        );
        assert_eq!(
            random::token(usize::MAX).unwrap_err().code(),
            "xbase.encoding.too_long"
        );
    }

    #[test]
    fn every_symbol_of_each_alphabet_shows_up() {
        // R16
        // 4 096 bytes are 5 462 base64 characters. One given symbol is
        // missing with a chance of (63/64)^5462 < 2^-123; any of the 64
        // with less than 2^-117. In hex, 8 192 digits: (15/16)^8192,
        // far below 2^-700.
        let token = random::token(4_096).unwrap();
        let seen: BTreeSet<u8> = token.bytes().collect();
        assert_eq!(seen.len(), 64);
        assert!(seen.iter().all(|c| URL_SAFE.contains(c)));
        let token = random::token_hex(4_096).unwrap();
        let seen: BTreeSet<u8> = token.bytes().collect();
        assert_eq!(seen.len(), 16);
        assert!(seen.iter().all(|c| HEX.contains(c)));
    }

    #[test]
    fn two_tokens_differ() {
        // R16
        // 16 bytes: two tokens are equal with a chance of 2^-128. 1 000
        // of them hold a pair with a chance below 2^-108.
        let mut seen = BTreeSet::new();
        for _ in 0..1_000 {
            assert!(seen.insert(random::token(16).unwrap()));
            assert!(seen.insert(random::token_hex(16).unwrap()));
        }
        let a = random::token(32).unwrap();
        let b = random::token(32).unwrap();
        assert_ne!(a, b);
        // The comparison the documents ask for.
        assert!(!ct::eq(a.as_bytes(), b.as_bytes()));
        assert!(ct::eq(a.as_bytes(), a.clone().as_bytes()));
    }

    #[test]
    fn a_token_is_not_stuck_bits() {
        // R16
        // Over 64 tokens of 32 bytes, every bit of every byte is 0 at
        // least once and 1 at least once. For one bit the chance to be
        // stuck is 2^-63; for any of the 256 bits, 2^-55 ... so 128
        // tokens are used: 2^-127 per bit, below 2^-118 in all.
        let mut ones = [0u8; 32];
        let mut zeros = [0u8; 32];
        for _ in 0..128 {
            let raw = hex::decode(random::token_hex(32).unwrap()).unwrap();
            for (i, byte) in raw.iter().enumerate() {
                ones[i] |= byte;
                zeros[i] |= !byte;
            }
        }
        assert_eq!(ones, [0xFF; 32]);
        assert_eq!(zeros, [0xFF; 32]);
    }

    #[test]
    fn tokens_from_many_threads() {
        // R16
        let handles: Vec<_> = (0..8)
            .map(|_| {
                std::thread::spawn(|| {
                    (0..200)
                        .map(|_| random::token(16).unwrap())
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut seen = BTreeSet::new();
        for handle in handles {
            for token in handle.join().unwrap() {
                assert_eq!(token.len(), 22);
                assert!(seen.insert(token));
            }
        }
        assert_eq!(seen.len(), 1_600);
    }
}

/// Where xbase has no random source, no token is given, of any length.
#[cfg(not(unix))]
#[test]
fn without_a_source_every_length_is_an_error() {
    // R16
    for bytes in [0usize, 1, 16, 32] {
        assert_eq!(
            xbase::random::token(bytes).unwrap_err().code(),
            "xbase.random.unsupported"
        );
        assert_eq!(
            xbase::random::token_hex(bytes).unwrap_err().code(),
            "xbase.random.unsupported"
        );
    }
}
