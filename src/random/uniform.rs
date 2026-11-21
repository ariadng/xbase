// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Uniform integers by bit-mask rejection sampling.
//!
//! To pick a number below `end`: take the smallest mask `2^k - 1` that
//! covers `end - 1`, take 64 random bits, keep the low `k` bits, and
//! accept the value when it is below `end`. Otherwise take 64 new bits.
//! Every accepted value is equally likely, and each try is accepted with
//! a chance above one half. There is no modulo, no multiplication and no
//! division anywhere.
//!
//! The random bits of one call sit in a [`Draw`]: a buffer of 256 bytes
//! on the stack, filled from the operating system when it runs out. It
//! is overwritten with zeros before the call returns, on every path. No
//! random byte lives longer than the call that asked for it.
//!
//! Every loop has a bound: one number takes at most 2 048 tries (64
//! fills of the buffer). The chance to need more is below 2^-2048; the
//! call then returns `xbase.internal`.

use super::os;
use crate::error::{Error, Result, codes};
use crate::limits::{RANDOM_DRAW_BUFFER_BYTES, RANDOM_MAX_REFILLS};
use crate::secret::Wipe;
use crate::util::internal;

/// Bytes taken from the buffer for one try.
const TRY_BYTES: usize = 8;

/// Tries for one number: as many as 64 fills of the buffer hold.
const MAX_TRIES: usize = RANDOM_MAX_REFILLS.saturating_mul(RANDOM_DRAW_BUFFER_BYTES / TRY_BYTES);

/// Where a [`Draw`] gets its bytes. The operating system is the only one
/// outside the tests.
pub(crate) trait ByteSource {
    /// Fills the whole buffer or fails. An empty buffer asks the source
    /// whether it is there at all.
    fn fill(&mut self, buf: &mut [u8]) -> Result<()>;
}

/// The random source of the operating system.
pub(crate) struct OsSource;

impl ByteSource for OsSource {
    fn fill(&mut self, buf: &mut [u8]) -> Result<()> {
        os::fill(buf)
    }
}

/// The random bits of one call.
pub(crate) struct Draw<S: ByteSource> {
    source: S,
    buf: [u8; RANDOM_DRAW_BUFFER_BYTES],
    /// Bytes of `buf` already handed out. Equal to the length when the
    /// buffer holds nothing (at the start, after a wipe).
    used: usize,
}

impl<S: ByteSource> Draw<S> {
    /// An empty buffer. Nothing is read until the first number is asked
    /// for.
    pub(crate) fn new(source: S) -> Draw<S> {
        Draw {
            source,
            buf: [0u8; RANDOM_DRAW_BUFFER_BYTES],
            used: RANDOM_DRAW_BUFFER_BYTES,
        }
    }

    /// Asks the source whether it is there, without taking a byte.
    pub(crate) fn check_source(&mut self) -> Result<()> {
        self.source.fill(&mut [])
    }

    /// The next 64 random bits.
    pub(crate) fn next_u64(&mut self) -> Result<u64> {
        if self.buf.len().saturating_sub(self.used) < TRY_BYTES {
            self.refill()?;
        }
        let end = self.used.saturating_add(TRY_BYTES);
        let bytes = self
            .buf
            .get(self.used..end)
            .and_then(|chunk| <[u8; TRY_BYTES]>::try_from(chunk).ok());
        let Some(bytes) = bytes else {
            self.wipe();
            return Err(internal("the draw buffer is shorter than one try"));
        };
        self.used = end;
        Ok(u64::from_le_bytes(bytes))
    }

    /// Fills the buffer from the source. On failure the buffer is wiped.
    fn refill(&mut self) -> Result<()> {
        self.used = self.buf.len();
        match self.source.fill(&mut self.buf) {
            Ok(()) => {
                self.used = 0;
                Ok(())
            }
            Err(error) => {
                self.wipe();
                Err(error)
            }
        }
    }

    /// Overwrites the buffer with zeros and marks it as holding nothing,
    /// so that the zeros can never be handed out as random bits.
    pub(crate) fn wipe(&mut self) {
        self.buf.wipe();
        self.used = self.buf.len();
    }
}

