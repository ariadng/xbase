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

/// Runs `f` and catches a panic. `None` means it panicked.
///
/// The panic payload is dropped here too. Dropping a payload runs
/// foreign code, which could panic again; that second payload is
/// leaked, because dropping it could go on for ever.
///
/// `T` must be a plain value (a flag, a number): what `f` returns is
/// handed to the caller, outside the caught region. Everything that
/// code of the caller made and that must be let go (an error, a
/// logger, a sink) is dropped inside `f`.
fn contain<T: Copy>(f: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(value) => Some(value),
        Err(payload) => {
            if let Err(second) = catch_unwind(AssertUnwindSafe(move || drop(payload))) {
                std::mem::forget(second);
            }
            None
        }
    }
}

/// Runs `work` once, unless this thread is already inside `run`.
///
/// No lock is held here, so `work` may do anything, also replace the
/// logger.
///
/// Nothing that code of the caller made is dropped outside a caught
/// region: not what `work` returns (an error holds a cause of any type,
/// whose `Drop` may panic), not the payload of a panic, and not `work`
/// itself with everything it holds, also when it is not run. A panic in
/// any of these is `SinkPanic`. The flag is cleared on every way out.
pub(crate) fn run(work: impl FnOnce() -> crate::Result<()>) -> Outcome {
    // `replace` gives the old value: `true` means we are already inside.
    let entered = BUSY.try_with(|busy| !busy.replace(true)).unwrap_or(false);
    if !entered {
        // Not run. What it holds (a logger to let go of, for one) is
        // dropped here, behind a catch of its own.
        return match contain(move || drop(work)) {
            Some(()) => Outcome::Reentrant,
            None => Outcome::SinkPanic,
        };
    }
    // The result of `work` is looked at and dropped inside the closure.
    let outcome = match contain(move || work().is_err()) {
        Some(false) => Outcome::Done,
        Some(true) => Outcome::WriteError,
        None => Outcome::SinkPanic,
    };
    // Cleared last, so that an error or a payload that logs when
    // dropped is held back like any other call from inside.
    let _ = BUSY.try_with(|busy| busy.set(false));
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use core::fmt;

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

    /// Panics when dropped; usable as the cause of an error.
    #[derive(Debug)]
    struct DropBomb;
    impl fmt::Display for DropBomb {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("bomb")
        }
    }
    impl std::error::Error for DropBomb {}
    impl Drop for DropBomb {
        fn drop(&mut self) {
            panic!("dropped");
        }
    }

    #[test]
    fn an_error_that_panics_when_dropped_is_caught() {
        // Finding B1 of the wave 1 review.
        let outcome = run(|| Err(Error::internal("a.b", "no").with_source(DropBomb)));
        assert_eq!(outcome, Outcome::SinkPanic);
        assert_eq!(run(|| Ok(())), Outcome::Done);
    }

    #[test]
    fn work_that_is_not_run_is_dropped_behind_a_catch() {
        let mut inner = None;
        let outer = run(|| {
            let held = DropBomb;
            inner = Some(run(move || {
                let _keep = &held;
                Ok(())
            }));
            Ok(())
        });
        assert_eq!(inner, Some(Outcome::SinkPanic));
        assert_eq!(outer, Outcome::Done);
        assert_eq!(run(|| Ok(())), Outcome::Done);
    }
}
