// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Logging in a program that has not touched it yet.
//!
//! This file holds **one test and nothing else, on purpose**. Each file
//! in `tests/` is a program of its own, so this test runs in a fresh
//! process in which no logger was ever set, no level was ever stored
//! and no scope was ever opened. The edge-case audit found that the
//! start value of the fast level check could be changed from "off" to
//! "everything" without any test seeing it: in every other test
//! program, some test has set and cleared a logger before
//! `logging_is_off_until_it_is_turned_on` runs, and that stores the
//! right value. Do not add a second test here.

use std::cell::Cell;

use xbase::log::{Level, LevelFilter};

#[test]
fn a_fresh_process_logs_nothing() {
    // G72 (a new item; see docs/plan/catalogue-additions.md), G1.
    // Before anything else: the five levels, in both orders.
    let levels = [
        Level::Trace,
        Level::Debug,
        Level::Info,
        Level::Warn,
        Level::Error,
    ];
    for level in levels {
        assert!(
            !xbase::log::enabled(level),
            "{level} is on in a fresh program"
        );
    }
    for level in levels.into_iter().rev() {
        assert!(!xbase::log::enabled(level));
    }
    assert_eq!(xbase::log::level(), LevelFilter::Off);

    // The macros do not look at their arguments.
    let evaluated = Cell::new(0u32);
    let touch = || {
        evaluated.set(evaluated.get() + 1);
        1u8
    };
    xbase::trace!("m", k = touch());
    xbase::debug!("m", k = touch());
    xbase::info!("m", k = touch());
    xbase::warn!("m", k = touch());
    xbase::error!("m", k = touch());
    assert_eq!(evaluated.get(), 0);

    // Nothing was written, counted or changed by any of this.
    let stats = xbase::log::stats();
    assert_eq!(
        (
            stats.write_errors,
            stats.sink_panics,
            stats.reentrant_dropped
        ),
        (0, 0, 0)
    );
    xbase::log::flush();
    assert!(xbase::log::clear_logger().is_none());
    for level in levels {
        assert!(!xbase::log::enabled(level));
    }

    // A level that is set while there is no logger is not kept, and
    // turns nothing on.
    xbase::log::set_level(LevelFilter::Trace);
    for level in levels {
        assert!(!xbase::log::enabled(level));
    }
    assert_eq!(xbase::log::level(), LevelFilter::Off);
}
