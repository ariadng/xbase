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
//! U49 and U50 were added after the wave 2 review. U46 and U47 (what a
//! generator does in the child of a `fork`) are unit tests in
//! `src/uuid/v7.rs`: std has no `fork`, so the state is copied by hand
//! there and the ID of the running program is given by the test.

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
    // "Back" has a bound of 10 seconds (finding S4 of the security
    // review); `a_clock_that_was_wrong_and_is_set_right` is about a
    // clock that is further behind.
    for clock in [
        start - 1,
        start - 3_600,
        start - 10_000,
        start - 1,
        start,
        start - 9_999,
        start,
        start - 10_000,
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
fn a_clock_that_was_wrong_and_is_set_right_starts_the_generator_again() {
    // U53 (a new item; see docs/plan/catalogue-additions.md)
    // Finding S4 of the security review: one reading of the clock far
    // ahead set the time of every later UUID of the program, and one
    // reading at the last millisecond left the generator returning
    // `exhausted` for ever after 2 049 more UUIDs. A time more than 10
    // seconds below the largest time given is now taken as a corrected
    // clock.
    let year = 31_536_000_000u64;
    let now = 1_800_000_000_000u64;
    let mut generator = UuidV7Generator::new();
    let a = generator.next_from_parts(now, random(0x10, 1)).unwrap();
    // One wrong reading, a year ahead.
    let wrong = generator
        .next_from_parts(now + year, random(0x20, 2))
        .unwrap();
    assert_eq!((time_of(wrong), counter_of(wrong)), (now + year, 0x20));
    assert!(wrong > a);
    // The clock is right again: the time of the clock and a fresh
    // counter, not the wrong time with the counter plus 1.
    let b = generator.next_from_parts(now + 1, random(0x30, 3)).unwrap();
    assert_eq!((time_of(b), counter_of(b)), (now + 1, 0x30));
    // This is the one place where the order does not hold.
    assert!(b < wrong);
    // From there everything is as before.
    let c = generator.next_from_parts(now + 1, random(0, 0)).unwrap();
    assert_eq!((time_of(c), counter_of(c)), (now + 1, 0x31));
    let d = generator
        .next_from_parts(now - 9_999, random(0, 0))
        .unwrap();
    assert_eq!((time_of(d), counter_of(d)), (now + 1, 0x32));
    let e = generator.next_from_parts(now + 2, random(5, 0)).unwrap();
    assert_eq!((time_of(e), counter_of(e)), (now + 2, 5));
    assert!(a < b && b < c && c < d && d < e);

    // The border, to the millisecond: 10 000 behind keeps the time,
    // 10 001 behind starts again.
    for (behind, again) in [
        (9_999u64, false),
        (10_000, false),
        (10_001, true),
        (10_002, true),
    ] {
        let mut generator = UuidV7Generator::new();
        let first = generator.next_from_parts(now, random(0x10, 0)).unwrap();
        let uuid = generator
            .next_from_parts(now - behind, random(0x40, 0))
            .unwrap();
        if again {
            assert_eq!((time_of(uuid), counter_of(uuid)), (now - behind, 0x40));
            assert!(uuid < first);
        } else {
            assert_eq!((time_of(uuid), counter_of(uuid)), (now, 0x11), "{behind}");
        }
    }

    // The bound is measured from the largest time the clock gave, not
    // from the time of the last UUID. Full counters move that time
    // ahead of the clock; this is not a wrong clock, however far it
    // goes, and never starts the generator again.
    let mut generator = UuidV7Generator::new();
    let mut last = generator.next_from_parts(now, [0xFF; 10]).unwrap();
    // 2 049 UUIDs fill a counter that began at 0x7FF; 30 000 000 calls
    // would be needed to run 10 seconds ahead. Here: 12 milliseconds.
    for _ in 0..(12 * 2_049) {
        let uuid = generator.next_from_parts(now, [0xFF; 10]).unwrap();
        assert!(uuid > last);
        last = uuid;
    }
    assert_eq!(time_of(last), now + 12);
    // And a generator whose time is far ahead through a state that the
    // test builds by hand-sized steps: the clock stays where it was, the
    // order is kept.
    let (mut generator, at) = generator_at(now, 0xFFF);
    let mut last = at;
    for _ in 0..5_000 {
        let uuid = generator.next_from_parts(now - 10_000, [0xFF; 10]).unwrap();
        assert!(uuid > last);
        last = uuid;
    }

    // At the last millisecond a full counter is `exhausted` for every
    // clock up to 10 seconds below, and no longer for ever.
    let (mut generator, _) = generator_at(LAST_MILLIS, 0xFFF);
    for clock in [LAST_MILLIS, LAST_MILLIS - 10_000] {
        let error = generator.next_from_parts(clock, [0; 10]).unwrap_err();
        assert_eq!(error.code(), codes::UUID_EXHAUSTED);
    }
    let uuid = generator.next_from_parts(now, random(7, 0)).unwrap();
    assert_eq!((time_of(uuid), counter_of(uuid)), (now, 7));
    // The reviewer's run: one reading at the last millisecond, then the
    // right time again. It gave 2 049 UUIDs and then `exhausted`.
    let mut generator = UuidV7Generator::new();
    generator.next_from_parts(now, [0xFF; 10]).unwrap();
    generator.next_from_parts(LAST_MILLIS, [0xFF; 10]).unwrap();
    for _ in 0..10_000 {
        let uuid = generator.next_from_parts(now, [0xFF; 10]).unwrap();
        assert!(time_of(uuid) < now + 10);
    }

    // The real calls carry a time near the real clock.
    #[cfg(unix)]
    {
        let real = Uuid::v7().unwrap();
        let mut own = UuidV7Generator::new();
        let other = own.next().unwrap();
        assert!(time_of(real).abs_diff(time_of(other)) < 60_000);
    }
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
    // For every clock up to 10 seconds below; a clock further below is
    // a corrected clock (U53).
    for clock in [
        LAST_MILLIS,
        LAST_MILLIS - 10_000,
        LAST_MILLIS - 1_000,
        LAST_MILLIS,
    ] {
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
    let moved = generator
        .next_from_parts(LAST_MILLIS - 101, random(0x7FF, 0))
        .unwrap();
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
    let (mut exhausted, mut too_far, mut corrections) = (0u32, 0u32, 0u32);
    for round in 0..200 {
        let mut generator = UuidV7Generator::new();
        let mut clock: u64 = match round % 4 {
            0 => 0,
            1 => rng.below(1 << 48),
            2 => LAST_MILLIS - rng.below(3),
            _ => 1_645_557_742_000,
        };
        let mut last: Option<Uuid> = None;
        let mut high = 0u64;
        // Some rounds begin just before the end of time and run long
        // enough to fill the last millisecond.
        let near_the_end = round % 8 == 2;
        if near_the_end {
            let (at, uuid) = generator_at(LAST_MILLIS - 1, 0xFE0);
            generator = at;
            last = Some(uuid);
            high = LAST_MILLIS - 1;
        }
        for _ in 0..(if near_the_end { 6_000 } else { 500 }) {
            clock = match rng.below(10) {
                0..=3 => clock,
                4..=5 => clock.saturating_add(1 + rng.below(3)),
                6 if near_the_end => clock.saturating_sub(1 + rng.below(50)),
                6 => clock.saturating_sub(1 + rng.below(5_000)),
                // A clock far from where it was is a corrected clock
                // when it is below. The rounds near the end of time
                // stay there, so that the last millisecond fills up.
                7 if near_the_end => LAST_MILLIS - rng.below(5_000),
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
                    // More than 10 seconds below the largest clock so
                    // far: a corrected clock. The generator starts
                    // again; the order does not hold across it.
                    let corrected = last.is_some() && high.saturating_sub(clock) > 10_000;
                    if corrected {
                        corrections += 1;
                        assert_eq!(time_of(uuid), clock);
                        high = clock;
                    } else {
                        high = high.max(clock);
                    }
                    if let Some(last) = last.filter(|_| !corrected) {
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
    // Both errors were met, many times, and so were corrected clocks.
    assert!(too_far > 1_000, "{too_far}");
    assert!(exhausted > 1_000, "{exhausted}");
    assert!(corrections > 1_000, "{corrections}");
}

/// The state step of proposal 5.3, written a second time, with the
/// rule for a corrected clock (finding S4 of the security review): the
/// state is the time and the counter of the last UUID and the largest
/// clock reading so far, or nothing.
type ModelState = Option<(u64, u16, u64)>;

fn model(state: &mut ModelState, now: u64, bytes: [u8; 10]) -> Result<u128, &'static str> {
    if now > LAST_MILLIS {
        return Err(codes::CLOCK_TOO_FAR);
    }
    let seed = (u16::from(bytes[0]) * 256 + u16::from(bytes[1])) % 0x800;
    let (time, counter, high) = match *state {
        None => (now, seed, now),
        Some((last, _, high)) if now > last => (now, seed, high.max(now)),
        // More than 10 seconds below the largest reading: start again.
        Some((_, _, high)) if high - now.min(high) > 10_000 => (now, seed, now),
        Some((last, counter, high)) if counter < 0xFFF => (last, counter + 1, high.max(now)),
        Some((last, _, _)) if last == LAST_MILLIS => return Err(codes::UUID_EXHAUSTED),
        Some((last, _, high)) => (last + 1, seed, high.max(now)),
    };
    *state = Some((time, counter, high));
    let (time, counter) = (time, counter);
    let mut rand_b = 0u128;
    for &byte in &bytes[2..] {
        rand_b = rand_b * 256 + u128::from(byte);
    }
    rand_b %= 1 << 62;
    Ok((u128::from(time) << 80)
        + (7u128 << 76)
        + (u128::from(counter) << 64)
        + (2u128 << 62)
        + rand_b)
}

#[test]
fn random_steps_agree_with_a_model_bit_for_bit() {
    // U49
    // Not in the catalogue (wave 2 review, missing test 3): random
    // walks of the clock from ordinary and from border states. Every
    // call gives exactly the 128 bits of the model, or its error, and
    // an error leaves the generator where it was.
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 0x49);
    let (mut ok, mut exhausted, mut too_far, mut rollovers) = (0u32, 0u32, 0u32, 0u32);
    let mut corrections = 0u32;
    let border_times = [0, 1, 2, LAST_MILLIS - 2, LAST_MILLIS - 1, LAST_MILLIS];
    let border_counters = [0u16, 1, 0x7FE, 0x7FF, 0x800, 0xFFD, 0xFFE, 0xFFF];
    for walk in 0..600u64 {
        let mut generator = UuidV7Generator::new();
        let mut state = None;
        let mut last: Option<Uuid> = None;
        // Two walks in three begin at a border state.
        if walk % 3 != 0 {
            let time = border_times[(walk % 6) as usize];
            let counter = border_counters[((walk / 6) % 8) as usize];
            let (at, uuid) = generator_at(time, counter);
            generator = at;
            state = Some((time, counter, time));
            last = Some(uuid);
        }
        let mut clock = match walk % 5 {
            0 => 0,
            1 => LAST_MILLIS - rng.below(3),
            2 => rng.below(1 << 48),
            _ => state.map_or(1_645_557_742_000, |(time, _, _)| time),
        };
        for step in 0..400 {
            clock = match rng.below(12) {
                0..=4 => clock,
                5 => clock.saturating_add(1),
                6 => clock.saturating_sub(1),
                // Half of the walks make small moves only (a step back of
                // more than 10 seconds starts the generator again, and a
                // walk that does that often never fills a last
                // millisecond).
                7 if walk % 2 == 1 => clock.saturating_sub(rng.below(100)),
                8 if walk % 2 == 1 => clock.max(LAST_MILLIS - rng.below(2)),
                9 if walk % 2 == 1 => clock.saturating_add(rng.below(10_000)).min(LAST_MILLIS + 1),
                7 => clock.saturating_sub(157_680_000_000),
                8 => *rng.pick(&[0, 1, LAST_MILLIS - 1, LAST_MILLIS, 1 << 48, u64::MAX]),
                9 => rng.below(1 << 48),
                _ => clock.saturating_add(rng.below(3)),
            };
            let mut bytes = [0u8; 10];
            rng.fill(&mut bytes);
            match rng.below(4) {
                0 => bytes[..2].copy_from_slice(&[0xFF, 0xFF]),
                1 => bytes[..2].copy_from_slice(&[0xF7, 0xFE]),
                2 => bytes[..2].copy_from_slice(&[0, 0]),
                _ => {}
            }
            let before = format!("{generator:?}");
            let counter_before = state.map(|(_, counter, _)| counter);
            let corrected = state.is_some_and(|(last, _, high)| {
                clock <= last && clock <= LAST_MILLIS && high - clock.min(high) > 10_000
            });
            let got = generator.next_from_parts(clock, bytes);
            let want = model(&mut state, clock, bytes);
            match (got, want) {
                (Ok(uuid), Ok(value)) => {
                    assert_eq!(uuid.to_u128(), value, "walk {walk} step {step}");
                    assert_v7(uuid);
                    if corrected {
                        corrections += 1;
                        assert_eq!(time_of(uuid), clock);
                    }
                    if let Some(last) = last.filter(|_| !corrected) {
                        assert!(uuid > last, "walk {walk} step {step}");
                        assert!(uuid.to_string() > last.to_string());
                        if counter_before == Some(0xFFF) && time_of(uuid) == time_of(last) + 1 {
                            rollovers += 1;
                        }
                    }
                    last = Some(uuid);
                    ok += 1;
                }
                (Err(error), Err(code)) => {
                    assert_eq!(error.code(), code, "walk {walk} step {step}");
                    assert_eq!(format!("{generator:?}"), before);
                    if code == codes::UUID_EXHAUSTED {
                        exhausted += 1;
                    } else {
                        too_far += 1;
                    }
                }
                (got, want) => panic!("walk {walk} step {step}: {got:?} against {want:?}"),
            }
        }
    }
    assert!(ok > 100_000, "{ok}");
    assert!(exhausted > 1_000, "{exhausted}");
    assert!(too_far > 1_000, "{too_far}");
    assert!(rollovers > 10, "{rollovers}");
    assert!(corrections > 1_000, "{corrections}");
}

#[test]
fn every_input_bit_has_one_place() {
    // U50
    // Not in the catalogue (wave 2 review, missing test 5): each of the
    // 80 random bits is flipped alone. No input bit reaches two output
    // bits, and no two input bits reach the same one.
    let base = [0x35, 0xA6, 0x5C, 0xC3, 0x3C, 0x0F, 0xF0, 0x69, 0x96, 0xAA];
    let make = |bytes: [u8; 10], new_millisecond: bool| {
        let mut generator = UuidV7Generator::new();
        generator.next_from_parts(1_000, [0x11; 10]).unwrap();
        let clock = if new_millisecond { 1_001 } else { 1_000 };
        generator.next_from_parts(clock, bytes).unwrap().to_u128()
    };
    for new_millisecond in [true, false] {
        let plain = make(base, new_millisecond);
        let mut seen = 0u128;
        for bit in 0..80 {
            let mut bytes = base;
            bytes[bit / 8] ^= 0x80 >> (bit % 8);
            let changed = make(bytes, new_millisecond) ^ plain;
            // Where the bit must land. The top two bits of the third
            // byte are dropped (the variant takes their place).
            let want: u128 = match bit {
                // The first five bits are not part of the 11-bit seed.
                0..=4 => 0,
                // The seed: used on a new millisecond only.
                5..=15 if new_millisecond => 1 << (64 + 15 - bit),
                5..=15 => 0,
                16 | 17 => 0,
                _ => 1 << (79 - bit),
            };
            assert_eq!(
                changed, want,
                "bit {bit}, new millisecond: {new_millisecond}"
            );
            assert_eq!(seen & changed, 0, "bit {bit} shares a place");
            seen |= changed;
        }
        // All of rand_b is reached, and on a new millisecond the low 11
        // bits of the counter; time, version and variant never are.
        let rand_b = (1u128 << 62) - 1;
        let seed = 0x7FFu128 << 64;
        assert_eq!(
            seen,
            if new_millisecond {
                rand_b | seed
            } else {
                rand_b
            }
        );
    }

    // The stateless form: 12 bits of the first two bytes and 62 of the
    // rest, each in its own place; every time bit in its own place.
    let plain = Uuid::v7_from_parts(0, base).unwrap().to_u128();
    let mut seen = 0u128;
    for bit in 0..80 {
        let mut bytes = base;
        bytes[bit / 8] ^= 0x80 >> (bit % 8);
        let changed = Uuid::v7_from_parts(0, bytes).unwrap().to_u128() ^ plain;
        let want: u128 = match bit {
            0..=3 | 16 | 17 => 0,
            4..=15 => 1 << (64 + 15 - bit),
            _ => 1 << (79 - bit),
        };
        assert_eq!(changed, want, "bit {bit}");
        seen |= changed;
    }
    assert_eq!(seen, ((1u128 << 62) - 1) | (0xFFFu128 << 64));
    for bit in 0..48 {
        let with_time = Uuid::v7_from_parts(1 << bit, base).unwrap().to_u128();
        assert_eq!(with_time ^ plain, 1u128 << (80 + bit));
    }

    // Versions 4 and 8 from bytes: six fixed bits, every other bit as
    // given.
    let mut rng = Rng::new(common::DEFAULT_SEED ^ 0x50);
    let fixed: u128 = (0xFu128 << 76) | (0x3u128 << 62);
    for _ in 0..20_000 {
        let value = rng.next_u128();
        let v4 = Uuid::v4_from_bytes(value.to_be_bytes()).to_u128();
        let v8 = Uuid::v8_from_bytes(value.to_be_bytes()).to_u128();
        assert_eq!(v4 & !fixed, value & !fixed);
        assert_eq!(v8 & !fixed, value & !fixed);
        assert_eq!(v4 & fixed, (0x4u128 << 76) | (0x2u128 << 62));
        assert_eq!(v8 & fixed, (0x8u128 << 76) | (0x2u128 << 62));
    }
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
