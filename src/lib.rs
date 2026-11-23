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
//! assert!(b > a); // in order inside one running program (see the limits)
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
//!   child program. (One number is asked of the operating system: the
//!   ID of the running program, so that a generator can tell that it
//!   was copied by a `fork`.)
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
//! 7. One log record is one line, and no record shares a line with
//!    another, also when a writer fails part of the way through a line.
//!    No control code, terminal escape or direction override passes from
//!    data into a log line or an error text.
//! 8. A logging call never panics, never deadlocks and never returns an
//!    error to the caller.
//! 9. xbase has no dependencies, no build script and no `unsafe`.
//!
//! # Limits, said plainly
//!
//! **Constant time and secrets**
//!
//! - Constant time ([`ct::eq`] and the codecs) is written into the
//!   code, not proven on machine code. Safe Rust has no way to forbid
//!   the compiler from adding a branch. The machine code of `ct::eq` and
//!   of the three decoders was read once, for rustc 1.97.0 on x86-64, at
//!   optimisation levels 0 to 3, `s` and `z`: no branch on a data byte
//!   and no table indexed by data on the success path. On the failure
//!   path the time tells where the first bad character is. That is a
//!   look at one compiler, not a proof.
//! - Wiping a [`Secret`] is best effort. Copies made before the wipe, by
//!   moves or by the allocator, are not reached.
//! - A `Secret` is wiped when it is dropped. It is not wiped when it is
//!   never dropped: `mem::forget`, a leaked `Box` or `Arc`, a `static`,
//!   `process::exit`, a panic with `panic = "abort"`, a signal that ends
//!   the program.
//!
//! **Panics and code of the caller**
//!
//! - With `panic = "abort"`, a panic inside a log sink cannot be caught.
//!   Without it, a caught panic still runs the panic hook of the
//!   program, and the default hook prints. A hook that itself panics
//!   ends the program; xbase cannot catch that.
//! - "No public function panics" is a promise about the code of xbase.
//!   Where xbase runs code of the caller (the `Display` or `Drop` of a
//!   cause held by an [`Error`], a writer, a sink), a panic raised
//!   *there* is caught inside a log call and nowhere else: it passes
//!   through `{:?}`, [`Error::report`], a conversion with `?` and the
//!   drop of the error. An `Err` returned by such a `Display` is never
//!   turned into a panic.
//! - An [`Error`] that becomes a cause inside a `Box`, an `Arc` or a
//!   `std::io::Error` is taken out of the wrapper, so that the cap of
//!   1 024 causes and the drop without recursion hold. An error wrapped
//!   in any other type (a wrapper of your own, a wrapper around a
//!   wrapper) is outside that cap and is dropped by recursion; some
//!   thousands of levels of such wrapping overflow a small stack.
//!
//! **IDs**
//!
//! - The order of generated IDs holds inside one running program, and
//!   there **except across a correction of the clock by more than 10
//!   seconds backwards**. A clock that reads up to 10 seconds behind
//!   the largest reading a generator has seen is a clock that stepped
//!   back: the generator keeps its time and counts up (every monotonic
//!   ULID in that span is the one before plus 1, with no new random
//!   bits). A clock that reads further behind is taken as a clock that
//!   was wrong and has been set right: the generator starts again from
//!   that reading with fresh random bits, and the IDs made from then on
//!   are below the ones made while the clock was ahead. So one wrong
//!   reading of the clock does not decide every later ID of the program.
//! - After a `fork`, the child has a copy of the generator's state. The
//!   first call in the child does not count on from it: it moves the
//!   time 1 millisecond past the copied time (or to the clock, when
//!   that is later) and takes fresh random bits. So the first ID of a
//!   child is above every ID made before the `fork`. The check goes by
//!   the process ID and cannot see a child that was given the very ID
//!   its parent had. `next_from_parts` makes no check. See [`mod@uuid`]
//!   and [`mod@ulid`].
//! - Do not `fork` a program with several threads while another thread
//!   makes an ID or reads random numbers: a lock held at that instant
//!   stays held in the child, and the child's next call waits for ever.
//!
//! **Memory**
//!
//! - A buffer whose size comes from the input is asked for in a way
//!   that can fail, and a refusal is the error `xbase.alloc.failed`; a
//!   size that overflows is an error too. The error value itself and a
//!   few other small pieces of fixed size are allocated in the normal
//!   way; a program that cannot get even those is ended by the
//!   allocator, as any Rust program is.
//! - On Linux with memory overcommit, an allocation can succeed and the
//!   program be killed later. Put a limit of your own on lengths that
//!   come from outside.
//!
//! **The random source**
//!
//! - Other code in the same program that closes the descriptor of the
//!   random device and lets another file take its number during a read,
//!   between the two checks, is not caught. See [`mod@random`].
//! - In a program that is not started by the Rust runtime (a library
//!   loaded by a C program) and whose standard descriptors are closed,
//!   the kept handle of the random source can get the number 0, 1 or 2.
//!
//! **Logging**
//!
//! - When a writer takes a part of a line and then fails, the half line
//!   stays in the output, as a broken line by itself; the next record
//!   begins with a line break. After a writer that panicked the next
//!   record begins with a line break too, which gives one empty line
//!   when the writer had written nothing.
//! - A log call waits for as long as its writer waits. A pipe that
//!   nobody reads stops every thread that logs to it.
//! - Any code in the program can replace or remove the logger of the
//!   program or change its level ([`log::set_logger`],
//!   [`log::clear_logger`], [`log::set_level`]).
//! - A sink that is not one of the built-in ones gets every field as it
//!   was given: only a [`Secret`] is hidden from it, a value under a key
//!   such as `password` is not, and nothing is escaped or cut.
//! - A log line longer than `PIPE_BUF` can interleave with the output of
//!   another program that writes to the same pipe or file.
//! - The message of a log record is not searched for secrets, and
//!   neither is the text of a [`log::display`] or [`log::debug`] value.
//!   A field is hidden by its key or by its type. At most 1 024 bytes
//!   of a key are read; a longer key is hidden without being read.
//! - A line has a fixed size. With the default caps the first 20 fields
//!   of a record always fit whole; past that, a field that is too long
//!   is cut and fields that find no room are lost and counted.
//! - The escape set is a fixed list, taken from Unicode 16.0 (see
//!   [`mod@error`]). An invisible character that a later version of
//!   Unicode adds is not escaped until the list is brought up to date.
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
//! | macOS, the BSDs, other Unix | by design | by design | by design: `/dev/urandom`, checked as a character device and as the same device as the first time | type-checked for one macOS target, **not tested** |
//! | Windows | by design | by design | **returns an error** (`xbase.random.unsupported`); IDs from caller bytes work | type-checked, **not tested** |
//! | wasm | by design | without the clock on `wasm32-unknown-unknown` | returns an error | type-checked, not a target |
//!
//! "By design" means the code has no platform-specific part there and
//! compiles for the target. No test run stands behind it. Not verified
//! either: Linux kernels before 5.6, early boot, 32-bit targets, and
//! the value of the no-wait flag for MIPS and SPARC (written from
//! memory of the kernel headers).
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
