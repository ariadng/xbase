// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Random order and random choice.
//!
//! Both are built on the rejection sampling of `uniform.rs`, with one
//! buffer of random bits for the whole call. The buffer is wiped before
//! the call returns.

use super::uniform::{ByteSource, Draw, below_from, with_os};
use crate::error::Result;
use crate::util::{internal, u64_from_usize};

/// Puts the items into a random order (Fisher-Yates). Every order is
/// equally likely.
///
/// The order is as hard to guess as the random source is good: this is
/// fit for dealing cards for money. A slice of 0 or 1 items stays as it
/// is; the random source is still checked, so `Ok` means the same for
/// every length.
///
/// The work is one random number and one swap for each item. A slice of
/// items that take no memory (`[(); N]`) is returned at once, after the
/// check of the random source: such items cannot be told apart, and
/// their number is not bounded by any memory the caller holds.
///
/// # Errors
///
/// The errors of [`fill`](crate::random::fill). If the random source
/// fails part of the way, the slice is left as some rearrangement of its
/// items (nothing is lost, nothing is there twice) and the error is
/// returned.
///
/// # Examples
///
/// ```
/// use xbase::random;
///
/// let mut deck: Vec<u8> = (0..52).collect();
/// random::shuffle(&mut deck)?;
///
/// let mut sorted = deck.clone();
/// sorted.sort_unstable();
/// assert_eq!(sorted, (0..52).collect::<Vec<u8>>());
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn shuffle<T>(items: &mut [T]) -> Result<()> {
    with_os(|draw| shuffle_from(draw, items))
}

/// One item picked at random, each equally likely. `None` for an empty
/// slice.
///
/// The random source is checked for an empty slice too, so `Ok` means the
/// same for every length.
///
/// # Errors
///
/// The errors of [`fill`](crate::random::fill).
///
/// # Examples
///
/// ```
/// use xbase::random;
///
/// let colours = ["red", "green", "blue"];
/// let colour = random::choose(&colours)?;
/// assert!(colour.is_some_and(|c| colours.contains(c)));
///
/// let nothing: [u8; 0] = [];
/// assert_eq!(random::choose(&nothing)?, None);
/// # Ok::<(), xbase::Error>(())
/// ```
pub fn choose<T>(items: &[T]) -> Result<Option<&T>> {
    with_os(|draw| choose_from(draw, items))
}

/// [`shuffle`] with the random bits of `draw`.
///
/// The only change ever made to the slice is a swap of two items, so at
/// every point, and after every error, it holds the same items.
pub(crate) fn shuffle_from<S: ByteSource, T>(draw: &mut Draw<S>, items: &mut [T]) -> Result<()> {
    // Items that take no memory cannot be told apart, so every order of
    // them is the same slice. Without this, the loop below would run
    // once per item of a slice that can be `usize::MAX` items long and
    // costs its owner nothing (defect D1 of the edge-case audit).
    if items.len() < 2 || core::mem::size_of::<T>() == 0 {
        return draw.check_source();
    }
    // Items at `unplaced` and above have their final place.
    let mut unplaced = items.len();
    while unplaced > 1 {
        let pick = below_from(draw, u64_from_usize(unplaced))?;
        let last = unplaced.saturating_sub(1);
        let pick = match usize::try_from(pick) {
            Ok(pick) if pick <= last && last < items.len() => pick,
            _ => return Err(internal("a random index left its range")),
        };
        items.swap(pick, last);
        unplaced = last;
    }
    Ok(())
}

/// [`choose`] with the random bits of `draw`.
pub(crate) fn choose_from<'a, S: ByteSource, T>(
    draw: &mut Draw<S>,
    items: &'a [T],
) -> Result<Option<&'a T>> {
    if items.is_empty() {
        draw.check_source()?;
        return Ok(None);
    }
    let pick = below_from(draw, u64_from_usize(items.len()))?;
    let item = usize::try_from(pick).ok().and_then(|pick| items.get(pick));
    match item {
        Some(item) => Ok(Some(item)),
        None => Err(internal("a random index left its range")),
    }
}

#[cfg(test)]
mod tests {
    use super::super::uniform::run;
    use super::super::uniform::tests::{SplitMix, Values};
    use super::*;
    use std::collections::BTreeSet;

    fn draw_of(values: impl IntoIterator<Item = u64>) -> Draw<Values> {
        Draw::new(Values::new(values, 0))
    }

