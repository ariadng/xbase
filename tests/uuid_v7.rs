// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Tests of the version 7 generator: catalogue 7.7 of the proposal,
//! items U6 to U14, with clocks and random bytes given by the test
//! through `next_from_parts`, and with many threads on `Uuid::v7`.
//!
//! U13 (a clock before 1970), U15 (a failing random source) and U16 (a
//! poisoned lock) need a look inside and are unit tests in
//! `src/uuid/v7.rs`; what can be seen from outside is tested here too.
//! Items U43 to U45 are not in the catalogue; this package added them.

mod common;

use common::Rng;
use xbase::error::codes;
use xbase::uuid::{UuidV7Generator, Variant, Version};
use xbase::{ErrorKind, Uuid};

/// 2^48 - 1: the last millisecond a version 7 UUID can hold.
const LAST_MILLIS: u64 = (1 << 48) - 1;

/// The 48 time bits.
fn time_of(uuid: Uuid) -> u64 {
    (uuid.to_u128() >> 80) as u64
}

/// The 12 bits after the version: the counter.
fn counter_of(uuid: Uuid) -> u16 {
    ((uuid.to_u128() >> 64) & 0xFFF) as u16
}

/// The 62 bits after the variant.
fn rand_b_of(uuid: Uuid) -> u64 {
    (uuid.to_u128() as u64) & (u64::MAX >> 2)
}

/// Ten bytes: a counter seed and eight bytes for `rand_b`.
fn random(seed: u16, tail: u64) -> [u8; 10] {
    let mut bytes = [0u8; 10];
    bytes[..2].copy_from_slice(&seed.to_be_bytes());
    bytes[2..].copy_from_slice(&tail.to_be_bytes());
    bytes
}

#[track_caller]
fn assert_v7(uuid: Uuid) {
    assert_eq!(uuid.version(), Some(Version::V7));
    assert_eq!(uuid.variant(), Variant::Rfc);
}

/// A generator whose last UUID has this time and counter.
fn generator_at(millis: u64, counter: u16) -> (UuidV7Generator, Uuid) {
    assert!(counter <= 0xFFF);
    let mut generator = UuidV7Generator::new();
    // A seed has 11 bits; the rest is counted up.
    let seed = counter.min(0x7FF);
    let mut last = generator.next_from_parts(millis, random(seed, 0)).unwrap();
    for _ in seed..counter {
        last = generator.next_from_parts(millis, random(0, 0)).unwrap();
    }
    assert_eq!((time_of(last), counter_of(last)), (millis, counter));
    (generator, last)
}

// ------------------------------------------------------- the real generators

#[cfg(unix)]
#[test]
fn one_thread_is_strictly_increasing() {
    // U6
    let mut last: Option<(Uuid, String)> = None;
    for _ in 0..10_000 {
        let uuid = Uuid::v7().unwrap();
        assert_v7(uuid);
        let text = uuid.to_string();
        if let Some((before, before_text)) = &last {
            assert!(uuid > *before);
            assert!(uuid.to_bytes() > before.to_bytes());
            assert!(text > *before_text);
            assert!(uuid.to_u128() > before.to_u128());
        }
        last = Some((uuid, text));
    }
    // The time inside is close to the clock: the test started after
    // 2020, and the generator can run ahead by a few milliseconds only.
    let millis = last.unwrap().0.unix_millis().unwrap();
    assert!(millis > 1_577_836_800_000);
    let clock = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    assert!((millis - clock).abs() < 60_000, "{millis} against {clock}");
}

#[cfg(unix)]
#[test]
fn a_generator_of_its_own_is_strictly_increasing() {
    // U6
    let mut generator = UuidV7Generator::default();
    let mut last = generator.next().unwrap();
    assert_v7(last);
    for _ in 0..10_000 {
        let uuid = generator.next().unwrap();
        assert_v7(uuid);
        assert!(uuid > last);
        assert!(uuid.to_string() > last.to_string());
        // Same millisecond: the counter went up by exactly one.
        if time_of(uuid) == time_of(last) {
            assert_eq!(counter_of(uuid), counter_of(last) + 1);
        } else {
            assert!(counter_of(uuid) <= 0x7FF);
        }
        last = uuid;
    }
    // The real calls and the injected ones share the state.
    let ahead = time_of(last) + 10_000;
    let jumped = generator.next_from_parts(ahead, random(5, 0)).unwrap();
    let after = generator.next().unwrap();
    assert!(jumped > last && after > jumped);
    assert_eq!(time_of(after), ahead);
    assert_eq!(counter_of(after), 6);
}

