// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Every cap of the crate, as one named constant each.
//!
//! A cap is a fixed upper bound on something that data from outside could
//! otherwise grow without end. No other file holds a bare cap number.
#![allow(dead_code)] // SKELETON: remove when every package has landed

/// Context frames kept on one error. Later frames are dropped and counted.
pub(crate) const MAX_CONTEXT_FRAMES: usize = 32;

/// Attributes kept on one error. Later new keys are dropped.
pub(crate) const MAX_ATTRS: usize = 16;

/// Causes walked after the error itself by `chain`, `report` and `Debug`.
pub(crate) const MAX_CAUSE_CHAIN: usize = 32;

/// Characters of input that `error::echo` keeps.
pub(crate) const ECHO_MAX_CHARS: usize = 120;

/// Longest error code, in bytes.
pub(crate) const MAX_CODE_BYTES: usize = 64;

/// Longest log message, in bytes, before it is cut.
pub(crate) const LOG_MAX_MESSAGE_BYTES: usize = 8_192;

/// Longest log value, in bytes, when the sink was not told otherwise.
pub(crate) const LOG_DEFAULT_VALUE_BYTES: usize = 2_048;

/// The largest value cap a sink accepts, in bytes.
pub(crate) const LOG_MAX_VALUE_BYTES: usize = 65_536;

/// Fields written for one log record. Later fields are dropped and counted.
pub(crate) const LOG_MAX_FIELDS: usize = 64;

/// Longest log line, in bytes, before it is cut.
pub(crate) const LOG_MAX_LINE_BYTES: usize = 65_536;

/// Longest log key, in bytes, before it is cut.
pub(crate) const LOG_MAX_KEY_BYTES: usize = 64;

/// Lines a `MemorySink` keeps. The oldest are dropped first.
pub(crate) const MEMORY_SINK_MAX_LINES: usize = 10_000;

/// Interrupted reads of the random device retried in a row.
pub(crate) const RANDOM_MAX_INTERRUPTS: usize = 1_024;

/// Refills of the draw buffer in one rejection-sampling call.
pub(crate) const RANDOM_MAX_REFILLS: usize = 64;

/// Size of the stack buffer that holds random bytes for one call.
pub(crate) const RANDOM_DRAW_BUFFER_BYTES: usize = 256;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caps_are_the_ones_of_the_plan() {
        // PLAN.md section 5.4. A cap is a promise in the documents; change
        // both or neither.
        assert_eq!(MAX_CONTEXT_FRAMES, 32);
        assert_eq!(MAX_ATTRS, 16);
        assert_eq!(MAX_CAUSE_CHAIN, 32);
        assert_eq!(ECHO_MAX_CHARS, 120);
        assert_eq!(MAX_CODE_BYTES, 64);
        assert_eq!(LOG_MAX_MESSAGE_BYTES, 8_192);
        assert_eq!(LOG_DEFAULT_VALUE_BYTES, 2_048);
        assert_eq!(LOG_MAX_VALUE_BYTES, 65_536);
        assert_eq!(LOG_MAX_FIELDS, 64);
        assert_eq!(LOG_MAX_LINE_BYTES, 65_536);
        assert_eq!(LOG_MAX_KEY_BYTES, 64);
        assert_eq!(MEMORY_SINK_MAX_LINES, 10_000);
        assert_eq!(RANDOM_MAX_INTERRUPTS, 1_024);
        assert_eq!(RANDOM_MAX_REFILLS, 64);
        assert_eq!(RANDOM_DRAW_BUFFER_BYTES, 256);
    }
}