impl<S: ByteSource> Drop for Draw<S> {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// Runs `work` on the buffer and wipes the buffer after it, whatever the
/// result.
pub(crate) fn run<S: ByteSource, T>(
    draw: &mut Draw<S>,
    work: impl FnOnce(&mut Draw<S>) -> Result<T>,
) -> Result<T> {
    let result = work(draw);
    draw.wipe();
    result
}

/// Runs `work` with random bits from the operating system. The buffer is
/// wiped before this returns.
pub(crate) fn with_os<T>(work: impl FnOnce(&mut Draw<OsSource>) -> Result<T>) -> Result<T> {
    let mut draw = Draw::new(OsSource);
    run(&mut draw, work)
}

/// The error for a range with nothing in it.
fn empty_range(message: &'static str) -> Error {
    Error::invalid_argument(codes::RANDOM_EMPTY_RANGE, message)
}

/// A number in `[0, end)`, each equally likely.
pub(crate) fn below_from<S: ByteSource>(draw: &mut Draw<S>, end: u64) -> Result<u64> {
    let Some(largest) = end.checked_sub(1) else {
        return Err(empty_range("the range is empty: the end is 0"));
    };
    // All ones from the top bit of `largest` down. For `largest == 0`
    // the shift would be by 64 bits; the mask is then 0.
    let mask = u64::MAX.checked_shr(largest.leading_zeros()).unwrap_or(0);
    for _ in 0..MAX_TRIES {
        let value = draw.next_u64()? & mask;
        if value < end {
            return Ok(value);
        }
    }
    Err(internal("no random value was accepted in 2048 tries"))
}

/// A number in `[low, high]`, each equally likely.
pub(crate) fn between_from<S: ByteSource>(draw: &mut Draw<S>, low: u64, high: u64) -> Result<u64> {
    let Some(span) = high.checked_sub(low) else {
        return Err(empty_range("the range is empty: low is above high"));
    };
    let offset = match span.checked_add(1) {
        Some(count) => below_from(draw, count)?,
        // The whole `u64` range: every 64-bit value is a result.
        None => draw.next_u64()?,
    };
    low.checked_add(offset)
        .ok_or_else(|| internal("a random offset left its range"))
}

/// As [`between_from`], for signed numbers.
pub(crate) fn between_i64_from<S: ByteSource>(
    draw: &mut Draw<S>,
    low: i64,
    high: i64,
) -> Result<i64> {
    if low > high {
        return Err(empty_range("the range is empty: low is above high"));
    }
    // The distance from `low` to `high` as an unsigned number. With
    // wrapping subtraction this is right for every pair, the whole
    // `i64` range included.
    let span = unsigned(high.wrapping_sub(low));
    let offset = match span.checked_add(1) {
        Some(count) => below_from(draw, count)?,
        None => draw.next_u64()?,
    };
    Ok(low.wrapping_add(signed(offset)))
}

/// The same 64 bits as an unsigned number.
const fn unsigned(value: i64) -> u64 {
    u64::from_ne_bytes(value.to_ne_bytes())
}

/// The same 64 bits as a signed number.
const fn signed(value: u64) -> i64 {
    i64::from_ne_bytes(value.to_ne_bytes())
}

/// See [`crate::random::below`].
pub(crate) fn below(end: u64) -> Result<u64> {
    with_os(|draw| below_from(draw, end))
}

/// See [`crate::random::between`].
pub(crate) fn between(low: u64, high: u64) -> Result<u64> {
    with_os(|draw| between_from(draw, low, high))
}

/// See [`crate::random::between_i64`].
pub(crate) fn between_i64(low: i64, high: i64) -> Result<i64> {
    with_os(|draw| between_i64_from(draw, low, high))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::error::ErrorKind;
    use std::collections::VecDeque;

    /// A byte source for tests: it hands out the given 64-bit values in
    /// order, then `then` for ever. It can be told to fail.
    pub(crate) struct Values {
        pub(crate) values: VecDeque<u64>,
        pub(crate) then: u64,
        /// Fills that had bytes in them (the empty "are you there" fill
        /// is not counted).
        pub(crate) fills: usize,
        /// The fill with this number (from 0) and all later ones fail.
        pub(crate) fail_from: Option<usize>,
        /// When set, the failing fill first writes bytes into the buffer,
        /// as a real source that breaks half-way might.
        pub(crate) dirty_failure: bool,
    }

    impl Values {
        pub(crate) fn new(values: impl IntoIterator<Item = u64>, then: u64) -> Values {
            Values {
                values: values.into_iter().collect(),
                then,
                fills: 0,
                fail_from: None,
                dirty_failure: false,
            }
        }

        pub(crate) fn always(value: u64) -> Values {
            Values::new([], value)
        }

        pub(crate) fn failing_from(mut self, fill: usize) -> Values {
            self.fail_from = Some(fill);
            self
        }
    }

    impl ByteSource for Values {
        fn fill(&mut self, buf: &mut [u8]) -> Result<()> {
            let failing = self.fail_from.is_some_and(|from| self.fills >= from);
            if buf.is_empty() {
                return if failing { Err(broken()) } else { Ok(()) };
            }
            self.fills += 1;
            if failing {
                if self.dirty_failure {
                    buf.fill(0xEE);
                }
                return Err(broken());
            }
            assert_eq!(buf.len() % 8, 0);
            for chunk in buf.chunks_mut(8) {
                let value = self.values.pop_front().unwrap_or(self.then);
                chunk.copy_from_slice(&value.to_le_bytes());
            }
            Ok(())
        }
    }

    pub(crate) fn broken() -> Error {
        Error::new(
            ErrorKind::Unavailable,
            codes::RANDOM_READ_FAILED,
            "the test source broke",
        )
    }

    /// SplitMix64 as a byte source: the test generator of the plan. Test
    /// code only.
    pub(crate) struct SplitMix(pub(crate) u64);

    impl SplitMix {
        pub(crate) fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }
    }

