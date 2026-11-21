// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Picks the random source of the platform.
//!
//! Unix has one. Everything else has none and returns an error. There is
//! no third choice and no fallback from one to the other.
//!
//! `fill(buf)` fills the whole buffer with bytes from the kernel, or
//! returns an error and leaves the buffer all zero. An empty buffer still
//! asks the source: `Ok` always means the source is there.

#[cfg(unix)]
pub(crate) use super::os_unix::fill;

#[cfg(not(unix))]
pub(crate) use super::os_unsupported::fill;
