// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Statistics on the random source that cannot fail by chance: section
//! 8.5 of the proposal.
//!
//! These tests look for a *broken* source or a broken sampler (a stuck
//! bit, a missing value, a clear bias), not for a good one. Every bound
//! is so wide that a false failure on a working source has a chance
//! below 2^-64; most are below 2^-100. Each test states its bound.
//!
//! The bounds are proven, not estimated. For a count `X` of `n` tries
//! that each hit with chance `p`, with mean `m = n * p` and variance
//! `v = n * p * (1 - p)`:
//!
//! - Bernstein: the chance that `X` is `t` or more above `m`, and the
//!   chance that it is `t` or more below, are each at most
//!   `exp(-t^2 / (2 * (v + t / 3)))`.
//! - Hoeffding: the chance that `X` is `t` or more away from `m` is at
//!   most `2 * exp(-2 * t^2 / n)`.
//!
//! A test of several counts adds up the chances of all of them.
//!
//! That `below` is exactly uniform is not shown here. It is proven
//! without any chance by the unit tests in `src/random/uniform.rs`, which
//! feed every possible value through the accept rule.
#![cfg(unix)]

use std::collections::BTreeMap;
use xbase::random;

const MIB: usize = 1024 * 1024;

#[test]
fn draws_are_not_equal_not_zero_not_one_value() {
    // Two draws of 32 bytes are equal with a chance of 2^-256.
    let a = random::bytes(32).unwrap();
    let b = random::bytes(32).unwrap();
    assert_ne!(a, b);
    // 64 bytes are all zero with a chance of 2^-512, and all the same
    // value with a chance of 2^-504.
    let c: [u8; 64] = random::array().unwrap();
    assert!(c.iter().any(|&byte| byte != 0));
    assert!(c.iter().any(|&byte| byte != c[0]));
}

#[test]
fn every_byte_value_comes_about_equally_often() {
    // 1 MiB: each of the 256 values is expected 4 096 times, with
    // variance 4 080. The bounds are 3 000 and 5 200, so t is 1 096 or
    // more. Bernstein: exp(-1096^2 / (2 * (4080 + 366))) = exp(-135),
    // below 2^-194. For 256 values and two sides: below 2^-185.
    let bytes = random::bytes(MIB).unwrap();
    let mut counts = [0u32; 256];
    for &byte in &bytes {
        counts[usize::from(byte)] += 1;
    }
    for (value, &count) in counts.iter().enumerate() {
        assert!(
            (3_000..=5_200).contains(&count),
            "the byte value {value} came {count} times in 1 MiB"
        );
    }
}

#[test]
fn half_of_the_bits_are_set() {
    // 1 MiB is 8 388 608 bits; 4 194 304 are expected to be set. The
    // bound is 0.5% of that, t = 20 971. Hoeffding:
    // 2 * exp(-2 * 20971^2 / 8388608) = 2 * exp(-104.8), below 2^-150.
    let bytes = random::bytes(MIB).unwrap();
    let ones: u64 = bytes.iter().map(|byte| u64::from(byte.count_ones())).sum();
    let half = 4 * MIB as u64;
    let allowed = half / 200;
    assert!(
        ones.abs_diff(half) <= allowed,
        "{ones} of {} bits are set",
        2 * half
    );
}

#[test]
fn every_bit_of_a_u64_is_set_about_half_the_time() {
    // 10 000 draws: each bit position is expected to be set 5 000 times.
    // The bounds are 4 000 and 6 000, t = 1 000. Hoeffding:
    // 2 * exp(-2 * 1000^2 / 10000) = 2 * exp(-200), below 2^-287. For 64
    // positions: below 2^-281.
    let mut counts = [0u32; 64];
    for _ in 0..10_000 {
        let value = random::u64().unwrap();
        for (bit, count) in counts.iter_mut().enumerate() {
            *count += u32::from(value >> bit & 1 == 1);
        }
    }
    for (bit, &count) in counts.iter().enumerate() {
        assert!(
            (4_000..=6_000).contains(&count),
            "bit {bit} was set {count} times in 10 000"
        );
    }
}

#[test]
fn a_dice_is_fair_enough() {
    // `below(6)` 60 000 times: each face is expected 10 000 times, with
    // variance 8 333. The bounds are 9 000 and 11 000, t = 1 000.
    // Bernstein: exp(-1000^2 / (2 * (8333 + 334))) = exp(-57.6), below
    // 2^-83. For 6 faces and two sides: below 2^-79.
    let mut counts = [0u32; 6];
    for _ in 0..60_000 {
        let face = random::below(6).unwrap();
        counts[usize::try_from(face).unwrap()] += 1;
    }
    for (face, &count) in counts.iter().enumerate() {
        assert!(
            (9_000..=11_000).contains(&count),
            "face {face} came {count} times in 60 000"
        );
    }
}

