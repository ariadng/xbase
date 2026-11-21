// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `xbase::random` through its public functions: catalogue 7.6 of the
//! proposal.
//!
//! The items that need a broken or a fixed random source (short reads,
//! interrupts, end of file, wrong devices, the exact accept rule) are
//! unit tests next to the code, in `src/random/`, because only there can
//! a source be injected. Item 16 (tokens) belongs to another package.
//!
//! Every test that depends on chance says how unlikely a false failure
//! is. None is more likely than 2^-64.

/// The tests for platforms with a random source.
#[cfg(unix)]
mod with_a_source {
    use std::collections::BTreeSet;
    use xbase::{ErrorKind, random};

    #[test]
    fn empty_requests_succeed_and_check_the_source() {
        // R1
        // Changed by a ruling: the catalogue said the source is not
        // touched for an empty request. The rule now is the other way
        // round: the source is opened and checked for every length, so
        // that `Ok` never depends on the length. With a working source
        // both give `Ok`; the difference is tested with broken sources
        // in `src/random/os_unix.rs` and, for platforms without a
        // source, in `src/random/os_unsupported.rs` (R27).
        random::fill(&mut []).unwrap();
        assert_eq!(random::bytes(0).unwrap(), Vec::<u8>::new());
        assert_eq!(random::array::<0>().unwrap(), [0u8; 0]);
        random::ready().unwrap();
        // The other calls that need no random bit.
        let mut one = [7u8];
        random::shuffle(&mut one).unwrap();
        assert_eq!(one, [7]);
        random::shuffle::<u8>(&mut []).unwrap();
        assert_eq!(random::choose::<u8>(&[]).unwrap(), None);
        assert_eq!(random::below(1).unwrap(), 0);
        assert_eq!(random::between(9, 9).unwrap(), 9);
    }

    #[test]
    fn fill_of_many_sizes() {
        // R2
        for len in [1usize, 16, 256, 257, 4_096] {
            // A buffer that is all zero after a fill of `len` bytes has a
            // chance of 2^-(8 * len). For one byte that is 1 in 256, so
            // short buffers are filled until a byte is not zero: 32 fills
            // of one byte are all zero with a chance of 2^-256.
            let mut seen_non_zero = false;
            for _ in 0..32 {
                let mut buf = vec![0u8; len];
                random::fill(&mut buf).unwrap();
                seen_non_zero |= buf.iter().any(|&b| b != 0);
            }
            assert!(seen_non_zero, "{len} bytes stayed zero");
        }
    }

    #[test]
    fn fill_of_33_mib_loops_over_short_reads() {
        // R2
        // Linux gives at most 32 MiB less one byte per read, so this
        // buffer cannot be filled by one read.
        const LEN: usize = 33 * 1024 * 1024;
        let mut buf = vec![0u8; LEN];
        random::fill(&mut buf).unwrap();
        // The part past the first read was filled too: each 64-byte
        // piece of the last MiB is all zero with a chance of 2^-512.
        let tail = &buf[LEN - 1024 * 1024..];
        assert!(tail.chunks(64).all(|piece| piece.iter().any(|&b| b != 0)));
        let head = &buf[..1024 * 1024];
        assert!(head.chunks(64).all(|piece| piece.iter().any(|&b| b != 0)));
    }

    #[test]
    fn bytes_of_zero_and_of_too_many() {
        // R3
        assert!(random::bytes(0).unwrap().is_empty());
        assert_eq!(random::bytes(1).unwrap().len(), 1);
        assert_eq!(random::bytes(1_000).unwrap().len(), 1_000);
        for len in [usize::MAX, usize::MAX / 2 + 1, isize::MAX as usize] {
            let error = random::bytes(len).unwrap_err();
            assert_eq!(error.code(), "xbase.alloc.failed");
            assert_eq!(error.kind(), ErrorKind::OutOfMemory);
        }
    }

    #[test]
    fn arrays() {
        // R4
        assert_eq!(random::array::<0>().unwrap(), []);
        let key: [u8; 32] = random::array().unwrap();
        // All zero with a chance of 2^-256.
        assert_ne!(key, [0u8; 32]);
        let large = random::array::<1000>().unwrap();
        assert!(large.iter().any(|&b| b != 0));
    }

    #[test]
    fn draws_differ_and_are_not_zero() {
        // R5
        // Equal with a chance of 2^-256.
        assert_ne!(random::bytes(32).unwrap(), random::bytes(32).unwrap());
        assert_ne!(
            random::array::<32>().unwrap(),
            random::array::<32>().unwrap()
        );
        // All zero with a chance of 2^-512.
        let draw = random::bytes(64).unwrap();
        assert!(draw.iter().any(|&b| b != 0));
        // All bytes equal with a chance of 2^-504.
        assert!(draw.iter().any(|&b| b != draw[0]));
    }

