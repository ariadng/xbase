// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Errors, logging, OS random numbers, UUID and ULID IDs, and base64, hex and base32 encodings for Rust, built on std only.
//!
//! Nothing is implemented yet. This is the starting skeleton.
//!
//! # Rules
//!
//! - Rust standard library only. No outside crates.
//! - No `unsafe` code.
//! - No panics in public functions.
//!
//! # Layer
//!
//! xbase is on layer 0 of its library family, next to xtime. A library may
//! depend only on layers below its own, so xbase has no dependencies and
//! must never get one, xtime included. A time-based ID only needs the
//! current time in milliseconds, which the standard library gives.
#![forbid(unsafe_code)]
