// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Logging: levels, records with fields, sinks, one logger for the whole
//! program and one per thread for tests.
//!
//! # Off until turned on
//!
//! Nothing is written until the program says so. A library that uses the
//! macros stays silent in a program that never turns logging on, and a
//! disabled call costs one atomic load: its arguments are not even
//! looked at.
//!
//! To turn logging on, call one of these early in `main`:
//!
//! - [`init`]: text lines to stderr.
//! - [`init_json`]: JSON lines to stderr.
//! - [`set_logger`]: a [`Logger`] of your own, around a [`TextSink`], a
//!   [`JsonSink`] or any [`Sink`] you write.
//!
//! [`set_level`] changes the level later, [`clear_logger`] turns logging
//! off again. No environment variable is read.
//!
//! ```
//! use xbase::log::LevelFilter;
//!
//! xbase::log::init(LevelFilter::Info);
//! xbase::info!("listening", port = 8080);
//! xbase::debug!("not written: the level is Info");
//! ```
//!
//! # Fields, not format strings
//!
//! The macros are [`log!`](crate::log!), [`trace!`](crate::trace!),
//! [`debug!`](crate::debug!), [`info!`](crate::info!),
//! [`warn!`](crate::warn!) and [`error!`](crate::error!), all at the
//! root of the crate. A call is a message and then fields:
//!
//! ```
//! # let (name, elapsed) = ("alice", 12);
//! xbase::warn!(target: "audit", "login failed", user = name, tries = 3);
//! xbase::debug!(format_args!("took {} ms", elapsed));
//! ```
//!
//! The message is one value that prints with `{}`. It is not a format
//! string. Data belongs in fields: a field keeps its name and its type
//! in the output, a sink can hide it by its key, and it cannot be
//! mistaken for another field. `format_args!` is there for the day a
//! message needs a number in it.
//!
//! A field value is any type with [`ToValue`]: numbers, `bool`, `char`,
//! text, `Option`, [`Error`](crate::Error), [`Secret`](crate::Secret).
//! Wrap anything else in [`display`] or [`debug`].
//!
//! # What is kept out of a line
//!
//! There are three layers of redaction, and one thing none of them does.
//!
//! 1. A [`Secret`](crate::Secret) as a field value is always written as
//!    `[redacted]`. The type decides it, and no setting turns it off.
//! 2. [`redacted()`] hides one field at the place of the call.
//! 3. The built-in sinks hide the value of every field whose key
//!    contains one of these words: `password`, `passwd`, `secret`,
//!    `token`, `authorization`, `api_key`, `apikey`, `cookie`,
//!    `credential`, `private_key`, `session`. Keys and words are
//!    compared in lower case with everything but the letters `a` to
//!    `z` and the digits taken out, so `userPassword`, `X-Api-Key`,
//!    `privateKey`, `private.key`, `pass word` and `pass/word` are
//!    hidden too. A key longer than 1 024 bytes is always hidden,
//!    without being read. A sink can be given more words, or told not
//!    to use the list.
//!
//! What none of them does:
//!
//! - **The message is not searched.** A secret that is put into the
//!   message text is written.
//! - **The text of a value is not searched.** A field is hidden by its
//!   key or by its type, never by what its value prints. A struct
//!   logged with [`debug`] shows every one of its members, also one
//!   named `password`; only a member that is a `Secret` prints as
//!   `Secret([redacted])`. The same holds for [`display`].
//! - Keys that the word list does not know are shown: `pwd`, `pass`,
//!   `auth`, `bearer`, `key`, `access_key`, `jwt`, `signature`, `otp`,
//!   `pin`, `cvv`, `card_number`, `dsn`, `database_url`, and keys
//!   spelled with look-alike letters. Add words with `redact_keys`.
//! - **A sink of your own gets every field as it was given.** Only a
//!   `Secret` is hidden from it; a value under a key such as `password`
//!   is not. The key list is a feature of the built-in sinks.
//!
//! Keep secrets in fields, and best of all in a `Secret`.
//!
//! The built-in sinks also escape every string, so that no control
//! character reaches a terminal and no data can start a new line. One
//! record is one line, and one record never shares a line with
//! another: when a writer takes a part of a line and then fails, the
//! half line stays in the output as a broken line by itself, and the
//! next record begins with a line break. A sink of your own gets the
//! record as it was given, not escaped and not cut: that work is then
//! yours.
//!
//! # What a log call can and cannot do to the program
//!
//! A log call returns `()`. It does not return an error, it does not
//! panic and it does not wait on itself:
//!
//! - A sink that fails is counted in [`stats`], field `write_errors`.
//! - A sink that panics, or a message or value whose `Display` panics,
//!   is caught and counted in `sink_panics`. The record is lost, the
//!   caller goes on, and the next record is written as usual.
//! - What a sink hands back is let go of inside the same caught region:
//!   the error it returns (whose cause may be of a type with a `Drop`
//!   that panics), the payload of its panic, and the sink itself when
//!   xbase drops the last handle to a replaced or scoped logger. A
//!   panic there is counted in `sink_panics` too.
//! - A log call made while the same thread is already inside one (a sink
//!   that logs, a `Display` value that logs) is dropped and counted in
//!   `reentrant_dropped`. So a sink cannot call itself for ever.
//! - A writer that reports every write as interrupted is given up on
//!   after 1 024 tries in a row; the record is counted in
//!   `write_errors`.
//! - No lock is held while a sink or a value of the caller runs. A sink
//!   may call [`set_logger`], [`clear_logger`] or [`set_level`].
//!
//! The limits, said plainly:
//!
//! - The expressions of a macro call, and the `to_value` of each value,
//!   run in the caller before the log call begins. A panic there is not
//!   inside the log call and is not caught.
//! - A writer that blocks inside `write`, or loops there, cannot be
//!   helped by any library. The lock of the sink is held meanwhile.
//! - A [`Logger`] you get back from [`set_logger`] or [`clear_logger`]
//!   is yours. Its sink is dropped in your code when you drop the last
//!   handle.
//! - With `panic = "abort"` a panic cannot be caught by anyone. A sink
//!   or a `Display` value that panics then ends the program.
//! - A caught panic is not silent. Rust runs the panic hook before the
//!   panic can be caught, and the default hook writes
//!   `thread ... panicked at ...` to stderr. xbase does not replace the
//!   hook, because the hook belongs to the whole program. A program
//!   that wants silence there sets a hook of its own.
//! - A record that is dropped is gone. The counters say how many, not
//!   which.
//! - The counters are for the whole program, not for one logger.
//!
//! # Testing code that logs
//!
//! Tests run side by side, so they cannot share the logger of the
//! program. [`scoped`] gives the current thread a logger of its own
//! until the guard is dropped, and [`MemorySink`] keeps the lines so
//! that the test can read them:
//!
//! ```
//! fn code_under_test() {
//!     xbase::info!(target: "mylib", "done", count = 2);
//! }
//!
//! let sink = xbase::log::MemorySink::json();
//! let _scope = xbase::log::scoped(xbase::log::Logger::new(sink.clone()));
//! code_under_test();
//! assert_eq!(sink.lines(), [r#"{"level":"info","target":"mylib","msg":"done","count":2}"#]);
//! ```
//!
//! A scope is for one thread. A thread that the code under test starts
//! logs to the logger of the program, as every thread without a scope
//! does.
//!
//! # A sink of your own
//!
//! ```
//! use std::sync::{Arc, Mutex};
//! use xbase::log::{Field, Level, Logger, Record, Sink, ToValue};
//!
//! #[derive(Clone, Default)]
//! struct Lines(Arc<Mutex<Vec<String>>>);
//!
//! impl Sink for Lines {
//!     fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
//!         let line = format!("{} {} {}", record.level(), record.target(), record.message());
//!         self.0.lock().unwrap_or_else(|e| e.into_inner()).push(line);
//!         Ok(())
//!     }
//! }
//!
//! let lines = Lines::default();
//! let logger = Logger::new(lines.clone());
//! logger.log(Level::Info, "app", &"started", &[Field::new("port", 8080u16.to_value())]);
//! logger.log(Level::Debug, "app", &"not written: the level is Info", &[]);
//!
//! assert_eq!(*lines.0.lock().unwrap(), ["INFO app started"]);
//! ```

mod global;
mod guard;
mod json;
mod level;
mod line;
mod logger;
mod macros;
mod memory;
mod record;
mod redact;
mod scope;
mod text;
mod value;

#[doc(hidden)]
pub use global::{__enabled, __key, __log};
pub use global::{
    FlushGuard, Stats, clear_logger, enabled, flush, flush_guard, init, init_json, level, logger,
    set_level, set_logger, stats,
};
pub use json::JsonSink;
pub use level::{Level, LevelFilter};
pub use logger::{Logger, Sink};
pub use memory::MemorySink;
pub use record::Record;
pub use scope::{ScopeGuard, scoped};
pub use text::TextSink;
pub use value::{DebugValue, DisplayValue, Field, ToValue, Value, debug, display, redacted};
