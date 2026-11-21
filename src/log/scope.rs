// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A logger for one thread, for tests.
//!
//! Not implemented yet (package G1).
#![allow(dead_code, unused_variables)] // SKELETON: remove when the file is written

use core::marker::PhantomData;

use super::logger::Logger;

/// Makes `logger` the logger of this thread until the guard is dropped.
/// Records from other threads still go to the logger of the program.
/// Scopes may nest.
///
/// This is for tests, which run side by side and cannot share one
/// program-wide logger.
pub fn scoped(logger: Logger) -> ScopeGuard {
    // STUB
    ScopeGuard {
        _not_send: PhantomData,
    }
}

/// Ends a scope when dropped. Made by [`scoped`]. It belongs to the
/// thread that made it and cannot be sent to another.
#[must_use = "the scope ends when the guard is dropped"]
#[derive(Debug)]
pub struct ScopeGuard {
    _not_send: PhantomData<*const ()>,
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        // STUB
    }
}
