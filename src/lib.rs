// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Errors, logging, OS random numbers, UUID and ULID IDs, and base64, hex and base32 encodings for Rust, built on std only.
//!
//! xbase is the foundation library of its family. The other libraries
//! return its [`Error`], log through its [`mod@log`] module and take their
//! IDs and encodings from it.
//!
//! # State of the work
//!
//! The foundation is written: [`Error`] and everything in [`mod@error`],
//! [`Secret`] and [`Wipe`], [`ct::eq`], and the base of [`mod@log`]. The
//! other modules are in place with their final signatures, and their
//! functions return an error with the code `xbase.internal` and the
//! message `not implemented` until their packages land.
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
//! - Constant time ([`ct::eq`], and the codecs when written) is written
//!   into the code, not proven on machine code. Safe Rust has no way to
//!   forbid the compiler from adding a branch.
//! - Wiping a [`Secret`] is best effort. Copies made before the wipe, by
//!   moves or by the allocator, are not reached.
//! - With `panic = "abort"`, a panic inside a log sink cannot be caught.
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
