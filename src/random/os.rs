// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Picks the random source of the platform.
//!
//! Unix has one. Everything else has none and returns an error.

#[cfg(unix)]
pub(crate) use super::os_unix::fill;

#[cfg(not(unix))]
pub(crate) use super::os_unsupported::fill;