    #[test]
    fn nothing_and_one_item_stay() {
        // R11
        let mut draw = draw_of([]);
        let mut empty: [u8; 0] = [];
        shuffle_from(&mut draw, &mut empty).unwrap();
        let mut one = ["only"];
        shuffle_from(&mut draw, &mut one).unwrap();
        assert_eq!(one, ["only"]);
        assert_eq!(draw.source().fills, 0);

        shuffle::<u8>(&mut []).unwrap();
        let mut one = [7u8];
        shuffle(&mut one).unwrap();
        assert_eq!(one, [7]);

        // The source is still asked: a broken one is an error.
        let mut draw = Draw::new(Values::always(0).failing_from(0));
        assert!(shuffle_from(&mut draw, &mut empty).is_err());
        assert!(shuffle_from(&mut draw, &mut one).is_err());
        assert_eq!(one, [7]);
    }

    #[test]
    fn items_without_size_are_returned_at_once() {
        // R28. Defect D1 of the edge-case audit: one draw per item, for
        // a slice that may hold `usize::MAX` items and no memory.
        let mut draw = draw_of([]);
        let mut units = [(); 1_000];
        shuffle_from(&mut draw, &mut units).unwrap();
        assert_eq!(draw.source().fills, 0);
        struct Nothing;
        let mut many: Vec<Nothing> = (0..5).map(|_| Nothing).collect();
        shuffle_from(&mut draw, &mut many).unwrap();
        assert_eq!(draw.source().fills, 0);
        // The source is still asked.
        let mut draw = Draw::new(Values::always(0).failing_from(0));
        assert!(shuffle_from(&mut draw, &mut units).is_err());
        // `choose` needs one number, whatever the item is.
        let mut draw = draw_of([999]);
        assert!(choose_from(&mut draw, &units).unwrap().is_some());
    }

    #[test]
    fn the_steps_are_fisher_yates() {
        // From the last index down: the first number picks among 4, the
        // second among 3, the third among 2.
        let mut items = ['a', 'b', 'c', 'd'];
        shuffle_from(&mut draw_of([0, 0, 0]), &mut items).unwrap();
        assert_eq!(items, ['b', 'c', 'd', 'a']);

        // Picking the last index each time changes nothing.
        let mut items = ['a', 'b', 'c', 'd'];
        shuffle_from(&mut draw_of([3, 2, 1]), &mut items).unwrap();
        assert_eq!(items, ['a', 'b', 'c', 'd']);

        let mut items = ['a', 'b', 'c', 'd'];
        shuffle_from(&mut draw_of([1, 0, 1]), &mut items).unwrap();
        // swap(1, 3): a d c b; swap(0, 2): c d a b; swap(1, 1): the same.
        assert_eq!(items, ['c', 'd', 'a', 'b']);
    }

    #[test]
    fn every_order_of_four_comes_from_exactly_one_draw() {
        // The 4 * 3 * 2 possible draws give the 24 orders, each once. So
        // with uniform numbers every order is equally likely. No
        // statistics.
        let mut orders = BTreeSet::new();
        for first in 0..4 {
            for second in 0..3 {
                for third in 0..2 {
                    let mut items = [0u8, 1, 2, 3];
                    shuffle_from(&mut draw_of([first, second, third]), &mut items).unwrap();
                    orders.insert(items);
                }
            }
        }
        assert_eq!(orders.len(), 24);
    }

    #[test]
    fn two_items_come_in_both_orders() {
        // R11
        // 200 runs: the chance to see one order only is 2^-199.
        let mut orders = BTreeSet::new();
        for _ in 0..200 {
            let mut items = [1u8, 2];
            shuffle(&mut items).unwrap();
            orders.insert(items);
        }
        assert_eq!(orders.len(), 2);
    }

    #[test]
    fn fifty_two_items_stay_the_same_items() {
        // R11
        let sorted: Vec<u8> = (0..52).collect();
        for _ in 0..100 {
            let mut deck = sorted.clone();
            shuffle(&mut deck).unwrap();
            deck.sort_unstable();
            assert_eq!(deck, sorted);
        }
        let mut draw = Draw::new(SplitMix(52));
        let mut deck = sorted.clone();
        shuffle_from(&mut draw, &mut deck).unwrap();
        // With this generator the order did change.
        assert_ne!(deck, sorted);
        deck.sort_unstable();
        assert_eq!(deck, sorted);
    }

