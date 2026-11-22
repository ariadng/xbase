// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The six logging macros. They are exported at the crate root.
//!
//! Grammar: `[target: <expr>,] <message> [, <name> = <value>]* [,]`.
//! `log!` takes the level before the message. The message is any value
//! that prints with `{}`. The target, the message and the values are
//! only evaluated when the level is enabled. Every path starts with
//! `$crate` or `::core` (the text type is `::core::primitive::str`), so
//! the macros work in any module, whatever names it has of its own:
//! types named `str`, `String`, `Option` or `Result`, macros named
//! `format_args` or `module_path`, modules named `core` or `std`. The
//! one local name of the expansion is `__xbase_log_level`.
//!
//! The expressions of a call (the level, the target, the message, the
//! values) and the `to_value` of each value run in the code of the
//! caller, before the record is handed over. A panic in one of them is
//! a panic of the caller, like in any other expression. What runs
//! later, inside the log call (the `Display` of the message and of the
//! values, the sink), is caught.

/// Logs a record at the level given as the first argument.
///
/// The form is `log!([target: <text>,] <level>, <message> [, <name> = <value>]* [,])`.
///
/// - The **message** is any value that prints with `{}`: a text, a
///   `String`, `format_args!(..)`. It is not a format string: put data
///   in fields, not into the message.
/// - Each **field** is a name and a value of a type with
///   [`ToValue`](crate::log::ToValue). Use
///   [`display`](crate::log::display) or [`debug`](crate::log::debug)
///   for other types. A [`Secret`](crate::Secret) is always written as
///   `[redacted]`. A raw name such as `r#type` gives the key `type`.
/// - The **target** says which part of the program logged. Without
///   `target:` it is the path of the module the call is in.
///
/// The level is evaluated once. The target, the message and the values
/// are evaluated only when the level is enabled, and borrowed, never
/// moved. The call is an expression of type `()`; it cannot fail and it
/// cannot panic.
///
/// # Examples
///
/// ```
/// use xbase::log::Level;
///
/// let name = String::from("alice");
/// xbase::log!(Level::Info, "listening", port = 8080);
/// xbase::log!(target: "audit", Level::Warn, "login failed", user = name, tries = 3,);
/// xbase::log!(Level::Debug, format_args!("took {} ms", 12));
/// assert_eq!(name, "alice"); // borrowed, not moved
/// ```
#[macro_export]
macro_rules! log {
    (target: $target:expr, $level:expr, $message:expr $(, $key:ident = $value:expr)* $(,)?) => {{
        // The one name a macro brings in. A name in a `let` is a
        // pattern, and a constant, a static or a unit struct of the
        // caller with the same name would be matched in its place:
        // hygiene covers local names only. So the name is one that
        // nobody else has.
        let __xbase_log_level: $crate::log::Level = $level;
        if $crate::log::__enabled(__xbase_log_level) {
            $crate::log::__log(
                __xbase_log_level,
                ::core::convert::AsRef::<::core::primitive::str>::as_ref(&$target),
                &$message,
                &[$($crate::log::Field::new(
                    $crate::log::__key(::core::stringify!($key)),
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
/// The form is `trace!([target: <text>,] <message> [, <name> = <value>]* [,])`.
/// See [`log!`](crate::log!) for the rules.
///
/// # Examples
///
/// ```
/// xbase::trace!("entering the loop", round = 3);
/// xbase::trace!(target: "wire", "bytes read", count = 512usize);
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
/// The form is `debug!([target: <text>,] <message> [, <name> = <value>]* [,])`.
/// See [`log!`](crate::log!) for the rules.
///
/// # Examples
///
/// ```
/// xbase::debug!("cache miss", key = "user:7");
/// xbase::debug!(format_args!("took {} ms", 12));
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
/// The form is `info!([target: <text>,] <message> [, <name> = <value>]* [,])`.
/// See [`log!`](crate::log!) for the rules.
///
/// # Examples
///
/// ```
/// let addr = std::net::Ipv4Addr::LOCALHOST;
/// xbase::info!("listening", port = 8080, addr = xbase::log::display(&addr));
/// xbase::info!("ready");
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
/// The form is `warn!([target: <text>,] <message> [, <name> = <value>]* [,])`.
/// See [`log!`](crate::log!) for the rules.
///
/// # Examples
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
/// The form is `error!([target: <text>,] <message> [, <name> = <value>]* [,])`.
/// See [`log!`](crate::log!) for the rules.
///
/// # Examples
///
/// ```
/// let cause = xbase::Error::internal("app.db.down", "the database is down");
/// let token = xbase::Secret::new(String::from("hunter2"));
/// xbase::error!("request failed", error = cause, status = 500, token = token);
/// // `token` is written as [redacted], whatever the sink is told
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
