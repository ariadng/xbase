// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Log levels.

use core::fmt;
use core::str::FromStr;

use crate::error::{Error, Result, codes};

/// How important a log record is. `Trace` is the lowest, `Error` the
/// highest.
///
/// # Examples
///
/// ```
/// use xbase::log::Level;
///
/// assert!(Level::Trace < Level::Debug);
/// assert!(Level::Warn < Level::Error);
/// assert_eq!(Level::Warn.as_str(), "WARN");
/// assert_eq!("info".parse::<Level>()?, Level::Info);
/// # Ok::<(), xbase::Error>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// Very fine detail, for following one code path.
    Trace = 1,
    /// Detail for finding a fault.
    Debug = 2,
    /// Normal events worth a line.
    Info = 3,
    /// Something is off, and the program goes on.
    Warn = 4,
    /// Something failed.
    Error = 5,
}

impl Level {
    /// The name in upper case: `TRACE`, `DEBUG`, `INFO`, `WARN`, `ERROR`.
    ///
    /// # Examples
    ///
    /// ```
    /// assert_eq!(xbase::log::Level::Error.as_str(), "ERROR");
    /// ```
    pub const fn as_str(self) -> &'static str {
        match self {
            Level::Trace => "TRACE",
            Level::Debug => "DEBUG",
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }

    /// The level as a number, 1 to 5.
    pub(crate) const fn number(self) -> u8 {
        self as u8
    }
}

/// The same text as [`Level::as_str`]. A width is honoured:
/// `format!("{:5}", Level::Warn)` is `"WARN "`.
impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.as_str())
    }
}

/// The error for text that names no level. It does not repeat the text.
fn invalid_level() -> Error {
    Error::invalid_input(codes::LOG_INVALID_LEVEL, "the text names no log level")
}

/// Reads one of the five names, in any ASCII case. Nothing else: no
/// white space, no other spellings such as `warning`, and not `off`,
/// which only a [`LevelFilter`] can be.
///
/// The error has the code `xbase.log.invalid_level` and does not repeat
/// the text it was given.
///
/// # Examples
///
/// ```
/// use xbase::log::Level;
///
/// assert_eq!("warn".parse::<Level>()?, Level::Warn);
/// assert_eq!("WARN".parse::<Level>()?, Level::Warn);
/// let error = "warning".parse::<Level>().unwrap_err();
/// assert!(error.has_code("xbase.log.invalid_level"));
/// # Ok::<(), xbase::Error>(())
/// ```
impl FromStr for Level {
    type Err = Error;

    fn from_str(text: &str) -> Result<Level> {
        const LEVELS: [Level; 5] = [
            Level::Trace,
            Level::Debug,
            Level::Info,
            Level::Warn,
            Level::Error,
        ];
        LEVELS
            .into_iter()
            .find(|level| text.eq_ignore_ascii_case(level.as_str()))
            .ok_or_else(invalid_level)
    }
}

/// The lowest level a logger lets through, or `Off` for nothing.
///
/// The order is the order of the levels, with `Off` above them all.
///
/// # Examples
///
/// ```
/// use xbase::log::{Level, LevelFilter};
///
/// assert_eq!(LevelFilter::from(Level::Warn), LevelFilter::Warn);
/// assert_eq!("off".parse::<LevelFilter>()?, LevelFilter::Off);
/// assert_eq!("DEBUG".parse::<LevelFilter>()?, LevelFilter::Debug);
/// assert!(LevelFilter::Error < LevelFilter::Off);
/// # Ok::<(), xbase::Error>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LevelFilter {
    /// Everything.
    Trace = 1,
    /// `Debug` and above.
    Debug = 2,
    /// `Info` and above.
    Info = 3,
    /// `Warn` and `Error`.
    Warn = 4,
    /// `Error` only.
    Error = 5,
    /// Nothing.
    Off = 6,
}

impl LevelFilter {
    /// The filter as a number, 1 to 6.
    pub(crate) const fn number(self) -> u8 {
        self as u8
    }

    /// The filter for a number of [`number`](LevelFilter::number). Any
    /// other number is `Off`.
    pub(crate) const fn from_number(number: u8) -> LevelFilter {
        match number {
            1 => LevelFilter::Trace,
            2 => LevelFilter::Debug,
            3 => LevelFilter::Info,
            4 => LevelFilter::Warn,
            5 => LevelFilter::Error,
            _ => LevelFilter::Off,
        }
    }

    /// True when a record of `level` passes this filter.
    pub(crate) const fn passes(self, level: Level) -> bool {
        level.number() >= self.number()
    }
}

impl From<Level> for LevelFilter {
    fn from(level: Level) -> LevelFilter {
        LevelFilter::from_number(level.number())
    }
}

/// Reads one of the five level names or `off`, in any ASCII case. The
/// error is the one of [`Level`].
///
/// # Examples
///
/// ```
/// use xbase::log::LevelFilter;
///
/// assert_eq!("Off".parse::<LevelFilter>()?, LevelFilter::Off);
/// assert_eq!("trace".parse::<LevelFilter>()?, LevelFilter::Trace);
/// assert!("none".parse::<LevelFilter>().is_err());
/// # Ok::<(), xbase::Error>(())
/// ```
impl FromStr for LevelFilter {
    type Err = Error;

    fn from_str(text: &str) -> Result<LevelFilter> {
        if text.eq_ignore_ascii_case("off") {
            return Ok(LevelFilter::Off);
        }
        text.parse::<Level>().map(LevelFilter::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_round_trip() {
        for number in 0..=255u8 {
            let filter = LevelFilter::from_number(number);
            if (1..=6).contains(&number) {
                assert_eq!(filter.number(), number);
            } else {
                assert_eq!(filter, LevelFilter::Off);
            }
        }
    }

    #[test]
    fn filters_pass_their_level_and_above() {
        let levels = [
            Level::Trace,
            Level::Debug,
            Level::Info,
            Level::Warn,
            Level::Error,
        ];
        for level in levels {
            assert!(LevelFilter::from(level).passes(level));
            assert!(LevelFilter::Trace.passes(level));
            assert!(!LevelFilter::Off.passes(level));
            assert_eq!(level.as_str().parse::<Level>().unwrap(), level);
        }
        assert!(LevelFilter::Warn.passes(Level::Error));
        assert!(!LevelFilter::Warn.passes(Level::Info));
    }

    #[test]
    fn unknown_names_are_errors() {
        for text in ["", "warning", " info", "info ", "off", "inf\u{131}"] {
            let error = text.parse::<Level>().unwrap_err();
            assert_eq!(error.code(), "xbase.log.invalid_level");
        }
        assert!("offf".parse::<LevelFilter>().is_err());
    }
}