    #[test]
    fn a_source_that_fails_part_of_the_way_leaves_the_same_items() {
        // R12
        // 500 items need 499 numbers: 16 fills of the buffer. The source
        // breaks at each of them in turn.
        let sorted: Vec<u32> = (0..500).collect();
        for fail_at in 0..16 {
            let mut source = Values::new((0..10_000).map(|n| n * 7919), 0).failing_from(fail_at);
            source.dirty_failure = true;
            let mut draw = Draw::new(source);
            let mut items = sorted.clone();
            let error = run(&mut draw, |draw| shuffle_from(draw, &mut items)).unwrap_err();
            assert_eq!(error.code(), "xbase.random.read_failed");
            assert!(draw.is_wiped());
            if fail_at == 0 {
                assert_eq!(items, sorted, "nothing was read, nothing may move");
            } else {
                assert_ne!(items, sorted, "fill {fail_at}");
            }
            // Items that do not implement `Copy` are moved, not copied.
            items.sort_unstable();
            assert_eq!(items, sorted, "fill {fail_at}");
        }
        // With a source that does not break, the same shuffle works.
        let mut draw = Draw::new(Values::new((0..10_000).map(|n| n * 7919), 0));
        let mut items = sorted.clone();
        shuffle_from(&mut draw, &mut items).unwrap();
        assert!(draw.source().fills >= 16);
    }

    #[test]
    fn a_failed_shuffle_of_owned_items_loses_none() {
        // R12
        let sorted: Vec<String> = (0..300).map(|n| format!("{n:03}")).collect();
        let mut draw = Draw::new(SplitMixThatBreaks(SplitMix(3), 5));
        let mut items = sorted.clone();
        assert!(shuffle_from(&mut draw, &mut items).is_err());
        assert_ne!(items, sorted);
        items.sort_unstable();
        assert_eq!(items, sorted);
    }

    /// The test generator, good for some fills and then broken.
    struct SplitMixThatBreaks(SplitMix, usize);

    impl ByteSource for SplitMixThatBreaks {
        fn fill(&mut self, buf: &mut [u8]) -> Result<()> {
            if self.1 == 0 {
                return Err(super::super::uniform::tests::broken());
            }
            if !buf.is_empty() {
                self.1 -= 1;
            }
            self.0.fill(buf)
        }
    }

    #[test]
    fn choose_of_nothing_is_none() {
        // R13
        let nothing: [u8; 0] = [];
        assert_eq!(choose(&nothing).unwrap(), None);
        let mut draw = draw_of([]);
        assert_eq!(choose_from(&mut draw, &nothing).unwrap(), None);
        assert_eq!(draw.source().fills, 0);
        // The source is still asked.
        let mut draw = Draw::new(Values::always(0).failing_from(0));
        assert!(choose_from(&mut draw, &nothing).is_err());
    }

    #[test]
    fn choose_of_one_is_that_one() {
        // R13
        for _ in 0..20 {
            assert_eq!(choose(&["only"]).unwrap(), Some(&"only"));
        }
        let mut draw = draw_of([u64::MAX]);
        assert_eq!(choose_from(&mut draw, &[9u8]).unwrap(), Some(&9));
    }

    #[test]
    fn choose_of_three_sees_each() {
        // R13
        // 300 runs: the chance to miss one item is 3 * (2/3)^300, below
        // 2^-170.
        let items = ['a', 'b', 'c'];
        let mut seen = BTreeSet::new();
        for _ in 0..300 {
            seen.insert(*choose(&items).unwrap().unwrap());
        }
        assert_eq!(seen.len(), 3);

        // The number picks the index; 3 is rejected.
        let mut draw = draw_of([2, 3, 0, 1]);
        assert_eq!(choose_from(&mut draw, &items).unwrap(), Some(&'c'));
        assert_eq!(choose_from(&mut draw, &items).unwrap(), Some(&'a'));
        assert_eq!(choose_from(&mut draw, &items).unwrap(), Some(&'b'));
    }

    #[test]
    fn choose_gives_a_reference_into_the_slice() {
        let items = vec![String::from("a"), String::from("b")];
        let chosen = choose(&items).unwrap().unwrap();
        assert!(std::ptr::eq(chosen, &items[0]) || std::ptr::eq(chosen, &items[1]));
    }
}