#[cfg(unix)]
#[test]
fn eight_threads() {
    // U7
    const THREADS: usize = 8;
    const PER_THREAD: usize = 5_000;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(THREADS));
    let handles: Vec<_> = (0..THREADS)
        .map(|_| {
            let barrier = std::sync::Arc::clone(&barrier);
            std::thread::spawn(move || {
                barrier.wait();
                (0..PER_THREAD)
                    .map(|_| Uuid::v7().unwrap())
                    .collect::<Vec<Uuid>>()
            })
        })
        .collect();
    let per_thread: Vec<Vec<Uuid>> = handles.into_iter().map(|h| h.join().unwrap()).collect();

    let mut all = Vec::with_capacity(THREADS * PER_THREAD);
    for seen in &per_thread {
        assert_eq!(seen.len(), PER_THREAD);
        // What one thread saw is increasing.
        assert!(seen.windows(2).all(|pair| pair[0] < pair[1]));
        all.extend_from_slice(seen);
    }
    all.sort();
    // The merged set has no duplicate, as values ...
    assert!(all.windows(2).all(|pair| pair[0] < pair[1]));
    // ... and, stronger, in the 60 bits of time and counter alone: the
    // order never rests on the random bits.
    assert!(
        all.windows(2)
            .all(|pair| (pair[0].to_u128() >> 64) < (pair[1].to_u128() >> 64))
    );
    assert!(all.iter().all(|uuid| uuid.version() == Some(Version::V7)));
}

