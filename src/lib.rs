// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Errors, logging, OS random numbers, UUID and ULID IDs, and base64, hex and base32 encodings for Rust, built on std only.
//!
//! xbase is the foundation library of its family. The other libraries
//! return its [`Error`], log through its [`mod@log`] module and take their
//! IDs and encodings from it.
//!
//! # What is in it
//!
//! - [`Error`], [`ErrorKind`], [`Result`], [`Context`] and the rest of
//!   [`mod@error`]: one error type for the whole family, with a kind to
//!   branch on, a stable text code, context frames, attributes and a
//!   cause.
//! - [`Secret`] and [`Wipe`], and [`ct::eq`], for values that must not
//!   leak.
//! - [`mod@hex`], [`mod@base64`] and [`mod@base32`]: strict by default,
//!   lenient only by name.
//! - [`mod@random`]: bytes, integers, ranges, shuffling, choosing and
//!   tokens from the random source of the kernel, or an error.
//! - [`Uuid`] (versions 4, 7 and 8, and parsing of every version) and
//!   [`Ulid`], with generators that keep IDs in order.
//! - [`mod@log`]: levels, records with fields, text and JSON lines, a
//!   logger for the program and one per thread for tests. Off until the
//!   program turns it on.
//!
//! # Rules
//!
//! - Rust standard library only. No outside crates, no build script.
//! - No `unsafe` code.
//! - No public function panics, for any input.
//! - No hidden inputs: no environment variable is read, no file is
//!   opened except the two random devices of the kernel, no network, no
//!   child program.
//! - xbase itself never logs.
//!
//! # Limits, said plainly
//!
//! - Constant time ([`ct::eq`] and the codecs) is written into the
//!   code, not proven on machine code. Safe Rust has no way to forbid
//!   the compiler from adding a branch.
//! - Wiping a [`Secret`] is best effort. Copies made before the wipe, by
//!   moves or by the allocator, are not reached.
//! - With `panic = "abort"`, a panic inside a log sink cannot be caught.
//! - "No public function panics" is a promise about the code of xbase.
//!   Where xbase runs code of the caller (the `Display` or `Drop` of a
//!   cause held by an [`Error`], a writer, a sink), a panic raised
//!   *there* is caught inside a log call and nowhere else. An `Err`
//!   returned by such a `Display` is never turned into a panic.
//! - Random numbers come from `/dev/urandom` on Unix. On Windows and
//!   wasm the random functions return an error; IDs can still be built
//!   from bytes the caller supplies.
//! - On Linux with memory overcommit, an allocation can succeed and the
//!   program be killed later.
//!
//! # Layer
//!
//! xbase is on layer 0 of its library family, next to xtime. A library may
//! depend only on layers below its own, so xbase has no dependencies and
//! must never get one, xtime included. A time-based ID only needs the
//! current time in milliseconds, which the standard library gives.
//!
//! # Examples
//!
//! ```
//! use xbase::{Context, Error, ErrorKind, Result, Secret, ct};
//!
//! fn port(text: &str) -> Result<u16> {
//!     text.parse::<u16>().context("reading the port")
//! }
//!
//! assert_eq!(port("8080")?, 8080);
//! let error = port("http").unwrap_err();
//! assert!(error.is(ErrorKind::InvalidInput));
//! assert!(error.has_code("std.parse_int"));
//!
//! let key = Secret::new(vec![1u8, 2, 3]);
//! assert_eq!(format!("{key:?}"), "Secret([redacted])");
//! assert!(ct::eq(key.expose(), &[1, 2, 3]));
//! # Ok::<(), Error>(())
//! ```
#![forbid(unsafe_code)]
#![deny(missing_docs, rust_2018_idioms, unused_must_use)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::string_slice,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap,
        clippy::arithmetic_side_effects
    )
)]

pub mod base32;
pub mod base64;
pub mod ct;
pub mod error;
pub mod hex;
pub mod log;
pub mod random;
pub mod ulid;
pub mod uuid;

mod limits;
mod padding;
mod secret;
mod util;

pub use error::{Attr, Context, Error, ErrorKind, Report, Result};
pub use secret::{Secret, Wipe};
pub use ulid::Ulid;
pub use uuid::Uuid;

/// The version of this library, as in its `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert_eq!(xbase::VERSION, "2026.11.0");
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
