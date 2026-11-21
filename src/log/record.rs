// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! One log record, as a sink sees it.

use core::fmt;
use std::time::SystemTime;

use super::level::Level;
use super::value::Field;

/// One log record: a level, a target, a message, fields and a time. A
/// [`Sink`](super::Sink) gets it by reference and must not keep it.
///
/// Nothing in a record is escaped or cut. That is the work of the sink.
///
/// # Examples
///
/// ```
/// use xbase::log::{Level, Logger, Record, Sink};
///
/// struct Check;
/// impl Sink for Check {
///     fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
///         assert_eq!(record.level(), Level::Warn);
///         assert_eq!(record.target(), "audit");
///         assert_eq!(record.message().to_string(), "login failed");
///         assert!(record.fields().is_empty());
///         assert!(record.time() > std::time::UNIX_EPOCH);
///         Ok(())
///     }
/// }
///
/// Logger::new(Check).log(Level::Warn, "audit", &"login failed", &[]);
/// assert_eq!(xbase::log::stats().sink_panics, 0);
/// ```
pub struct Record<'a> {
    level: Level,
    target: &'a str,
    message: &'a dyn fmt::Display,
    fields: &'a [Field<'a>],
    time: SystemTime,
}

impl<'a> Record<'a> {
    /// Makes a record. Only the logger does this.
    pub(crate) fn new(
        level: Level,
        target: &'a str,
        message: &'a dyn fmt::Display,
        fields: &'a [Field<'a>],
        time: SystemTime,
    ) -> Record<'a> {
        Record {
            level,
            target,
            message,
            fields,
            time,
        }
    }

    /// The level of the record.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Field, Level, Logger, Record, Sink, Value};
    ///
    /// struct Check;
    /// impl Sink for Check {
    ///     fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
    ///         assert_eq!(record.level(), Level::Warn);
    ///         Ok(())
    ///     }
    /// }
    ///
    /// let fields = [Field::new("tries", Value::U64(3))];
    /// Logger::new(Check).log(Level::Warn, "audit", &"login failed", &fields);
    /// assert_eq!(xbase::log::stats().sink_panics, 0);
    /// ```
    pub fn level(&self) -> Level {
        self.level
    }

    /// The target: which part of the program logged. The macros use the
    /// module path unless told otherwise.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Field, Level, Logger, Record, Sink, Value};
    ///
    /// struct Check;
    /// impl Sink for Check {
    ///     fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
    ///         assert_eq!(record.target(), "audit");
    ///         Ok(())
    ///     }
    /// }
    ///
    /// let fields = [Field::new("tries", Value::U64(3))];
    /// Logger::new(Check).log(Level::Warn, "audit", &"login failed", &fields);
    /// assert_eq!(xbase::log::stats().sink_panics, 0);
    /// ```
    pub fn target(&self) -> &str {
        self.target
    }

    /// The message. It is formatted when it is written, not before.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Field, Level, Logger, Record, Sink, Value};
    ///
    /// struct Check;
    /// impl Sink for Check {
    ///     fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
    ///         assert_eq!(record.message().to_string(), "login failed");
    ///         Ok(())
    ///     }
    /// }
    ///
    /// let fields = [Field::new("tries", Value::U64(3))];
    /// Logger::new(Check).log(Level::Warn, "audit", &"login failed", &fields);
    /// assert_eq!(xbase::log::stats().sink_panics, 0);
    /// ```
    pub fn message(&self) -> &dyn fmt::Display {
        self.message
    }

    /// The fields, in the order they were given.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Field, Level, Logger, Record, Sink, Value};
    ///
    /// struct Check;
    /// impl Sink for Check {
    ///     fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
    ///         assert_eq!(record.fields().len(), 1);
    ///         assert_eq!(record.fields()[0].key(), "tries");
    ///         assert!(matches!(record.fields()[0].value(), Value::U64(3)));
    ///         Ok(())
    ///     }
    /// }
    ///
    /// let fields = [Field::new("tries", Value::U64(3))];
    /// Logger::new(Check).log(Level::Warn, "audit", &"login failed", &fields);
    /// assert_eq!(xbase::log::stats().sink_panics, 0);
    /// ```
    pub fn fields(&self) -> &[Field<'a>] {
        self.fields
    }

    /// When the record was made: the clock of the system, read once per
    /// record. A sink that was given a clock of its own prints that one.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Field, Level, Logger, Record, Sink, Value};
    ///
    /// struct Check;
    /// impl Sink for Check {
    ///     fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
    ///         assert!(record.time() > std::time::UNIX_EPOCH);
    ///         Ok(())
    ///     }
    /// }
    ///
    /// let fields = [Field::new("tries", Value::U64(3))];
    /// Logger::new(Check).log(Level::Warn, "audit", &"login failed", &fields);
    /// assert_eq!(xbase::log::stats().sink_panics, 0);
    /// ```
    pub fn time(&self) -> SystemTime {
        self.time
    }
}
