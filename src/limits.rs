// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Every cap of the crate, as one named constant each.
//!
//! A cap is a fixed upper bound on something that data from outside could
//! otherwise grow without end. No other file holds a bare cap number.

/// Context frames kept on one error. Later frames are dropped and counted.
pub(crate) const MAX_CONTEXT_FRAMES: usize = 32;

/// Attributes kept on one error. Later new keys are dropped.
pub(crate) const MAX_ATTRS: usize = 16;

/// Causes walked after the error itself by `chain`, `report` and `Debug`.
pub(crate) const MAX_CAUSE_CHAIN: usize = 32;

/// Causes nested below one error, as far as `with_source` can count
/// them. Past this the deepest causes are dropped and counted.
pub(crate) const MAX_CAUSE_DEPTH: u32 = 1_024;

/// Causes left below an error after a cut at [`MAX_CAUSE_DEPTH`]. The
/// cut takes half of the chain at once, so that a loop that wraps one
/// error into the next pays for a walk of the chain only once in 512
/// rounds.
pub(crate) const CAUSE_DEPTH_AFTER_CUT: u32 = 512;

/// Bytes kept of the text of a foreign error (one that is not of this
/// crate) when it becomes a message or a line of a report.
pub(crate) const ERROR_FOREIGN_TEXT_BYTES: usize = 8_192;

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

/// Bytes of a log key that the redaction check reads. A longer key is
/// hidden without being read.
pub(crate) const LOG_REDACT_KEY_BYTES: usize = 1_024;

/// Lines a `MemorySink` keeps. The oldest are dropped first.
pub(crate) const MEMORY_SINK_MAX_LINES: usize = 10_000;

/// Interrupted writes of one log line that are tried again, in a row.
/// The same number as for the random device, with the same meaning.
pub(crate) const LOG_MAX_WRITE_INTERRUPTS: usize = RANDOM_MAX_INTERRUPTS;

/// Interrupted reads of the random device that are tried again, in a
/// row: 1 024 retries. The 1 025th interrupted call in a row is the
/// error. A call that makes progress starts the count again.
pub(crate) const RANDOM_MAX_INTERRUPTS: usize = 1_024;

/// How far behind the largest reading an ID generator has seen the
/// clock may read, in milliseconds, and still be taken as "the clock
/// went back a little": the generator keeps its time and counts up. A
/// reading that is further behind than this is taken as a correction of
/// a clock that was wrong: the generator starts again from that reading,
/// with fresh random bits. Ten seconds is far above any step a running
/// clock makes by itself (leap-second smearing, NTP slewing) and far
/// below any wrong setting worth the name.
pub(crate) const ID_CLOCK_BACK_MILLIS: u64 = 10_000;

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
        assert_eq!(MAX_CAUSE_DEPTH, 1_024);
        assert_eq!(CAUSE_DEPTH_AFTER_CUT, 512);
        assert_eq!(ERROR_FOREIGN_TEXT_BYTES, 8_192);
        assert_eq!(ECHO_MAX_CHARS, 120);
        assert_eq!(MAX_CODE_BYTES, 64);
        assert_eq!(LOG_MAX_MESSAGE_BYTES, 8_192);
        assert_eq!(LOG_DEFAULT_VALUE_BYTES, 2_048);
        assert_eq!(LOG_MAX_VALUE_BYTES, 65_536);
        assert_eq!(LOG_MAX_FIELDS, 64);
        assert_eq!(LOG_MAX_LINE_BYTES, 65_536);
        assert_eq!(LOG_MAX_KEY_BYTES, 64);
        assert_eq!(LOG_REDACT_KEY_BYTES, 1_024);
        assert_eq!(MEMORY_SINK_MAX_LINES, 10_000);
        assert_eq!(RANDOM_MAX_INTERRUPTS, 1_024);
        assert_eq!(LOG_MAX_WRITE_INTERRUPTS, 1_024);
        assert_eq!(ID_CLOCK_BACK_MILLIS, 10_000);
        assert_eq!(RANDOM_MAX_REFILLS, 64);
        assert_eq!(RANDOM_DRAW_BUFFER_BYTES, 256);
    }
}