    #[test]
    fn below_edges() {
        // R6
        let error = random::below(0).unwrap_err();
        assert_eq!(error.code(), "xbase.random.empty_range");
        assert_eq!(error.kind(), ErrorKind::InvalidArgument);
        for _ in 0..100 {
            assert_eq!(random::below(1).unwrap(), 0);
            assert!(random::below(2).unwrap() < 2);
            assert!(random::below(3).unwrap() < 3);
            assert!(random::below(u64::MAX).unwrap() < u64::MAX);
            assert!(random::below(1 << 63).unwrap() < 1 << 63);
            assert!(random::below((1 << 63) + 1).unwrap() <= 1 << 63);
        }
    }

    #[test]
    fn below_reaches_the_whole_range() {
        // R6
        // Not only in range: the top half of a large range is reached.
        // 200 draws below 2^63 + 1 that all stay below 2^62 have a chance
        // of 2^-200.
        let top = (0..200).any(|_| random::below((1 << 63) + 1).unwrap() >= 1 << 62);
        assert!(top);
        // And each value of a small range: 400 draws that never give
        // one of 0, 1, 2 have a chance below 3 * (2/3)^400 < 2^-230.
        let seen: BTreeSet<u64> = (0..400).map(|_| random::below(3).unwrap()).collect();
        assert_eq!(seen.len(), 3);
    }

    #[test]
    fn between_edges() {
        // R7
        for _ in 0..100 {
            assert_eq!(random::between(5, 5).unwrap(), 5);
            assert_eq!(random::between(0, 0).unwrap(), 0);
            assert_eq!(random::between(u64::MAX, u64::MAX).unwrap(), u64::MAX);
            random::between(0, u64::MAX).unwrap();
            assert!(random::between(u64::MAX - 1, u64::MAX).unwrap() >= u64::MAX - 1);
            assert!((1..=6).contains(&random::between(1, 6).unwrap()));
        }
        let error = random::between(7, 3).unwrap_err();
        assert_eq!(error.code(), "xbase.random.empty_range");
        assert_eq!(error.kind(), ErrorKind::InvalidArgument);
        assert!(random::between(1, 0).is_err());
        assert!(random::between(u64::MAX, 0).is_err());
        // Both ends are reached: 200 draws that give only one of two
        // values have a chance of 2^-199.
        let seen: BTreeSet<u64> = (0..200)
            .map(|_| random::between(u64::MAX - 1, u64::MAX).unwrap())
            .collect();
        assert_eq!(seen.len(), 2);
    }

    #[test]
    fn between_i64_edges() {
        // R8
        for _ in 0..100 {
            random::between_i64(i64::MIN, i64::MAX).unwrap();
            assert!((-1..=1).contains(&random::between_i64(-1, 1).unwrap()));
            assert_eq!(random::between_i64(i64::MIN, i64::MIN).unwrap(), i64::MIN);
            assert_eq!(random::between_i64(i64::MAX, i64::MAX).unwrap(), i64::MAX);
            assert!(random::between_i64(i64::MIN, -1).unwrap() < 0);
            assert!(random::between_i64(0, i64::MAX).unwrap() >= 0);
            assert!(random::between_i64(i64::MIN, i64::MIN + 1).unwrap() <= i64::MIN + 1);
            assert!(random::between_i64(i64::MAX - 1, i64::MAX).unwrap() >= i64::MAX - 1);
        }
        let error = random::between_i64(1, -1).unwrap_err();
        assert_eq!(error.code(), "xbase.random.empty_range");
        assert!(random::between_i64(i64::MAX, i64::MIN).is_err());
        // All three values come: a miss has a chance below 2^-170.
        let seen: BTreeSet<i64> = (0..300)
            .map(|_| random::between_i64(-1, 1).unwrap())
            .collect();
        assert_eq!(seen, BTreeSet::from([-1, 0, 1]));
        // Both signs come from the whole range: a miss is 2^-199.
        let signs: BTreeSet<bool> = (0..200)
            .map(|_| random::between_i64(i64::MIN, i64::MAX).unwrap() < 0)
            .collect();
        assert_eq!(signs.len(), 2);
    }

