// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The six logging macros. They are exported at the crate root.
//!
//! Grammar: `[target: <expr>,] <message> [, <name> = <value>]* [,]`.
//! The message is any value that prints with `{}`. The values are only
//! evaluated when the level is enabled. Every path starts with `$crate`.
//!
//! First form only (package G1 completes and tests them).

/// Logs a record at the level given as the first argument.
///
/// ```
/// xbase::log!(xbase::log::Level::Info, "listening", port = 8080);
/// xbase::log!(target: "audit", xbase::log::Level::Warn, "login failed", tries = 3);
/// ```
#[macro_export]
macro_rules! log {
    (target: $target:expr, $level:expr, $message:expr $(, $key:ident = $value:expr)* $(,)?) => {{
        let level = $level;
        if $crate::log::enabled(level) {
            $crate::log::__log(
                level,
                $target,
                &$message,
                &[$($crate::log::Field::new(
                    ::core::stringify!($key),
                    $crate::log::ToValue::to_value(&$value),
                )),*],
            );
        }
    }};
    ($level:expr, $message:expr $(, $key:ident = $value:expr)* $(,)?) => {
        $crate::log!(target: ::core::module_path!(), $level, $message $(, $key = $value)*)
    };
}

/// Logs a record at the `Trace` level.
///
/// ```
/// xbase::trace!("entering the loop", round = 3);
/// ```
#[macro_export]
macro_rules! trace {
    (target: $target:expr, $($rest:tt)+) => {
        $crate::log!(target: $target, $crate::log::Level::Trace, $($rest)+)
    };
    ($($rest:tt)+) => {
        $crate::log!($crate::log::Level::Trace, $($rest)+)
    };
}

/// Logs a record at the `Debug` level.
///
/// ```
/// xbase::debug!("cache miss", key = "user:7");
/// ```
#[macro_export]
macro_rules! debug {
    (target: $target:expr, $($rest:tt)+) => {
        $crate::log!(target: $target, $crate::log::Level::Debug, $($rest)+)
    };
    ($($rest:tt)+) => {
        $crate::log!($crate::log::Level::Debug, $($rest)+)
    };
}

/// Logs a record at the `Info` level.
///
/// ```
/// xbase::info!("listening", port = 8080);
/// ```
#[macro_export]
macro_rules! info {
    (target: $target:expr, $($rest:tt)+) => {
        $crate::log!(target: $target, $crate::log::Level::Info, $($rest)+)
    };
    ($($rest:tt)+) => {
        $crate::log!($crate::log::Level::Info, $($rest)+)
    };
}

/// Logs a record at the `Warn` level.
///
/// ```
/// xbase::warn!(target: "audit", "login failed", user = "alice", tries = 3);
/// ```
#[macro_export]
macro_rules! warn {
    (target: $target:expr, $($rest:tt)+) => {
        $crate::log!(target: $target, $crate::log::Level::Warn, $($rest)+)
    };
    ($($rest:tt)+) => {
        $crate::log!($crate::log::Level::Warn, $($rest)+)
    };
}

/// Logs a record at the `Error` level.
///
/// ```
/// let cause = xbase::Error::internal("app.db.down", "the database is down");
/// xbase::error!("request failed", error = cause, status = 500);
/// ```
#[macro_export]
macro_rules! error {
    (target: $target:expr, $($rest:tt)+) => {
        $crate::log!(target: $target, $crate::log::Level::Error, $($rest)+)
    };
    ($($rest:tt)+) => {
        $crate::log!($crate::log::Level::Error, $($rest)+)
    };
}
