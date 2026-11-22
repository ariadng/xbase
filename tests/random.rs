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

    #[test]
    fn a_slice_of_items_without_size_costs_no_time() {
        // R28 (a new item; see docs/plan/catalogue-additions.md)
        // Defect D1 of the edge-case audit: `shuffle` made one draw for
        // each item, and a slice of items that take no memory can hold
        // `usize::MAX` of them. 2^26 took five seconds; this slice
        // would take longer than the universe is old. The work runs on
        // a thread of its own, so that the old code fails the test and
        // does not hold the run.
        let (sender, receiver) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let mut units = [(); usize::MAX];
            let shuffled = random::shuffle(&mut units);
            let chosen = random::choose(&units).map(|item| item.copied());
            let mut vector = vec![(); usize::MAX];
            let vector_shuffled = random::shuffle(&mut vector);
            #[derive(Clone, Copy, PartialEq, Debug)]
            struct Nothing;
            let mut named = [Nothing; 1 << 40];
            let named_shuffled = random::shuffle(&mut named);
            let _ = sender.send((
                shuffled.is_ok(),
                chosen,
                vector_shuffled.is_ok(),
                named_shuffled.is_ok(),
            ));
        });
        let (shuffled, chosen, vector_shuffled, named_shuffled) = receiver
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("shuffle or choose on items without size did not come back");
        worker.join().unwrap();
        assert!(shuffled && vector_shuffled && named_shuffled);
        assert_eq!(chosen.unwrap(), Some(()));
        // Items with a size are still shuffled: two of them come in
        // both orders (200 runs: one order only has a chance of 2^-199).
        let mut orders = BTreeSet::new();
        for _ in 0..200 {
            let mut items = [1u8, 2];
            random::shuffle(&mut items).unwrap();
            orders.insert(items);
        }
        assert_eq!(orders.len(), 2);
    }

    #[test]
    fn more_bytes_than_a_vector_can_hold() {
        // R31 (a new item; see docs/plan/catalogue-additions.md)
        for len in [
            isize::MAX as usize + 1,
            isize::MAX as usize + 2,
            usize::MAX - 1,
            usize::MAX,
        ] {
            let error = random::bytes(len).unwrap_err();
            assert_eq!(error.code(), "xbase.alloc.failed");
            assert_eq!(error.kind(), ErrorKind::OutOfMemory);
            // The attribute `bytes` says how many were asked for.
            let attrs: Vec<_> = error.attrs().collect();
            assert_eq!(attrs.len(), 1);
            assert_eq!(attrs[0].0, "bytes");
            assert_eq!(attrs[0].1, &xbase::Attr::from(len));
            assert!(!error.to_string().contains(&len.to_string()));
        }
    }

    /// The exit status of a child that ran its part and found
    /// everything as it must be. A child that ran no test at all (a
    /// wrong name, a filter) ends with 0 and so fails the parent.
    const CHILD_OK: i32 = 42;

    /// The name of the variable that tells a run of this test program
    /// that it is the child of a test, and which one.
    const CHILD: &str = "XBASE_TEST_CHILD";

    /// Runs one test of this program again in a process of its own.
    fn child(test: &str, role: &str) -> std::process::Command {
        let program = std::env::current_exe().unwrap();
        let mut command = std::process::Command::new(program);
        command
            .args(["--exact", test, "--test-threads=1", "--nocapture"])
            .env(CHILD, role);
        command
    }

    /// Every call that needs the random source, with the name of each.
    fn every_call() -> Vec<(&'static str, xbase::Result<()>)> {
        use xbase::ulid::UlidGenerator;
        use xbase::uuid::UuidV7Generator;
        use xbase::{Ulid, Uuid};
        vec![
            ("ready", random::ready()),
            ("u64", random::u64().map(drop)),
            ("fill(&mut [])", random::fill(&mut [])),
            ("fill(&mut [0; 8])", random::fill(&mut [0u8; 8])),
            ("bytes(0)", random::bytes(0).map(drop)),
            ("bytes(8)", random::bytes(8).map(drop)),
            ("array::<0>()", random::array::<0>().map(drop)),
            ("array::<8>()", random::array::<8>().map(drop)),
            ("token(0)", random::token(0).map(drop)),
            ("token(16)", random::token(16).map(drop)),
            ("token_hex(0)", random::token_hex(0).map(drop)),
            ("shuffle(&mut [])", random::shuffle::<u8>(&mut [])),
            ("shuffle(&mut [(); 9])", random::shuffle(&mut [(); 9])),
            ("choose(&[])", random::choose::<u8>(&[]).map(drop)),
            ("below(1)", random::below(1).map(drop)),
            ("between(9, 9)", random::between(9, 9).map(drop)),
            ("bool", random::bool().map(drop)),
            ("Uuid::v4", Uuid::v4().map(drop)),
            ("Uuid::v7", Uuid::v7().map(drop)),
            (
                "UuidV7Generator::next",
                UuidV7Generator::new().next().map(drop),
            ),
            ("Ulid::new", Ulid::new().map(drop)),
            ("Ulid::monotonic", Ulid::monotonic().map(drop)),
            ("UlidGenerator::next", UlidGenerator::new().next().map(drop)),
        ]
    }

    #[test]
    fn no_free_file_descriptor() {
        // R29 (a new item; see docs/plan/catalogue-additions.md), R1.
        // A process that has used up its file descriptors before the
        // random source was ever opened: every call is an error, also
        // the ones for no bytes at all, and none panics. (The edge-case
        // audit found that `bytes(0)` and `array::<0>()` could skip the
        // source without any test seeing it: on a test machine the
        // source always works.)
        if std::env::var(CHILD).as_deref() == Ok("no-descriptor") {
            // Nothing of xbase has run in this process yet. Open files
            // until the system says no.
            let mut held = Vec::new();
            loop {
                match std::fs::File::open("/dev/null") {
                    Ok(file) => held.push(file),
                    Err(_) => break,
                }
                assert!(held.len() < 5_000_000, "no limit on open files?");
            }
            for round in 0..2 {
                for (name, result) in every_call() {
                    let error = match result {
                        Err(error) => error,
                        Ok(()) => panic!("{name}: Ok without a random source (round {round})"),
                    };
                    assert_eq!(error.code(), "xbase.random.unavailable", "{name}");
                    assert_eq!(error.kind(), ErrorKind::Unavailable, "{name}");
                    let cause = error
                        .find_source::<std::io::Error>()
                        .unwrap_or_else(|| panic!("{name}: no cause"));
                    // "Too many open files".
                    #[cfg(target_os = "linux")]
                    assert_eq!(cause.raw_os_error(), Some(24), "{name}: {cause}");
                    let _ = cause;
                }
            }
            // With descriptors free again every call works: a failure
            // is not remembered.
            drop(held);
            for (name, result) in every_call() {
                result.unwrap_or_else(|error| panic!("{name}: {error:?}"));
            }
            std::process::exit(CHILD_OK);
        }
        let status = child("with_a_source::no_free_file_descriptor", "no-descriptor")
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(CHILD_OK), "the child failed: {status}");
    }

    #[test]
    fn standard_streams_closed_at_the_start() {
        // R30 (a new item; see docs/plan/catalogue-additions.md)
        // A program that is started with standard input, output and
        // error closed. The first file it opens would get the number 0,
        // 1 or 2, and a log line to "standard error" could then go into
        // the random device. In a Rust program it does not come to
        // that: the runtime puts `/dev/null` on the three numbers
        // before `main`. This test pins what a caller sees: every call
        // works, and a log line to standard error is not a write error.
        // (A library loaded by a program in another language gets no
        // such help; that is a stated limit.)
        if std::env::var(CHILD).as_deref() == Ok("closed-streams") {
            for (name, result) in every_call() {
                if result.is_err() {
                    std::process::exit(10);
                }
                let _ = name;
            }
            use xbase::log::{JsonSink, Level, Logger, TextSink, stats};
            let before = stats();
            let logger = Logger::new(TextSink::stderr());
            logger.log(Level::Error, "t", &"to a closed standard error", &[]);
            logger.flush();
            let logger = Logger::new(JsonSink::stdout());
            logger.log(Level::Error, "t", &"to a closed standard output", &[]);
            logger.flush();
            let after = stats();
            if after.write_errors != before.write_errors || after.sink_panics != before.sink_panics
            {
                std::process::exit(11);
            }
            // The random source still works after the log lines.
            if random::u64().is_err() || every_call().iter().any(|(_, result)| result.is_err()) {
                std::process::exit(12);
            }
            std::process::exit(CHILD_OK);
        }
        // The shell closes the three streams and then becomes the test
        // program.
        let mut inner = child(
            "with_a_source::standard_streams_closed_at_the_start",
            "closed-streams",
        );
        let program = inner.get_program().to_owned();
        let arguments: Vec<_> = inner.get_args().map(|a| a.to_owned()).collect();
        let _ = &mut inner;
        let status = std::process::Command::new("sh")
            .arg("-c")
            .arg("exec \"$0\" \"$@\" <&- >&- 2>&-")
            .arg(program)
            .args(arguments)
            .env(CHILD, "closed-streams")
            .status()
            .expect("this test needs `sh`");
        assert_eq!(status.code(), Some(CHILD_OK), "the child failed: {status}");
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