    #[test]
    fn shuffle_edges() {
        // R11
        let mut nothing: [u8; 0] = [];
        random::shuffle(&mut nothing).unwrap();
        let mut one = [String::from("only")];
        random::shuffle(&mut one).unwrap();
        assert_eq!(one, [String::from("only")]);

        // Both orders of two items in 200 runs: a miss is 2^-199.
        let orders: BTreeSet<[u8; 2]> = (0..200)
            .map(|_| {
                let mut pair = [1u8, 2];
                random::shuffle(&mut pair).unwrap();
                pair
            })
            .collect();
        assert_eq!(orders.len(), 2);

        let sorted: Vec<u32> = (0..52).collect();
        let mut deck = sorted.clone();
        random::shuffle(&mut deck).unwrap();
        // 52 cards left in order have a chance of 1 in 52!, below 2^-225.
        assert_ne!(deck, sorted);
        deck.sort_unstable();
        assert_eq!(deck, sorted);
    }

    #[test]
    fn shuffle_of_a_long_slice() {
        // R11
        // Longer than one buffer of random bits lasts.
        let sorted: Vec<u32> = (0..100_000).collect();
        let mut items = sorted.clone();
        random::shuffle(&mut items).unwrap();
        assert_ne!(items, sorted);
        items.sort_unstable();
        assert_eq!(items, sorted);
    }

    #[test]
    fn choose_edges() {
        // R13
        let nothing: [u8; 0] = [];
        assert_eq!(random::choose(&nothing).unwrap(), None);
        assert_eq!(random::choose(&["only"]).unwrap(), Some(&"only"));
        // Each of three items in 300 runs: a miss is below 2^-170.
        let items = ["a", "b", "c"];
        let seen: BTreeSet<&str> = (0..300)
            .map(|_| *random::choose(&items).unwrap().unwrap())
            .collect();
        assert_eq!(seen.len(), 3);
    }

    #[test]
    fn f64_is_in_the_unit_range() {
        // R14
        // The largest value with all bits set is tested with injected
        // bits in `src/random/mod.rs`.
        for _ in 0..10_000 {
            let x = random::f64().unwrap();
            assert!((0.0..1.0).contains(&x));
            // A multiple of 2^-53.
            let scaled = x * 9_007_199_254_740_992.0;
            assert_eq!(scaled, scaled.trunc());
        }
    }

    #[test]
    fn bool_gives_both_values() {
        // R15
        // 200 runs: a miss has a chance of 2^-199.
        let seen: BTreeSet<bool> = (0..200).map(|_| random::bool().unwrap()).collect();
        assert_eq!(seen.len(), 2);
    }

    #[test]
    fn the_integers_use_all_their_bits() {
        // 200 draws: a bit that is never set, or never clear, has a
        // chance of 2^-199 each; there are 248 bits here: below 2^-190.
        let (mut or8, mut and8) = (0u8, u8::MAX);
        let (mut or16, mut and16) = (0u16, u16::MAX);
        let (mut or32, mut and32) = (0u32, u32::MAX);
        let (mut or64, mut and64) = (0u64, u64::MAX);
        let (mut or128, mut and128) = (0u128, u128::MAX);
        for _ in 0..200 {
            let v = random::u8().unwrap();
            (or8, and8) = (or8 | v, and8 & v);
            let v = random::u16().unwrap();
            (or16, and16) = (or16 | v, and16 & v);
            let v = random::u32().unwrap();
            (or32, and32) = (or32 | v, and32 & v);
            let v = random::u64().unwrap();
            (or64, and64) = (or64 | v, and64 & v);
            let v = random::u128().unwrap();
            (or128, and128) = (or128 | v, and128 & v);
        }
        assert_eq!((or8, and8), (u8::MAX, 0));
        assert_eq!((or16, and16), (u16::MAX, 0));
        assert_eq!((or32, and32), (u32::MAX, 0));
        assert_eq!((or64, and64), (u64::MAX, 0));
        assert_eq!((or128, and128), (u128::MAX, 0));
    }

    #[test]
    fn eight_threads_draw_without_error_or_repeat() {
        // R24
        // The catalogue asks for "no duplicates" among 80 000 values of
        // 64 bits. That fails by chance once in about 2^32 runs
        // (80 000^2 / 2^65), which is far more often than this suite
        // allows. So, for the same intent:
        // - of the `u64` values at most one may be there twice (two
        //   repeats have a chance below 2^-65);
        // - each thread also draws 10 000 `u128` values, and of those
        //   none may repeat (chance below 2^-96).
        let threads: Vec<_> = (0..8)
            .map(|_| {
                std::thread::spawn(|| {
                    let mut small = Vec::with_capacity(10_000);
                    let mut large = Vec::with_capacity(10_000);
                    for _ in 0..10_000 {
                        small.push(random::u64().unwrap());
                        large.push(random::u128().unwrap());
                    }
                    (small, large)
                })
            })
            .collect();
        let mut small = BTreeSet::new();
        let mut large = BTreeSet::new();
        for thread in threads {
            let (s, l) = thread.join().unwrap();
            small.extend(s);
            large.extend(l);
        }
        assert!(small.len() >= 79_999, "{} repeats", 80_000 - small.len());
        assert_eq!(large.len(), 80_000);
    }

