// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The values a log field can hold.

use core::fmt;
use std::borrow::Cow;

use crate::error::Error;
use crate::secret::{Secret, Wipe};

/// The value of one log field, borrowed for the length of the log call.
///
/// Most code never names this type: the macros turn any [`ToValue`] type
/// into it.
///
/// # Examples
///
/// ```
/// use xbase::log::{ToValue, Value};
///
/// assert!(matches!(8080u16.to_value(), Value::U64(8080)));
/// assert!(matches!("alice".to_value(), Value::Str("alice")));
/// assert!(matches!(None::<i32>.to_value(), Value::Null));
/// ```
#[derive(Clone)]
#[non_exhaustive]
pub enum Value<'a> {
    /// No value. `None` becomes this.
    Null,
    /// A yes or no.
    Bool(bool),
    /// A signed number.
    I64(i64),
    /// An unsigned number.
    U64(u64),
    /// A floating-point number.
    F64(f64),
    /// Text.
    Str(&'a str),
    /// Bytes. Sinks write them as lower-case hex.
    Bytes(&'a [u8]),
    /// Anything that prints with `{}`.
    Display(&'a dyn fmt::Display),
    /// Anything that prints with `{:?}`.
    Debug(&'a dyn fmt::Debug),
    /// An error, with its causes.
    Error(&'a (dyn std::error::Error + 'static)),
    /// A value that must not be written. Sinks write `[redacted]`.
    Redacted,
}

/// Types that can be the value of a log field.
///
/// It is implemented for `bool`, the integer types up to 64 bits, `f32`,
/// `f64`, `char`, `str`, `String`, `Cow<str>`, `Option<T>` (`None` is
/// [`Value::Null`]), references to all of these, [`Error`](crate::Error),
/// [`Secret`](crate::Secret) (always [`Value::Redacted`]), [`Value`]
/// itself, and the wrappers made by [`display`] and [`debug`].
///
/// # Examples
///
/// ```
/// use xbase::Secret;
/// use xbase::log::{ToValue, Value};
///
/// assert!(matches!(true.to_value(), Value::Bool(true)));
/// assert!(matches!((-3i8).to_value(), Value::I64(-3)));
/// assert!(matches!(String::from("x").to_value(), Value::Str("x")));
/// assert!(matches!(Some(1.5f64).to_value(), Value::F64(_)));
///
/// let token = Secret::new(String::from("hunter2"));
/// assert!(matches!(token.to_value(), Value::Redacted));
/// ```
pub trait ToValue {
    /// The value, borrowed from `self`.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{ToValue, Value};
    ///
    /// assert!(matches!(7usize.to_value(), Value::U64(7)));
    /// ```
    fn to_value(&self) -> Value<'_>;
}

impl ToValue for bool {
    fn to_value(&self) -> Value<'_> {
        Value::Bool(*self)
    }
}

impl ToValue for i8 {
    fn to_value(&self) -> Value<'_> {
        Value::I64(i64::from(*self))
    }
}

impl ToValue for i16 {
    fn to_value(&self) -> Value<'_> {
        Value::I64(i64::from(*self))
    }
}

impl ToValue for i32 {
    fn to_value(&self) -> Value<'_> {
        Value::I64(i64::from(*self))
    }
}

impl ToValue for i64 {
    fn to_value(&self) -> Value<'_> {
        Value::I64(*self)
    }
}

impl ToValue for isize {
    fn to_value(&self) -> Value<'_> {
        let fallback = if *self < 0 { i64::MIN } else { i64::MAX };
        Value::I64(i64::try_from(*self).unwrap_or(fallback))
    }
}

impl ToValue for u8 {
    fn to_value(&self) -> Value<'_> {
        Value::U64(u64::from(*self))
    }
}

impl ToValue for u16 {
    fn to_value(&self) -> Value<'_> {
        Value::U64(u64::from(*self))
    }
}

impl ToValue for u32 {
    fn to_value(&self) -> Value<'_> {
        Value::U64(u64::from(*self))
    }
}

impl ToValue for u64 {
    fn to_value(&self) -> Value<'_> {
        Value::U64(*self)
    }
}

impl ToValue for usize {
    fn to_value(&self) -> Value<'_> {
        Value::U64(u64::try_from(*self).unwrap_or(u64::MAX))
    }
}

impl ToValue for f32 {
    fn to_value(&self) -> Value<'_> {
        Value::F64(f64::from(*self))
    }
}

impl ToValue for f64 {
    fn to_value(&self) -> Value<'_> {
        Value::F64(*self)
    }
}

/// A `char` is written as text.
impl ToValue for char {
    fn to_value(&self) -> Value<'_> {
        Value::Display(self)
    }
}

impl ToValue for str {
    fn to_value(&self) -> Value<'_> {
        Value::Str(self)
    }
}

impl ToValue for String {
    fn to_value(&self) -> Value<'_> {
        Value::Str(self)
    }
}

impl ToValue for Cow<'_, str> {
    fn to_value(&self) -> Value<'_> {
        Value::Str(self)
    }
}