    impl ByteSource for SplitMix {
        fn fill(&mut self, buf: &mut [u8]) -> Result<()> {
            for chunk in buf.chunks_mut(8) {
                let bytes = self.next().to_le_bytes();
                chunk.copy_from_slice(&bytes[..chunk.len()]);
            }
            Ok(())
        }
    }

    impl<S: ByteSource> Draw<S> {
        /// True when the buffer is all zero and marked as holding nothing.
        pub(crate) fn is_wiped(&self) -> bool {
            self.buf == [0u8; RANDOM_DRAW_BUFFER_BYTES] && self.used == RANDOM_DRAW_BUFFER_BYTES
        }

        pub(crate) fn source(&self) -> &S {
            &self.source
        }
    }

    fn draw_of(values: impl IntoIterator<Item = u64>) -> Draw<Values> {
        Draw::new(Values::new(values, u64::MAX))
    }

    fn mask_bits(end: u64) -> u32 {
        64 - (end - 1).leading_zeros()
    }

    #[test]
    fn the_caps_fit_together() {
        assert_eq!(MAX_TRIES, 2_048);
        assert_eq!(RANDOM_DRAW_BUFFER_BYTES % TRY_BYTES, 0);
        assert_eq!(RANDOM_DRAW_BUFFER_BYTES, 256);
    }

    #[test]
    fn three_is_rejected_for_end_three() {
        // R9
        let mut draw = draw_of([3, 3, 2, 3, 0, 1, 3]);
        assert_eq!(below_from(&mut draw, 3).unwrap(), 2);
        assert_eq!(below_from(&mut draw, 3).unwrap(), 0);
        assert_eq!(below_from(&mut draw, 3).unwrap(), 1);
        // Six values were used, all from one fill.
        assert_eq!(draw.used, 6 * 8);
        assert_eq!(draw.source.fills, 1);

        // Only the low two bits count: 4 is 0, 7 is 3 (rejected), 6 is 2.
        let mut draw = draw_of([4, 7, 6, u64::MAX, u64::MAX - 3]);
        assert_eq!(below_from(&mut draw, 3).unwrap(), 0);
        assert_eq!(below_from(&mut draw, 3).unwrap(), 2);
        assert_eq!(below_from(&mut draw, 3).unwrap(), 0);
    }

    #[test]
    fn the_accept_rule_is_exactly_uniform_up_to_2000() {
        // R9
        // For each `end`, every value of the masked width is fed once,
        // each with other bits above the mask. Each result must come out
        // exactly once: the values below `end` are accepted as they are,
        // all others are rejected. No statistics.
        let mut noise = SplitMix(1);
        for end in 1..=2_000u64 {
            let bits = mask_bits(end);
            let width = 1u64 << bits;
            for descending in [false, true] {
                let order: Vec<u64> = if descending {
                    (0..width).rev().collect()
                } else {
                    (0..width).collect()
                };
                let fed = order.iter().map(|&value| {
                    let above = noise.next().checked_shl(bits).unwrap_or(0);
                    above | value
                });
                // After the fed values: one that is always rejected, or
                // for a power of two (nothing is rejected) a fixed one.
                let mut draw = Draw::new(Values::new(fed.collect::<Vec<_>>(), width - 1));
                let mut counts = vec![0u32; usize::try_from(end).unwrap()];
                let mut results = Vec::new();
                for _ in 0..end {
                    let value = below_from(&mut draw, end).unwrap();
                    assert!(value < end);
                    counts[usize::try_from(value).unwrap()] += 1;
                    results.push(value);
                }
                assert!(counts.iter().all(|&count| count == 1), "end {end}");
                // The accepted values come out in the order they went in.
                let expected: Vec<u64> = order.iter().copied().filter(|&v| v < end).collect();
                assert_eq!(results, expected, "end {end}");
            }
        }
    }