    #[test]
    fn many_threads_fill_at_the_same_time() {
        // 32 threads, each filling buffers of several sizes, with every
        // other kind of call mixed in. No error, and no two buffers of
        // 32 bytes or more start with the same 32 bytes (chance below
        // 2^-220).
        let threads: Vec<_> = (0..32)
            .map(|thread| {
                std::thread::spawn(move || {
                    let mut starts = Vec::new();
                    for round in 0..500usize {
                        let len = [32, 33, 64, 256, 257, 1_000, 5_000][(thread + round) % 7];
                        let mut buf = vec![0u8; len];
                        random::fill(&mut buf).unwrap();
                        starts.push(<[u8; 32]>::try_from(&buf[..32]).unwrap());
                        random::ready().unwrap();
                        assert!(random::below(10).unwrap() < 10);
                        let mut items = [1u8, 2, 3, 4, 5];
                        random::shuffle(&mut items).unwrap();
                        items.sort_unstable();
                        assert_eq!(items, [1, 2, 3, 4, 5]);
                    }
                    starts
                })
            })
            .collect();
        let mut all = BTreeSet::new();
        let mut count = 0;
        for thread in threads {
            for start in thread.join().unwrap() {
                count += 1;
                all.insert(start);
            }
        }
        assert_eq!(count, 32 * 500);
        assert_eq!(all.len(), count);
    }

    #[test]
    fn ready_can_be_called_again_and_again() {
        // R25
        // That the seeding step runs once is counted in
        // `src/random/os_unix.rs`.
        random::ready().unwrap();
        random::ready().unwrap();
        for _ in 0..1_000 {
            random::ready().unwrap();
        }
        assert_ne!(random::u128().unwrap(), random::u128().unwrap());
    }

    #[test]
    fn argument_errors_carry_no_cause_and_one_line() {
        let error = random::below(0).unwrap_err();
        assert!(std::error::Error::source(&error).is_none());
        assert!(!error.to_string().contains('\n'));
        let error = random::between_i64(5, 4).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidArgument);
    }
}

/// The tests for platforms without a random source (Windows, wasm). They
/// are type-checked on the build machine and were never run. The function
/// behind them is run on Linux by a unit test in
/// `src/random/os_unsupported.rs`.
#[cfg(not(unix))]
mod without_a_source {
    use xbase::{ErrorKind, Result, random};

    fn unsupported<T: std::fmt::Debug>(result: Result<T>) {
        let error = result.unwrap_err();
        assert_eq!(error.code(), "xbase.random.unsupported");
        assert_eq!(error.kind(), ErrorKind::Unsupported);
    }

    #[test]
    fn every_function_that_needs_the_source_is_unsupported() {
        // R27
        unsupported(random::ready());
        let mut buf = [0x55u8; 32];
        unsupported(random::fill(&mut buf));
        assert_eq!(buf, [0u8; 32]);
        unsupported(random::fill(&mut []));
        unsupported(random::bytes(0));
        unsupported(random::bytes(32));
        unsupported(random::array::<0>());
        unsupported(random::array::<32>());
        unsupported(random::u8());
        unsupported(random::u16());
        unsupported(random::u32());
        unsupported(random::u64());
        unsupported(random::u128());
        unsupported(random::bool());
        unsupported(random::f64());
        unsupported(random::below(1));
        unsupported(random::below(10));
        unsupported(random::between(5, 5));
        unsupported(random::between(0, u64::MAX));
        unsupported(random::between_i64(-1, 1));
        let mut items = [1u8, 2, 3];
        unsupported(random::shuffle(&mut items));
        assert_eq!(items, [1, 2, 3]);
        unsupported(random::shuffle::<u8>(&mut []));
        unsupported(random::choose(&items));
        unsupported(random::choose::<u8>(&[]));
        // An argument error is found before the source is asked.
        assert_eq!(
            random::below(0).unwrap_err().code(),
            "xbase.random.empty_range"
        );
        assert_eq!(
            random::between(7, 3).unwrap_err().code(),
            "xbase.random.empty_range"
        );
    }
}
