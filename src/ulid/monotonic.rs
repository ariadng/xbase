// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The monotonic ULID generator and its one shared state.
//!
//! Not implemented yet (package U2).
#![allow(dead_code, unused_variables)] // SKELETON: remove when the file is written

use super::Ulid;
use crate::error::Result;
use crate::util::stub;

impl Ulid {
    /// A new ULID that is above every one this function gave before in
    /// this program, across all threads.
    ///
    /// Inside one millisecond the next ID is the last one plus 1, as the
    /// ULID spec says. So the next ID can be guessed from the last; use
    /// [`Ulid::new`] when that matters.
    pub fn monotonic() -> Result<Ulid> {
        stub()
    }
}

/// A monotonic ULID generator as a value: the same rules as
/// [`Ulid::monotonic`], with its own state. Use it with your own clock
/// and random values through
/// [`next_from_parts`](UlidGenerator::next_from_parts).
#[derive(Debug)]
pub struct UlidGenerator {
    last_millis: u64,
    last_random: u128,
    started: bool,
}

impl UlidGenerator {
    /// A generator that has made no ULID yet.
    pub const fn new() -> UlidGenerator {
        UlidGenerator {
            last_millis: 0,
            last_random: 0,
            started: false,
        }
    }

    /// The next ULID, from the system clock and the random source of the
    /// operating system. Each one is above the one before.
    // The name is fixed by the plan. This is not an iterator: it can fail,
    // and it never ends.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Ulid> {
        stub()
    }

    /// The next ULID, from a time and a random value the caller gives.
    /// Each one is above the one before, also when the time goes back.
    /// An error when the 80 random bits are full.
    pub fn next_from_parts(&mut self, unix_millis: u64, random: u128) -> Result<Ulid> {
        stub()
    }
}

/// The same as [`UlidGenerator::new`].
impl Default for UlidGenerator {
    fn default() -> UlidGenerator {
        UlidGenerator::new()
    }
}