    #[test]
    fn the_mask_is_the_smallest_that_covers_the_range() {
        // With all bits set the masked value is the mask itself, which
        // is `end - 1` for a power of two (accepted) and at least `end`
        // for every other `end` (rejected; the next value, 0, is taken).
        for (end, accepted) in [
            (1u64, true),
            (2, true),
            (3, false),
            (4, true),
            (5, false),
            (1 << 63, true),
            ((1 << 63) + 1, false),
            (u64::MAX, false),
        ] {
            let mut draw = Draw::new(Values::new([u64::MAX], 0));
            let value = below_from(&mut draw, end).unwrap();
            if accepted {
                assert_eq!(value, end - 1, "end {end}");
            } else {
                assert_eq!(value, 0, "end {end}");
            }
        }
        // A value just below the end is accepted, the end itself is not.
        for end in [3u64, 1000, (1 << 63) + 1, u64::MAX] {
            let mut draw = Draw::new(Values::new([end, end - 1], 0));
            assert_eq!(below_from(&mut draw, end).unwrap(), end - 1);
        }
    }

    #[test]
    fn below_one_is_zero_and_still_reads() {
        // R6
        let mut draw = Draw::new(Values::always(u64::MAX));
        assert_eq!(below_from(&mut draw, 1).unwrap(), 0);
        assert_eq!(draw.source.fills, 1);
        // So a broken source is an error here too.
        let mut draw = Draw::new(Values::always(0).failing_from(0));
        assert!(below_from(&mut draw, 1).is_err());
    }

    #[test]
    fn below_zero_is_an_empty_range_and_reads_nothing() {
        // R6
        let mut draw = Draw::new(Values::always(0));
        let error = below_from(&mut draw, 0).unwrap_err();
        assert_eq!(error.code(), "xbase.random.empty_range");
        assert_eq!(error.kind(), ErrorKind::InvalidArgument);
        assert_eq!(draw.source.fills, 0);
    }

    #[test]
    fn the_rejection_loop_has_an_end() {
        // R10
        // A source that gives 3 for ever, for `end` 3: 2 048 tries, which
        // are 64 fills of the buffer, then an error.
        let mut draw = Draw::new(Values::always(3));
        let error = run(&mut draw, |draw| below_from(draw, 3)).unwrap_err();
        assert_eq!(error.code(), "xbase.internal");
        assert_eq!(error.kind(), ErrorKind::Internal);
        assert_eq!(draw.source.fills, RANDOM_MAX_REFILLS);
        assert_eq!(draw.source.fills, 64);
        assert_eq!(draw.buf, [0u8; RANDOM_DRAW_BUFFER_BYTES]);

        // Accepted on the very last try: fine.
        let mut values = vec![3u64; 2_047];
        values.push(1);
        let mut draw = Draw::new(Values::new(values, 3));
        assert_eq!(below_from(&mut draw, 3).unwrap(), 1);
        assert_eq!(draw.source.fills, 64);

        // The same bound for the largest `end`.
        let mut draw = Draw::new(Values::always(u64::MAX));
        let error = below_from(&mut draw, u64::MAX).unwrap_err();
        assert_eq!(error.code(), "xbase.internal");
        assert_eq!(draw.source.fills, 64);
    }

