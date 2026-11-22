// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Errors, logging, OS random numbers, UUID and ULID IDs, and base64, hex and base32 encodings for Rust, built on std only.
//!
//! xbase is the foundation library of its family. The other libraries
//! return its [`Error`], log through its [`mod@log`] module and take their
//! IDs and encodings from it. It is written for input that is not trusted:
//! where something cannot be done safely it returns an error, and it never
//! falls back to something weaker.
//!
//! # What is in it
//!
//! | Area | Start here |
//! |---|---|
//! | Errors | [`Error`], [`ErrorKind`], [`Result`], [`Context`], and the rest of [`mod@error`] |
//! | Secrets | [`Secret`], [`Wipe`], [`ct::eq`] |
//! | Encodings | [`mod@hex`], [`mod@base64`], [`mod@base32`] |
//! | Random numbers | [`mod@random`] |
//! | IDs | [`Uuid`] and [`mod@uuid`], [`Ulid`] and [`mod@ulid`] |
//! | Logging | [`mod@log`], and the macros [`log!`], [`trace!`], [`debug!`], [`info!`], [`warn!`], [`error!`] |
//!
//! # A short tour
//!
//! ## Errors
//!
//! One error type for the whole family, one pointer wide: a kind to branch
//! on, a stable text code, a message, context frames, small attributes and
//! a cause.
//!
//! ```
//! use xbase::{base64, Context, Error, ErrorKind, Result};
//!
//! fn key_from(text: &str) -> Result<Vec<u8>> {
//!     base64::decode(text.trim_end()).context("decoding the key")
//! }
//!
//! assert_eq!(key_from("Zm9vYmFy\n")?, b"foobar");
//!
//! let error = key_from("Zm9v!mFy").unwrap_err();
//! assert!(error.is(ErrorKind::InvalidInput));
//! assert!(error.has_code("xbase.base64.invalid_char"));
//! assert_eq!(error.position(), Some(4)); // where, never what
//! assert_eq!(
//!     format!("{error:?}"),
//!     "decoding the key: a character that is not in the alphabet of this base64 codec \
//!      [xbase.base64.invalid_char, invalid_input] position=4"
//! );
//!
//! // Errors of the standard library convert with `?` and keep their kind.
//! let number = "http".parse::<u16>().context("reading the port").unwrap_err();
//! assert!(number.has_code("std.parse_int"));
//! # Ok::<(), Error>(())
//! ```
//!
//! ## Encodings: strict by default, lenient by name
//!
//! ```
//! use xbase::{base32, base64, hex};
//!
//! assert_eq!(base64::encode("foobar")?, "Zm9vYmFy");
//! assert_eq!(hex::encode([0xde, 0xad])?, "dead");
//! assert_eq!(base32::encode("foobar")?, "MZXW6YTBOI======");
//!
//! assert!(base64::decode("Zh==").is_err()); // unused bits that are not zero
//! assert!(base64::decode("Zm9v\nYmFy\n").is_err()); // white space
//! let lenient = base64::STANDARD.ignore_whitespace(true);
//! assert_eq!(lenient.decode("Zm9v\nYmFy\n")?, b"foobar");
//! # Ok::<(), xbase::Error>(())
//! ```
//!
//! ## Random numbers, tokens and secrets
//!
//! ```
//! use xbase::{ct, random, Secret};
//!
//! # if cfg!(unix) {
//! random::ready()?; // at start-up: fail early if there is no source
//! let session = random::token(32)?; // 43 URL-safe characters, 256 bits
//! assert_eq!(session.len(), 43);
//! let dice = random::between(1, 6)?;
//! assert!((1..=6).contains(&dice));
//!
//! let key = Secret::new(random::bytes(32)?);
//! assert_eq!(format!("{key:?}"), "Secret([redacted])");
//! let presented = key.expose().clone();
//! assert!(ct::eq(key.expose(), &presented)); // not `==`
//! # }
//! # Ok::<(), xbase::Error>(())
//! ```
//!
//! ## IDs
//!
//! ```
//! use xbase::{Ulid, Uuid};
//!
//! # if cfg!(unix) {
//! let a = Uuid::v7()?;
//! let b = Uuid::v7()?;
//! assert!(b > a); // in order inside one running program
//! let ulid = Ulid::new()?;
//! assert_eq!(ulid.to_string().len(), 26);
//! # }
//!
//! // Without a clock or a random source: the caller gives both.
//! let fixed = Uuid::v7_from_parts(1_645_557_742_000, [0xAB; 10])?;
//! assert_eq!(fixed.to_string(), "017f22e2-79b0-7bab-abab-abababababab");
//! assert!(Uuid::parse("017f22e279b07cc398c4dc0c0c07398f").is_err()); // strict: one form
//! # Ok::<(), xbase::Error>(())
//! ```
//!
//! ## Logging
//!
//! Off until the program turns it on with [`log::init`], [`log::init_json`]
//! or [`log::set_logger`]. A call is a message and then fields. A test
//! gives its own thread a logger and reads the lines back:
//!
//! ```
//! use xbase::log::{Logger, MemorySink};
//! use xbase::Secret;
//!
//! let sink = MemorySink::text();
//! let _scope = xbase::log::scoped(Logger::new(sink.clone()));
//! let token = Secret::new(String::from("hunter2"));
//! xbase::warn!(target: "audit", "login failed", user = "alice", tries = 3, token = token);
//! xbase::info!(target: "app", "line\nbreak", password = "pw");
//! assert_eq!(
//!     sink.lines(),
//!     [
//!         r#"WARN  audit "login failed" user=alice tries=3 token=[redacted]"#,
//!         r#"INFO  app "line\nbreak" password=[redacted]"#,
//!     ]
//! );
//! ```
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
//! # What xbase promises
//!
//! 1. Random bytes come from the kernel, or the call fails. There is no
//!    weaker fallback anywhere in the code.
//! 2. A random device that was replaced, or a file handle that was closed
//!    and reused, is caught on the next call.
//! 3. No decoder accepts two different texts for the same bytes, unless
//!    its name says it is lenient.
//! 4. No parser can be made to panic, read out of bounds, or allocate
//!    more than the size of its input.
//! 5. No error made by xbase contains input bytes.
//! 6. A [`Secret`] never appears in `Debug` output, in an error, or in a
//!    log line.
//! 7. One log record is exactly one line. No control code, terminal
//!    escape or direction override passes from data into a log line or an
//!    error text.
//! 8. A logging call never panics, never deadlocks and never returns an
//!    error to the caller.
//! 9. xbase has no dependencies, no build script and no `unsafe`.
//!
//! # Limits, said plainly
//!
//! - Constant time ([`ct::eq`] and the codecs) is written into the
//!   code, not proven on machine code. Safe Rust has no way to forbid
//!   the compiler from adding a branch. The machine code was read once,
//!   for rustc 1.97 on x86-64, and had no branch on a data byte; that is
//!   a look at one compiler, not a proof.
//! - Wiping a [`Secret`] is best effort. Copies made before the wipe, by
//!   moves or by the allocator, are not reached.
//! - With `panic = "abort"`, a panic inside a log sink cannot be caught.
//!   Without it, a caught panic still prints through the default panic
//!   hook of Rust.
//! - "No public function panics" is a promise about the code of xbase.
//!   Where xbase runs code of the caller (the `Display` or `Drop` of a
//!   cause held by an [`Error`], a writer, a sink), a panic raised
//!   *there* is caught inside a log call and nowhere else. An `Err`
//!   returned by such a `Display` is never turned into a panic.
//! - IDs are in order inside one running program only. After a `fork`
//!   the generators do not continue the copied state; see [`mod@uuid`]
//!   and [`mod@ulid`]. Do not `fork` a program with several threads
//!   while another thread makes an ID or reads random numbers: a lock
//!   held at that instant stays held in the child.
//! - On Linux with memory overcommit, an allocation can succeed and the
//!   program be killed later. Put a limit of your own on lengths that
//!   come from outside.
//! - Other code in the same program that closes the descriptor of the
//!   random device and lets another file take its number during a read,
//!   between the two checks, is not caught. See [`mod@random`].
//! - A log line longer than `PIPE_BUF` can interleave with the output of
//!   another program that writes to the same pipe or file.
//! - The message of a log record is not searched for secrets, and
//!   neither is the text of a [`log::display`] or [`log::debug`] value.
//!   A field is hidden by its key or by its type.
//!
//! The full list, with the threats and the tests behind them, is in
//! `docs/security.md` of the repository.
//!
//! # Platforms
//!
//! **This release is tested on Linux only** (x86-64).
//!
//! | Platform | Pure code (errors, encodings, parsing, secrets) | Logging | OS random and ID generation | Status |
//! |---|---|---|---|---|
//! | Linux, Android | works | works | works: `/dev/urandom`, checked on every call; `/dev/random` read once for seeding | Linux x86-64: **tested**. Android, other architectures, kernels before 5.6: not tested |
//! | macOS, the BSDs, other Unix | by design | by design | by design: `/dev/urandom`, checked as a character device | type-checked for one macOS target, **not tested** |
//! | Windows | by design | by design | **returns an error** (`xbase.random.unsupported`); IDs from caller bytes work | type-checked, **not tested** |
//! | wasm | by design | without the clock on `wasm32-unknown-unknown` | returns an error | type-checked, not a target |
//!
//! "By design" means the code has no platform-specific part there and
//! compiles for the target. No test run stands behind it.
//!
//! # Layer
//!
//! xbase is on layer 0 of its library family, next to xtime. A library may
//! depend only on layers below its own, so xbase has no dependencies and
//! must never get one, xtime included. A time-based ID only needs the
//! current time in milliseconds, which the standard library gives.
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