#[test]
fn between_is_fair_enough_at_both_ends() {
    // `between(1, 3)` 30 000 times: each value is expected 10 000 times,
    // with variance 6 667. The bounds are 9 000 and 11 000, t = 1 000.
    // Bernstein: exp(-1000^2 / (2 * (6667 + 334))) = exp(-71.4), below
    // 2^-103. For 3 values and two sides: below 2^-100.
    let mut counts = [0u32; 3];
    for _ in 0..30_000 {
        let value = random::between(1, 3).unwrap();
        counts[usize::try_from(value - 1).unwrap()] += 1;
    }
    for (index, &count) in counts.iter().enumerate() {
        assert!(
            (9_000..=11_000).contains(&count),
            "the value {} came {count} times in 30 000",
            index + 1
        );
    }
}

#[test]
fn every_order_of_four_items_comes_about_equally_often() {
    // `shuffle` of 4 items 24 000 times: each of the 24 orders is
    // expected 1 000 times, with variance 958.
    //
    // The proposal gives the bounds 700 and 1 300 (t = 300). The proven
    // chance of a false failure is then only about 2^-56 (Bernstein:
    // exp(-300^2 / (2 * (958 + 100))) = exp(-42.5) = 2^-61.3, times 48),
    // which is not below 2^-64. So the bounds here are 600 and 1 400,
    // t = 400: exp(-400^2 / (2 * (958 + 134))) = exp(-73.2), below
    // 2^-105. For 24 orders and two sides: below 2^-100.
    //
    // A broken shuffle is still found: one that never moves the last
    // item, say, gives 18 orders a count of 0.
    let mut counts: BTreeMap<[u8; 4], u32> = BTreeMap::new();
    for _ in 0..24_000 {
        let mut items = [0u8, 1, 2, 3];
        random::shuffle(&mut items).unwrap();
        *counts.entry(items).or_insert(0) += 1;
    }
    assert_eq!(counts.len(), 24, "not every order came");
    for (order, &count) in &counts {
        assert!(
            (600..=1_400).contains(&count),
            "the order {order:?} came {count} times in 24 000"
        );
    }
}

#[test]
fn choose_is_fair_enough() {
    // `choose` from 3 items 30 000 times: as `between(1, 3)` above, a
    // false failure has a chance below 2^-100.
    let items = ['a', 'b', 'c'];
    let mut counts: BTreeMap<char, u32> = BTreeMap::new();
    for _ in 0..30_000 {
        let item = *random::choose(&items).unwrap().unwrap();
        *counts.entry(item).or_insert(0) += 1;
    }
    assert_eq!(counts.len(), 3);
    for (item, &count) in &counts {
        assert!(
            (9_000..=11_000).contains(&count),
            "the item {item} came {count} times in 30 000"
        );
    }
}

#[test]
fn bool_and_f64_are_balanced() {
    // 10 000 draws each: `true`, and a value below one half, are each
    // expected 5 000 times. The bounds are 4 000 and 6 000, t = 1 000.
    // Hoeffding: 2 * exp(-2 * 1000^2 / 10000) = 2 * exp(-200), below
    // 2^-287 each.
    let mut heads = 0u32;
    let mut low = 0u32;
    for _ in 0..10_000 {
        heads += u32::from(random::bool().unwrap());
        low += u32::from(random::f64().unwrap() < 0.5);
    }
    assert!((4_000..=6_000).contains(&heads), "{heads} of 10 000");
    assert!((4_000..=6_000).contains(&low), "{low} of 10 000");
}

#[test]
fn f64_reaches_every_tenth() {
    // 10 000 draws into 10 equal parts of [0, 1): each part is expected
    // 1 000 times, with variance 900. The bounds are 600 and 1 400,
    // t = 400. Bernstein: exp(-400^2 / (2 * (900 + 134))) = exp(-77.3),
    // below 2^-111. For 10 parts and two sides: below 2^-106.
    let mut counts = [0u32; 10];
    for _ in 0..10_000 {
        let x = random::f64().unwrap();
        let part = (0..10usize)
            .find(|&part| x < (part as f64 + 1.0) / 10.0)
            .unwrap();
        counts[part] += 1;
    }
    for (part, &count) in counts.iter().enumerate() {
        assert!(
            (600..=1_400).contains(&count),
            "part {part} of [0, 1) came {count} times in 10 000"
        );
    }
}