    #[test]
    fn between_with_fixed_bits() {
        // R7
        let mut draw = draw_of([u64::MAX, 0, 12345]);
        assert_eq!(between_from(&mut draw, 5, 5).unwrap(), 5);
        assert_eq!(between_from(&mut draw, 5, 5).unwrap(), 5);
        // The whole range gives the 64 bits as they are.
        let mut draw = draw_of([0, u64::MAX, 0x0123_4567_89AB_CDEF]);
        assert_eq!(between_from(&mut draw, 0, u64::MAX).unwrap(), 0);
        assert_eq!(between_from(&mut draw, 0, u64::MAX).unwrap(), u64::MAX);
        assert_eq!(
            between_from(&mut draw, 0, u64::MAX).unwrap(),
            0x0123_4567_89AB_CDEF
        );
        // The top of the range: no overflow.
        let mut draw = draw_of([0, 1, 2, 3]);
        assert_eq!(
            between_from(&mut draw, u64::MAX - 1, u64::MAX).unwrap(),
            u64::MAX - 1
        );
        assert_eq!(
            between_from(&mut draw, u64::MAX - 1, u64::MAX).unwrap(),
            u64::MAX
        );
        assert_eq!(
            between_from(&mut draw, u64::MAX - 1, u64::MAX).unwrap(),
            u64::MAX - 1
        );
        // One short of the whole range: the value `u64::MAX` is rejected.
        let mut draw = draw_of([u64::MAX, 7]);
        assert_eq!(between_from(&mut draw, 1, u64::MAX).unwrap(), 8);
        let mut draw = draw_of([u64::MAX, u64::MAX - 1]);
        assert_eq!(
            between_from(&mut draw, 0, u64::MAX - 1).unwrap(),
            u64::MAX - 1
        );
        // Dice.
        let mut draw = draw_of([0, 5, 6, 7, 3]);
        assert_eq!(between_from(&mut draw, 1, 6).unwrap(), 1);
        assert_eq!(between_from(&mut draw, 1, 6).unwrap(), 6);
        assert_eq!(between_from(&mut draw, 1, 6).unwrap(), 4);

        let mut draw = draw_of([]);
        let error = between_from(&mut draw, 7, 3).unwrap_err();
        assert_eq!(error.code(), "xbase.random.empty_range");
        assert_eq!(draw.source.fills, 0);
    }

    #[test]
    fn between_i64_with_fixed_bits() {
        // R8
        let mut draw = draw_of([0, 1, 2, 3, 2]);
        assert_eq!(between_i64_from(&mut draw, -1, 1).unwrap(), -1);
        assert_eq!(between_i64_from(&mut draw, -1, 1).unwrap(), 0);
        assert_eq!(between_i64_from(&mut draw, -1, 1).unwrap(), 1);
        assert_eq!(between_i64_from(&mut draw, -1, 1).unwrap(), 1);
        // The whole range: the 64 bits, counted up from `i64::MIN`.
        let mut draw = draw_of([0, u64::MAX, 1 << 63, (1 << 63) - 1]);
        let (low, high) = (i64::MIN, i64::MAX);
        assert_eq!(between_i64_from(&mut draw, low, high).unwrap(), i64::MIN);
        assert_eq!(between_i64_from(&mut draw, low, high).unwrap(), i64::MAX);
        assert_eq!(between_i64_from(&mut draw, low, high).unwrap(), 0);
        assert_eq!(between_i64_from(&mut draw, low, high).unwrap(), -1);
        // The ends.
        let mut draw = draw_of([u64::MAX, 0, 1, u64::MAX]);
        assert_eq!(between_i64_from(&mut draw, low, low).unwrap(), i64::MIN);
        assert_eq!(between_i64_from(&mut draw, high, high).unwrap(), i64::MAX);
        assert_eq!(between_i64_from(&mut draw, high - 1, high).unwrap(), high);
        // A span of more than half the range.
        let mut draw = draw_of([u64::MAX - 1, 0]);
        assert_eq!(
            between_i64_from(&mut draw, low, high - 1).unwrap(),
            high - 1
        );
        assert_eq!(between_i64_from(&mut draw, low + 1, high).unwrap(), low + 1);

        let mut draw = draw_of([]);
        let error = between_i64_from(&mut draw, 1, -1).unwrap_err();
        assert_eq!(error.code(), "xbase.random.empty_range");
        assert_eq!(draw.source.fills, 0);
        assert_eq!(unsigned(-1), u64::MAX);
        assert_eq!(signed(u64::MAX), -1);
        assert_eq!(signed(unsigned(i64::MIN)), i64::MIN);
    }