#[cfg(unix)]
#[test]
fn calls_in_a_known_order_give_ids_in_that_order() {
    // U45
    // Not in the catalogue. U7 checks each thread and the merged set.
    // This checks the promise across threads: a call that began after
    // another call had returned gives the larger UUID.
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    // Part 1: the calls are made one after the other under a lock, and
    // written down in that order.
    let log = Arc::new(Mutex::new(Vec::<Uuid>::new()));
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let log = Arc::clone(&log);
            std::thread::spawn(move || {
                for _ in 0..2_000 {
                    let mut log = log.lock().unwrap();
                    log.push(Uuid::v7().unwrap());
                }
            })
        })
        .collect();
    handles.into_iter().for_each(|h| h.join().unwrap());
    let log = log.lock().unwrap();
    assert_eq!(log.len(), 16_000);
    assert!(log.windows(2).all(|pair| pair[0] < pair[1]));

    // Part 2: the calls run freely. A shared counter is read before and
    // after each call. If call A got its "after" number before call B
    // got its "before" number, A returned before B began.
    let ticket = Arc::new(AtomicU64::new(0));
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let ticket = Arc::clone(&ticket);
            std::thread::spawn(move || {
                (0..3_000)
                    .map(|_| {
                        let before = ticket.fetch_add(1, Ordering::SeqCst);
                        let uuid = Uuid::v7().unwrap();
                        let after = ticket.fetch_add(1, Ordering::SeqCst);
                        (uuid, before, after)
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let mut calls: Vec<(Uuid, u64, u64)> = handles
        .into_iter()
        .flat_map(|h| h.join().unwrap())
        .collect();
    calls.sort();
    // In the order of the UUIDs: no later UUID may come from a call that
    // had returned before this call began.
    let mut earliest_return_after = u64::MAX;
    for &(uuid, before, after) in calls.iter().rev() {
        assert!(
            earliest_return_after > before,
            "{uuid} was made after a call that returned a larger UUID"
        );
        earliest_return_after = earliest_return_after.min(after);
    }
}

// ----------------------------------------------------------- injected clocks

#[test]
fn same_millisecond() {
    // U8
    let mut generator = UuidV7Generator::new();
    let millis = 1_645_557_742_000;
    let uuids: Vec<Uuid> = (0..5u64)
        .map(|n| {
            // A different seed each time: it is used on the first call only.
            generator
                .next_from_parts(millis, random(0x0123 + 0x100 * n as u16, 0x1111 * (n + 1)))
                .unwrap()
        })
        .collect();
    for (n, uuid) in uuids.iter().enumerate() {
        assert_v7(*uuid);
        assert_eq!(time_of(*uuid), millis);
        assert_eq!(uuid.unix_millis(), Some(millis as i64));
        assert_eq!(counter_of(*uuid), 0x0123 + n as u16);
        assert_eq!(rand_b_of(*uuid), 0x1111 * (n as u64 + 1));
    }
    assert!(uuids.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(uuids[0].to_string(), "017f22e2-79b0-7123-8000-000000001111");
    assert_eq!(uuids[4].to_string(), "017f22e2-79b0-7127-8000-000000005555");

    // The order does not rest on rand_b: the largest first, then zero.
    let mut generator = UuidV7Generator::new();
    let first = generator.next_from_parts(millis, [0xFF; 10]).unwrap();
    let second = generator.next_from_parts(millis, [0x00; 10]).unwrap();
    assert!(second > first);
    assert_eq!(rand_b_of(first), u64::MAX >> 2);
    assert_eq!(rand_b_of(second), 0);
}

#[test]
fn the_clock_steps_back() {
    // U9
    let start = 1_645_557_742_000u64;
    let mut generator = UuidV7Generator::new();
    let mut last = generator.next_from_parts(start, random(0x10, 7)).unwrap();
    let mut expected_counter = 0x10;
    for clock in [
        start - 1,
        start - 3_600_000,
        0,
        start - 1,
        start,
        1,
        start,
        0,
    ] {
        // The seed is the largest, the random part the smallest: neither
        // may decide.
        let uuid = generator.next_from_parts(clock, random(0x7FF, 0)).unwrap();
        expected_counter += 1;
        assert!(uuid > last);
        assert_eq!(time_of(uuid), start, "the stored time is kept");
        assert_eq!(counter_of(uuid), expected_counter);
        last = uuid;
    }
    // The clock catches up: one more in the old millisecond, then a new one.
    let uuid = generator.next_from_parts(start, random(0, 0)).unwrap();
    assert_eq!(
        (time_of(uuid), counter_of(uuid)),
        (start, expected_counter + 1)
    );
    let next = generator
        .next_from_parts(start + 1, random(0x21, 0))
        .unwrap();
    assert_eq!((time_of(next), counter_of(next)), (start + 1, 0x21));
    assert!(next > uuid && uuid > last);
}

#[test]
fn more_calls_than_the_counter_has_room_for() {
    // U10
    let millis = 5_000u64;
    let mut generator = UuidV7Generator::new();
    let mut last = generator.next_from_parts(millis, random(0x7FF, 0)).unwrap();
    assert_eq!(counter_of(last), 0x7FF);
    // Seed 0x7FF: 2 049 UUIDs fit into the millisecond.
    for call in 2..=2_049u16 {
        let uuid = generator.next_from_parts(millis, random(0x7FF, 0)).unwrap();
        assert!(uuid > last);
        assert_eq!(time_of(uuid), millis);
        assert_eq!(counter_of(uuid), 0x7FF + call - 1);
        last = uuid;
    }
    assert_eq!(counter_of(last), 0xFFF);
    // The next one moves the time field by 1 and seeds again.
    let moved = generator
        .next_from_parts(millis, random(0x0345, 9))
        .unwrap();
    assert!(moved > last);
    assert_eq!(time_of(moved), millis + 1);
    assert_eq!(counter_of(moved), 0x0345);
    assert_eq!(rand_b_of(moved), 9);
    assert_v7(moved);
    // And it keeps increasing, still with the clock at the old value.
    let mut last = moved;
    for _ in 0..5_000 {
        let uuid = generator.next_from_parts(millis, random(0, 0)).unwrap();
        assert!(uuid > last);
        last = uuid;
    }
    // 0xFFF - 0x345 more fitted, then 4 096 per millisecond with seed 0.
    assert_eq!(time_of(last), millis + 2);

    // From 0xFFE: one more fits, then the time moves.
    let (mut generator, at_ffe) = generator_at(77, 0xFFE);
    let at_fff = generator.next_from_parts(77, random(0x7FF, 0)).unwrap();
    assert_eq!((time_of(at_fff), counter_of(at_fff)), (77, 0xFFF));
    let moved = generator.next_from_parts(77, random(0, 0)).unwrap();
    assert_eq!((time_of(moved), counter_of(moved)), (78, 0));
    assert!(at_ffe < at_fff && at_fff < moved);
}

#[test]
fn the_seed_has_eleven_bits() {
    // U11
    let mut generator = UuidV7Generator::new();
    let first = generator.next_from_parts(1, [0xFF; 10]).unwrap();
    assert_eq!(counter_of(first), 0x7FF);
    assert_eq!(first.to_string(), "00000000-0001-77ff-bfff-ffffffffffff");
    // Every new millisecond, and after an overflow too.
    let second = generator.next_from_parts(2, [0xFF; 10]).unwrap();
    assert_eq!(counter_of(second), 0x7FF);
    let (mut generator, _) = generator_at(9, 0xFFF);
    let moved = generator.next_from_parts(9, [0xFF; 10]).unwrap();
    assert_eq!((time_of(moved), counter_of(moved)), (10, 0x7FF));
    // All 16 bits of the two seed bytes, one at a time.
    for bit in 0..16 {
        let mut generator = UuidV7Generator::new();
        let uuid = generator.next_from_parts(3, random(1 << bit, 0)).unwrap();
        let expected = if bit < 11 { 1 << bit } else { 0 };
        assert_eq!(counter_of(uuid), expected, "bit {bit}");
    }
    // `v7_from_parts` has no counter: it keeps all 12 bits.
    let stateless = Uuid::v7_from_parts(1, [0xFF; 10]).unwrap();
    assert_eq!(counter_of(stateless), 0xFFF);
}

#[test]
fn exhausted_at_the_last_millisecond() {
    // U12
    let (mut generator, at_fff) = generator_at(LAST_MILLIS, 0xFFF);
    assert_eq!(at_fff.to_string(), "ffffffff-ffff-7fff-8000-000000000000");
    for clock in [LAST_MILLIS, 0, 1_000, LAST_MILLIS] {
        let error = generator
            .next_from_parts(clock, random(0x7FF, 1))
            .unwrap_err();
        assert_eq!(error.code(), codes::UUID_EXHAUSTED);
        assert_eq!(error.kind(), ErrorKind::Exhausted);
        assert_eq!(error.position(), None);
    }
    // The state is unchanged: a second generator brought to 0xFFE gives
    // 0xFFF and then fails in the same way; and the debug text of the
    // first one is what it was.
    let before = format!("{generator:?}");
    assert!(generator.next_from_parts(LAST_MILLIS, [0; 10]).is_err());
    assert_eq!(format!("{generator:?}"), before);

    // From 0xFFE at the last millisecond: exactly one more.
    let (mut generator, at_ffe) = generator_at(LAST_MILLIS, 0xFFE);
    let last_one = generator.next_from_parts(LAST_MILLIS, [0xFF; 10]).unwrap();
    assert!(last_one > at_ffe);
    assert_eq!(
        (time_of(last_one), counter_of(last_one)),
        (LAST_MILLIS, 0xFFF)
    );
    assert_eq!(last_one.to_string(), "ffffffff-ffff-7fff-bfff-ffffffffffff");
    let error = generator.next_from_parts(LAST_MILLIS, [0; 10]).unwrap_err();
    assert_eq!(error.code(), codes::UUID_EXHAUSTED);
    // One millisecond earlier there is room: the time moves to the last.
    let (mut generator, _) = generator_at(LAST_MILLIS - 1, 0xFFF);
    let moved = generator.next_from_parts(0, random(0x7FF, 0)).unwrap();
    assert_eq!((time_of(moved), counter_of(moved)), (LAST_MILLIS, 0x7FF));
}

#[test]
fn clock_past_the_limit() {
    // U13
    // A clock before 1970 cannot be written as a `u64`; that half of the
    // item is a unit test in `src/uuid/v7.rs`.
    let mut generator = UuidV7Generator::new();
    for millis in [LAST_MILLIS + 1, LAST_MILLIS + 2, 1 << 63, u64::MAX] {
        let error = generator.next_from_parts(millis, [0xFF; 10]).unwrap_err();
        assert_eq!(error.code(), codes::CLOCK_TOO_FAR);
        assert_eq!(error.kind(), ErrorKind::OutOfRange);
    }
    // 2^48 - 1 itself is fine, also as the first call.
    let uuid = generator
        .next_from_parts(LAST_MILLIS, random(3, 0))
        .unwrap();
    assert_eq!((time_of(uuid), counter_of(uuid)), (LAST_MILLIS, 3));
    assert_eq!(uuid.unix_millis(), Some(LAST_MILLIS as i64));
}

#[test]
fn a_failed_call_changes_nothing() {
    // U43
    // Not in the catalogue: U12 and U15 ask for an unchanged state after
    // `exhausted` and after a random failure. The same must hold after a
    // clock error, before the first UUID and after it.
    let mut generator = UuidV7Generator::new();
    let fresh = format!("{generator:?}");
    assert!(generator.next_from_parts(1 << 48, [0xFF; 10]).is_err());
    assert_eq!(format!("{generator:?}"), fresh);
    // Still "no UUID yet": time 0 is taken as a new millisecond, with a seed.
    let first = generator.next_from_parts(0, random(0x055, 0)).unwrap();
    assert_eq!((time_of(first), counter_of(first)), (0, 0x055));

    let mut generator = UuidV7Generator::new();
    let a = generator.next_from_parts(1_000, random(0x100, 0)).unwrap();
    let state = format!("{generator:?}");
    for millis in [1 << 48, u64::MAX] {
        assert!(generator.next_from_parts(millis, [0xFF; 10]).is_err());
        assert_eq!(format!("{generator:?}"), state);
    }
    // No counter value was skipped or repeated, and the far time was
    // not taken over.
    let b = generator.next_from_parts(1_000, random(0x7FF, 0)).unwrap();
    assert_eq!((time_of(b), counter_of(b)), (1_000, 0x101));
    assert!(b > a);
}

#[test]
fn clock_at_zero() {
    // U14
    let mut generator = UuidV7Generator::new();
    let first = generator.next_from_parts(0, random(0x2AA, 0)).unwrap();
    assert_v7(first);
    assert_eq!(first.to_string(), "00000000-0000-72aa-8000-000000000000");
    assert_eq!(first.unix_millis(), Some(0));
    let mut last = first;
    for n in 1..=10u16 {
        let uuid = generator.next_from_parts(0, random(0, 0)).unwrap();
        assert!(uuid > last);
        assert_eq!((time_of(uuid), counter_of(uuid)), (0, 0x2AA + n));
        last = uuid;
    }
    let later = generator.next_from_parts(1, random(0, 0)).unwrap();
    assert!(later > last);
    assert_eq!((time_of(later), counter_of(later)), (1, 0));
    // The very first UUID with all-zero input: seeded, not counted up.
    let mut generator = UuidV7Generator::new();
    let zero = generator.next_from_parts(0, [0; 10]).unwrap();
    assert_eq!(zero.to_string(), "00000000-0000-7000-8000-000000000000");
    let one = generator.next_from_parts(0, [0; 10]).unwrap();
    assert_eq!(one.to_string(), "00000000-0000-7001-8000-000000000000");
}

#[test]
fn the_time_ran_ahead_and_the_clock_catches_up() {
    // U44
    // Not in the catalogue: after an overflow the stored time is ahead
    // of the clock. A clock at or below the stored time counts up; only
    // a clock above it starts a new millisecond.
    let (mut generator, _) = generator_at(100, 0xFFF);
    let ahead = generator.next_from_parts(100, random(0x010, 0)).unwrap();
    assert_eq!((time_of(ahead), counter_of(ahead)), (101, 0x010));
    // The clock is still behind, then level.
    let a = generator.next_from_parts(100, random(0x7FF, 0)).unwrap();
    let b = generator.next_from_parts(101, random(0x7FF, 0)).unwrap();
    assert_eq!((time_of(a), counter_of(a)), (101, 0x011));
    assert_eq!((time_of(b), counter_of(b)), (101, 0x012));
    // The clock passes: a new millisecond, with the smallest seed.
    let c = generator.next_from_parts(102, random(0, 0)).unwrap();
    assert_eq!((time_of(c), counter_of(c)), (102, 0));
    assert!(ahead < a && a < b && b < c);
}

#[test]
fn random_clocks_never_break_the_order() {
    // Property 7 of proposal 8.4: clocks that go forward, stand still,
    // go back and sit at the limits. The output is strictly increasing
    // until an error, the error is a documented one, and after an error
    // the generator goes on as if the call had not been made.
    let mut rng = Rng::new(common::DEFAULT_SEED);
    let (mut exhausted, mut too_far) = (0u32, 0u32);
    for round in 0..200 {
        let mut generator = UuidV7Generator::new();
        let mut clock: u64 = match round % 4 {
            0 => 0,
            1 => rng.below(1 << 48),
            2 => LAST_MILLIS - rng.below(3),
            _ => 1_645_557_742_000,
        };
        let mut last: Option<Uuid> = None;
        // Some rounds begin just before the end of time and run long
        // enough to fill the last millisecond.
        let near_the_end = round % 8 == 2;
        if near_the_end {
            let (at, uuid) = generator_at(LAST_MILLIS - 1, 0xFE0);
            generator = at;
            last = Some(uuid);
        }
        for _ in 0..(if near_the_end { 6_000 } else { 500 }) {
            clock = match rng.below(10) {
                0..=3 => clock,
                4..=5 => clock.saturating_add(1 + rng.below(3)),
                6 => clock.saturating_sub(1 + rng.below(5_000)),
                7 => rng.below(1 << 48),
                8 => LAST_MILLIS - rng.below(2),
                _ => (1 << 48) + rng.below(4),
            };
            let mut bytes = [0u8; 10];
            rng.fill(&mut bytes);
            // Often push the counter to its end.
            if rng.one_in(3) {
                bytes[0] = 0xFF;
                bytes[1] = 0xFF;
            }
            let state = format!("{generator:?}");
            match generator.next_from_parts(clock, bytes) {
                Ok(uuid) => {
                    assert_v7(uuid);
                    if let Some(last) = last {
                        assert!(uuid > last, "{uuid} after {last}");
                        // The time never goes back, and never jumps past
                        // the clock by more than one step.
                        assert!(time_of(uuid) >= time_of(last));
                        assert!(time_of(uuid) <= time_of(last).max(clock) + 1);
                    } else {
                        assert_eq!(time_of(uuid), clock);
                    }
                    assert!(time_of(uuid) >= clock.min(LAST_MILLIS));
                    assert_eq!(rand_b_of(uuid).to_be_bytes()[1..], bytes[3..]);
                    last = Some(uuid);
                    clock = clock.min(LAST_MILLIS);
                }
                Err(error) => {
                    if clock > LAST_MILLIS {
                        assert_eq!(error.code(), codes::CLOCK_TOO_FAR);
                        too_far += 1;
                        clock = LAST_MILLIS - rng.below(1_000);
                    } else {
                        assert_eq!(error.code(), codes::UUID_EXHAUSTED);
                        exhausted += 1;
                        let last = last.expect("exhausted needs a UUID before it");
                        assert_eq!((time_of(last), counter_of(last)), (LAST_MILLIS, 0xFFF));
                    }
                    assert_eq!(format!("{generator:?}"), state);
                }
            }
        }
    }
    // Both errors were met, many times.
    assert!(too_far > 1_000, "{too_far}");
    assert!(exhausted > 1_000, "{exhausted}");
}

#[test]
fn two_generators_are_independent() {
    let mut a = UuidV7Generator::new();
    let mut b = UuidV7Generator::default();
    let a1 = a.next_from_parts(10, random(1, 0)).unwrap();
    let b1 = b.next_from_parts(10, random(1, 0)).unwrap();
    assert_eq!(a1, b1);
    let a2 = a.next_from_parts(10, random(0, 1)).unwrap();
    let b2 = b.next_from_parts(11, random(0, 1)).unwrap();
    assert_eq!((time_of(a2), counter_of(a2)), (10, 2));
    assert_eq!((time_of(b2), counter_of(b2)), (11, 0));
}