/// `None` is [`Value::Null`].
impl<T: ToValue> ToValue for Option<T> {
    fn to_value(&self) -> Value<'_> {
        match self {
            Some(value) => value.to_value(),
            None => Value::Null,
        }
    }
}

impl<T: ToValue + ?Sized> ToValue for &T {
    fn to_value(&self) -> Value<'_> {
        (**self).to_value()
    }
}

/// An error is written with its causes.
impl ToValue for Error {
    fn to_value(&self) -> Value<'_> {
        Value::Error(self)
    }
}

/// Always [`Value::Redacted`], whatever is inside. This cannot be turned
/// off.
impl<T: Wipe> ToValue for Secret<T> {
    fn to_value(&self) -> Value<'_> {
        Value::Redacted
    }
}

impl ToValue for Value<'_> {
    fn to_value(&self) -> Value<'_> {
        self.clone()
    }
}

/// A value that is written with its `Display` text. Made by [`display`].
///
/// # Examples
///
/// ```
/// use xbase::log::{DisplayValue, ToValue, Value, display};
///
/// let addr = std::net::Ipv4Addr::LOCALHOST;
/// let shown: DisplayValue<'_> = display(&addr);
/// assert!(matches!(shown.to_value(), Value::Display(_)));
/// xbase::info!("listening", addr = shown);
/// ```
#[derive(Clone, Copy)]
pub struct DisplayValue<'a>(&'a dyn fmt::Display);

/// A value that is written with its `Debug` text. Made by [`debug`].
///
/// # Examples
///
/// ```
/// use xbase::log::{DebugValue, ToValue, Value, debug};
///
/// let list = vec![1, 2, 3];
/// let shown: DebugValue<'_> = debug(&list);
/// assert!(matches!(shown.to_value(), Value::Debug(_)));
/// xbase::info!("loaded", ids = shown);
/// ```
#[derive(Clone, Copy)]
pub struct DebugValue<'a>(&'a dyn fmt::Debug);

impl ToValue for DisplayValue<'_> {
    fn to_value(&self) -> Value<'_> {
        Value::Display(self.0)
    }
}

impl ToValue for DebugValue<'_> {
    fn to_value(&self) -> Value<'_> {
        Value::Debug(self.0)
    }
}

/// Makes any type that prints with `{}` usable as a log field.
///
/// # Examples
///
/// ```
/// use xbase::log::{ToValue, Value, display};
///
/// let addr = std::net::Ipv4Addr::LOCALHOST;
/// let field = display(&addr);
/// match field.to_value() {
///     Value::Display(shown) => assert_eq!(shown.to_string(), "127.0.0.1"),
///     _ => panic!("not a display value"),
/// }
/// ```
pub fn display<T: fmt::Display>(value: &T) -> DisplayValue<'_> {
    DisplayValue(value)
}

/// Makes any type that prints with `{:?}` usable as a log field.
///
/// # Examples
///
/// ```
/// use xbase::log::{ToValue, Value, debug};
///
/// let list = vec![1, 2, 3];
/// let field = debug(&list);
/// match field.to_value() {
///     Value::Debug(shown) => assert_eq!(format!("{shown:?}"), "[1, 2, 3]"),
///     _ => panic!("not a debug value"),
/// }
/// ```
pub fn debug<T: fmt::Debug>(value: &T) -> DebugValue<'_> {
    DebugValue(value)
}

/// A value that sinks write as `[redacted]`. Use it for one field that
/// must not be shown; for a value that must never be shown, keep it in a
/// [`Secret`](crate::Secret).
///
/// # Examples
///
/// ```
/// use xbase::log::{Value, redacted};
///
/// assert!(matches!(redacted(), Value::Redacted));
/// ```
pub fn redacted() -> Value<'static> {
    Value::Redacted
}

/// One log field: a key and a value.
///
/// # Examples
///
/// ```
/// use xbase::log::{Field, ToValue, Value};
///
/// let field = Field::new("port", 8080u16.to_value());
/// assert_eq!(field.key(), "port");
/// assert!(matches!(field.value(), Value::U64(8080)));
/// ```
#[derive(Clone)]
pub struct Field<'a> {
    key: &'a str,
    value: Value<'a>,
}

impl<'a> Field<'a> {
    /// Makes a field. The key is cleaned by the sinks, not here.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Field, Value};
    ///
    /// let field = Field::new("user", Value::Str("alice"));
    /// assert_eq!(field.key(), "user");
    /// ```
    pub fn new(key: &'a str, value: Value<'a>) -> Field<'a> {
        Field { key, value }
    }

    /// The key, as it was given.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Field, Value};
    ///
    /// assert_eq!(Field::new("user", Value::Null).key(), "user");
    /// ```
    pub fn key(&self) -> &str {
        self.key
    }

    /// The value.
    ///
    /// # Examples
    ///
    /// ```
    /// use xbase::log::{Field, Value};
    ///
    /// assert!(matches!(Field::new("ok", Value::Bool(true)).value(), Value::Bool(true)));
    /// ```
    pub fn value(&self) -> &Value<'a> {
        &self.value
    }
}