    /// Feeds every value of the masked width of a span of `count`
    /// values once, each with other bits above the mask, and gives back
    /// what `draw_one` made of them: `count` results.
    fn feed_every_masked_value(
        count: u64,
        mut draw_one: impl FnMut(&mut Draw<Values>) -> u64,
    ) -> Vec<u64> {
        let bits = mask_bits(count);
        let width = 1u64 << bits;
        let mut noise = SplitMix(count);
        let fed: Vec<u64> = (0..width)
            .map(|value| noise.next().checked_shl(bits).unwrap_or(0) | value)
            .collect();
        // After the fed values: one that is always rejected, or for a
        // power of two (nothing is rejected) a fixed one.
        let mut draw = Draw::new(Values::new(fed, width - 1));
        (0..count).map(|_| draw_one(&mut draw)).collect()
    }

    #[test]
    fn ranges_at_the_ends_of_the_type_are_exactly_uniform() {
        // R7, R8, R9
        // Spans that touch `u64::MAX`, `i64::MIN` and `i64::MAX`: with
        // every masked value fed once, each value of the range comes out
        // exactly once, in rising order, and nothing overflows.
        let top = u64::MAX;
        let half = 1u64 << 63;
        for (low, high) in [
            (0, 0),
            (5, 5),
            (top, top),
            (top - 1, top),
            (top - 2, top),
            (top - 6, top),
            (top - 255, top),
            (top - 256, top),
            (0, 6),
            (1, 6),
            (half, half + 4),
            (half - 3, half + 3),
        ] {
            let count = high - low + 1;
            let results =
                feed_every_masked_value(count, |draw| between_from(draw, low, high).unwrap());
            let expected: Vec<u64> = (0..count).map(|step| low + step).collect();
            assert_eq!(results, expected, "{low}..={high}");
        }
        let (min, max) = (i64::MIN, i64::MAX);
        for (low, high) in [
            (min, min),
            (max, max),
            (min, min + 4),
            (min, min + 256),
            (max - 4, max),
            (max - 256, max),
            (-3, 3),
            (-1, 1),
            (-1, 0),
            (0, 0),
        ] {
            let count = high.abs_diff(low) + 1;
            let results = feed_every_masked_value(count, |draw| {
                let value = between_i64_from(draw, low, high).unwrap();
                assert!(low <= value && value <= high, "{low}..={high}: {value}");
                value.abs_diff(low)
            });
            let expected: Vec<u64> = (0..count).collect();
            assert_eq!(results, expected, "{low}..={high}");
        }
        // The whole range of each type passes the 64 bits through, one
        // to one.
        let mut draw = draw_of([0, 1, top, half, half - 1]);
        for expected in [0, 1, top, half, half - 1] {
            assert_eq!(between_from(&mut draw, 0, top).unwrap(), expected);
        }
        let mut draw = draw_of([0, 1, top, half, half - 1]);
        for expected in [min, min + 1, max, 0, -1] {
            assert_eq!(between_i64_from(&mut draw, min, max).unwrap(), expected);
        }
        // One short of the whole range: only the top value is rejected.
        let mut draw = draw_of([top, top - 1, top, 0]);
        assert_eq!(below_from(&mut draw, top).unwrap(), top - 1);
        assert_eq!(below_from(&mut draw, top).unwrap(), 0);
    }

    #[test]
    fn results_are_always_in_range() {
        // Property 8 of the test plan: the test generator as the source.
        let mut pick = SplitMix(0x5EED_2026_1100_0001);
        let mut draw = Draw::new(SplitMix(42));
        for case in 0..10_000u32 {
            // Ends of every size: a random number cut to a random width.
            let end = (pick.next() >> (pick.next() % 64)).max(1);
            assert!(below_from(&mut draw, end).unwrap() < end, "case {case}");

            let (a, b) = (pick.next() >> (pick.next() % 64), pick.next());
            let (low, high) = (a.min(b), a.max(b));
            let value = between_from(&mut draw, low, high).unwrap();
            assert!(low <= value && value <= high, "case {case}");

            let (a, b) = (
                signed(pick.next()),
                signed(pick.next()) >> (pick.next() % 64),
            );
            let (low, high) = (a.min(b), a.max(b));
            let value = between_i64_from(&mut draw, low, high).unwrap();
            assert!(low <= value && value <= high, "case {case}");
        }
    }

