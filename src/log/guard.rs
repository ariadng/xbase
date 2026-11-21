// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The guard around every call into a sink: no re-entry, and no panic
//! gets out.
//!
//! This is the only file of the crate that catches a panic. With
//! `panic = "abort"` nothing can be caught; the documents say so.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

thread_local! {
    /// True while this thread is inside `run`.
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

/// How one guarded call ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The work ran and returned `Ok`.
    Done,
    /// The work ran and returned an error.
    WriteError,
    /// The work panicked. The panic was caught.
    SinkPanic,
    /// The work did not run: this thread was already inside a guarded
    /// call, or the thread is ending and its flag is gone.
    Reentrant,
}

/// Runs `work` once, unless this thread is already inside `run`.
///
/// No lock is held here, so `work` may do anything, also replace the
/// logger. When `work` is not run it is dropped, and so is everything
/// it holds. The flag is cleared on every way out.
pub(crate) fn run(work: impl FnOnce() -> crate::Result<()>) -> Outcome {
    // `replace` gives the old value: `true` means we are already inside.
    let entered = BUSY.try_with(|busy| !busy.replace(true)).unwrap_or(false);
    if !entered {
        return Outcome::Reentrant;
    }
    let result = catch_unwind(AssertUnwindSafe(work));
    let outcome = match result {
        Ok(Ok(())) => Outcome::Done,
        Ok(Err(_)) => Outcome::WriteError,
        Err(payload) => {
            // Dropping a payload runs foreign code, which could panic
            // again. That second payload is leaked: dropping it could
            // go on for ever.
            if let Err(second) = catch_unwind(AssertUnwindSafe(move || drop(payload))) {
                std::mem::forget(second);
            }
            Outcome::SinkPanic
        }
    };
    // Cleared last, so that a payload that logs when dropped is held
    // back like any other call from inside.
    let _ = BUSY.try_with(|busy| busy.set(false));
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;

    #[test]
    fn the_four_outcomes() {
        assert_eq!(run(|| Ok(())), Outcome::Done);
        assert_eq!(
            run(|| Err(Error::internal("a.b", "no"))),
            Outcome::WriteError
        );
        assert_eq!(run(|| panic!("boom")), Outcome::SinkPanic);
        let mut inner = None;
        let outer = run(|| {
            inner = Some(run(|| Ok(())));
            Ok(())
        });
        assert_eq!(outer, Outcome::Done);
        assert_eq!(inner, Some(Outcome::Reentrant));
    }

    #[test]
    fn the_flag_is_cleared_after_every_outcome() {
        assert_eq!(run(|| panic!("boom")), Outcome::SinkPanic);
        assert_eq!(run(|| Ok(())), Outcome::Done);
        assert_eq!(
            run(|| Err(Error::internal("a.b", "no"))),
            Outcome::WriteError
        );
        assert_eq!(run(|| Ok(())), Outcome::Done);
        let _ = run(|| {
            let _ = run(|| Ok(()));
            Ok(())
        });
        assert_eq!(run(|| Ok(())), Outcome::Done);
    }

    #[test]
    fn a_panic_payload_that_panics_on_drop_is_harmless() {
        struct Bomb;
        impl Drop for Bomb {
            fn drop(&mut self) {
                panic!("second panic");
            }
        }
        let outcome = run(|| std::panic::panic_any(Bomb));
        assert_eq!(outcome, Outcome::SinkPanic);
        assert_eq!(run(|| Ok(())), Outcome::Done);
    }
}
