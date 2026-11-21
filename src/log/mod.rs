// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Logging: levels, records with fields, sinks, one logger for the whole
//! program and one per thread for tests.
//!
//! Only the base is written so far: the levels, the value and record
//! types, the [`Sink`] trait, and [`Logger::log`], which hands a record
//! to its sink behind a guard. The program-wide logger, the scoped
//! logger, the macros and the three built-in sinks are stubs with their
//! final signatures (packages G1 and G2).
//!
//! Rules that hold, or will hold when the stubs are written:
//!
//! - Nothing is written until the program turns logging on.
//! - A log call never panics, never blocks on itself and never returns
//!   an error. What went wrong is counted in [`stats`].
//! - One record is exactly one line. Every string is escaped.
//! - A [`Secret`](crate::Secret) as a field is always `[redacted]`.
//! - With `panic = "abort"`, a panic inside a sink cannot be caught.
//!
//! # Examples
//!
//! A sink of your own, and a logger that writes to it:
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
pub use global::__log;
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