    #[test]
    fn small_ranges_see_every_value() {
        // With a generator that is good enough, every value of a small
        // range turns up, and none outside it. This would catch a mask
        // that is one bit too small.
        let mut draw = Draw::new(SplitMix(7));
        for end in 1..=64u64 {
            let mut seen = vec![false; usize::try_from(end).unwrap()];
            for _ in 0..(end * 64) {
                seen[usize::try_from(below_from(&mut draw, end).unwrap()).unwrap()] = true;
            }
            assert!(seen.iter().all(|&s| s), "end {end}");
        }
    }

    #[test]
    fn the_buffer_is_refilled_when_it_runs_out() {
        let mut draw = Draw::new(Values::new(0..100, u64::MAX));
        for expected in 0..100u64 {
            assert_eq!(draw.next_u64().unwrap(), expected);
        }
        assert_eq!(draw.source.fills, 4);
        assert_eq!(draw.used, 4 * 8);
    }

    #[test]
    fn nothing_is_read_before_the_first_number() {
        let mut draw = Draw::new(Values::always(1));
        assert_eq!(draw.source.fills, 0);
        draw.check_source().unwrap();
        assert_eq!(draw.source.fills, 0);
        assert_eq!(draw.used, RANDOM_DRAW_BUFFER_BYTES);
    }

    #[test]
    fn the_buffer_is_wiped_after_the_work() {
        let mut draw = Draw::new(Values::always(0x1111_2222_3333_4444));
        let value = run(&mut draw, |draw| below_from(draw, 1 << 40)).unwrap();
        assert_eq!(value, 0x22_3333_4444);
        assert_eq!(draw.buf, [0u8; RANDOM_DRAW_BUFFER_BYTES]);
        assert_eq!(draw.used, RANDOM_DRAW_BUFFER_BYTES);
        // The zeros are never handed out: the next number is read anew.
        assert_eq!(draw.next_u64().unwrap(), 0x1111_2222_3333_4444);
        assert_eq!(draw.source.fills, 2);
    }

    #[test]
    fn the_buffer_is_wiped_on_every_error() {
        // An argument error after some numbers were drawn.
        let mut draw = Draw::new(Values::always(5));
        let error = run(&mut draw, |draw| {
            draw.next_u64()?;
            below_from(draw, 0)
        })
        .unwrap_err();
        assert_eq!(error.code(), "xbase.random.empty_range");
        assert_eq!(draw.buf, [0u8; RANDOM_DRAW_BUFFER_BYTES]);
        assert_eq!(draw.used, RANDOM_DRAW_BUFFER_BYTES);

        // A source that breaks on the second fill, and leaves bytes in
        // the buffer when it does. No `run` here: the failed fill itself
        // wipes.
        let mut source = Values::always(5).failing_from(1);
        source.dirty_failure = true;
        let mut draw = Draw::new(source);
        for _ in 0..32 {
            draw.next_u64().unwrap();
        }
        let error = draw.next_u64().unwrap_err();
        assert_eq!(error.code(), "xbase.random.read_failed");
        assert_eq!(draw.buf, [0u8; RANDOM_DRAW_BUFFER_BYTES]);
        assert_eq!(draw.used, RANDOM_DRAW_BUFFER_BYTES);
        // And it stays an error; the zeros are not handed out.
        assert!(draw.next_u64().is_err());
        assert!(below_from(&mut draw, 10).is_err());
        assert!(between_from(&mut draw, 0, u64::MAX).is_err());

        // A source that is broken from the start.
        let mut draw = Draw::new(Values::always(5).failing_from(0));
        assert!(draw.check_source().is_err());
        assert!(run(&mut draw, |draw| between_i64_from(draw, -5, 5)).is_err());
        assert_eq!(draw.buf, [0u8; RANDOM_DRAW_BUFFER_BYTES]);
    }

    #[test]
    fn the_real_source_gives_numbers_in_range() {
        // R6, R7, R8
        for end in [1, 2, 3, 1 << 63, (1 << 63) + 1, u64::MAX] {
            assert!(below(end).unwrap() < end);
        }
        assert_eq!(between(5, 5).unwrap(), 5);
        between(0, u64::MAX).unwrap();
        assert!(between(u64::MAX - 1, u64::MAX).unwrap() >= u64::MAX - 1);
        between_i64(i64::MIN, i64::MAX).unwrap();
        assert!((-1..=1).contains(&between_i64(-1, 1).unwrap()));
        assert_eq!(between_i64(i64::MIN, i64::MIN).unwrap(), i64::MIN);
        assert!(below(0).is_err());
        assert!(between(7, 3).is_err());
        assert!(between_i64(1, -1).is_err());
    }
}
