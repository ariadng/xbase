// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The version 7 generator and its one shared state.
//!
//! Not implemented yet (package U1).
#![allow(dead_code, unused_variables)] // SKELETON: remove when the file is written

use super::Uuid;
use crate::error::Result;
use crate::util::stub;

impl Uuid {
    /// A new version 7 UUID: the time now, a 12-bit counter and 62 fresh
    /// random bits. Strictly increasing inside this program, across all
    /// threads.
    pub fn v7() -> Result<Uuid> {
        stub()
    }
}

/// A version 7 generator as a value: the same rules as [`Uuid::v7`], with
/// its own state. Use it for one generator per shard, or with your own
/// clock and random bytes through
/// [`next_from_parts`](UuidV7Generator::next_from_parts).
#[derive(Debug)]
pub struct UuidV7Generator {
    last_millis: u64,
    counter: u16,
    started: bool,
}

impl UuidV7Generator {
    /// A generator that has made no UUID yet.
    pub const fn new() -> UuidV7Generator {
        UuidV7Generator {
            last_millis: 0,
            counter: 0,
            started: false,
        }
    }

    /// The next UUID, from the system clock and the random source of the
    /// operating system. Each one is above the one before.
    // The name is fixed by the plan. This is not an iterator: it can fail,
    // and it never ends.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Uuid> {
        stub()
    }

    /// The next UUID, from a time and ten random bytes the caller gives.
    /// Each one is above the one before, also when the time goes back.
    pub fn next_from_parts(&mut self, unix_millis: u64, random: [u8; 10]) -> Result<Uuid> {
        stub()
    }
}

/// The same as [`UuidV7Generator::new`].
impl Default for UuidV7Generator {
    fn default() -> UuidV7Generator {
        UuidV7Generator::new()
    }
}
