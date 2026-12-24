// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The whole public surface of xbase, pinned.
//!
//! Three things work together here.
//!
//! 1. **One compile-time use of every public item**, with its full
//!    signature where the language lets a test write one down
//!    (`let _: fn(&[u8]) -> Result<String> = hex::encode;`). Removing an
//!    item, renaming it or changing a parameter or a result type stops
//!    this file from compiling.
//! 2. **[`ENTRY_POINTS`]**: the name of everything that runs code of
//!    xbase when a program calls it (functions, methods, macros, and the
//!    trait impls that are written by hand). `tests/never_panic.rs`
//!    reads this list from this file and fails when one of the names has
//!    no never-panic entry.
//! 3. **A count of the declarations in `src/`** (`the_sources_declare_
//!    what_is_listed_here`). No tool can list the public items of a
//!    crate without a dependency or an unstable compiler flag, so the
//!    test counts, file by file, the lines that declare something
//!    public and the `impl` blocks. A new public item changes a count;
//!    the test then says which file, and the item is added here.
//!
//! How the list was made complete: it was written from the API sketch of
//! the proposal (section 3), then compared by hand, line by line, with
//! the list that rustdoc gives for the crate as JSON (every module,
//! type, variant, field, constant, function, method, trait impl and
//! macro, hidden items included). That rustdoc output needs an unstable
//! flag, so it is not part of the test run; the count in point 3 is what
//! guards the list between two such comparisons.

use std::borrow::Cow;
use std::fmt;
use std::hash::Hash;
use std::str::FromStr;
use std::time::SystemTime;

use xbase::error::{Chain, codes};
use xbase::log::{
    DebugValue, DisplayValue, Field, FlushGuard, JsonSink, Level, LevelFilter, Logger, MemorySink,
    Record, ScopeGuard, Sink, Stats, TextSink, ToValue, Value,
};
use xbase::ulid::UlidGenerator;
use xbase::uuid::{UuidV7Generator, Variant, Version};
use xbase::{
    Attr, Context, Error, ErrorKind, Report, Result, Secret, Ulid, Uuid, Wipe, base32, base64, ct,
    hex, random,
};

// ---------------------------------------------------------------------
// The entry points
// ---------------------------------------------------------------------

/// Everything that runs code of xbase when it is called. A function is
/// `module::name`, a method `Type::name`, a macro `name!`, a trait impl
/// `Type: Trait`.
///
/// Derived impls of `Clone`, `Copy`, `PartialEq`, `Eq`, `PartialOrd`,
/// `Ord` and `Hash` on plain data are not in this list: they hold no
/// code of xbase. They are pinned in `trait_impls` below and in
/// `tests/send_sync.rs`.
///
/// `tests/never_panic.rs` reads the lines between the two markers.
// >>> ENTRY POINTS
const ENTRY_POINTS: &[&str] = &[
    // error
    "Error::new",
    "Error::invalid_input",
    "Error::invalid_argument",
    "Error::out_of_range",
    "Error::unsupported",
    "Error::internal",
    "Error::kind",
    "Error::code",
    "Error::message",
    "Error::is",
    "Error::has_code",
    "Error::context",
    "Error::with_source",
    "Error::with_attr",
    "Error::contexts",
    "Error::attr",
    "Error::attrs",
    "Error::position",
    "Error::chain",
    "Error::root_cause",
    "Error::find_source",
    "Error::report",
    "ErrorKind::as_str",
    "error::echo",
    "error::is_valid_code",
    "Error: Display",
    "Error: Debug",
    "Error: Clone",
    "Error: Drop",
    "Error: std::error::Error",
    "Error: From<std::io::Error>",
    "Error: From<std::fmt::Error>",
    "Error: From<std::str::Utf8Error>",
    "Error: From<std::string::FromUtf8Error>",
    "Error: From<std::num::ParseIntError>",
    "Error: From<std::num::ParseFloatError>",
    "Error: From<std::num::TryFromIntError>",
    "Error: From<std::time::SystemTimeError>",
    "Error: From<std::char::ParseCharError>",
    "Error: From<std::net::AddrParseError>",
    "Error: From<std::collections::TryReserveError>",
    "ErrorKind: Display",
    "Report: Display",
    "Report: Debug",
    "Chain: Iterator",
    "Chain: Debug",
    "Attr: From<integers, bool, text>",
    "Result: Context",
    // ct, secret
    "ct::eq",
    "Secret::new",
    "Secret::expose",
    "Secret::expose_mut",
    "Secret::eq_ct",
    "Secret: From<T>",
    "Secret: Clone",
    "Secret: Debug",
    "Secret: Drop",
    "Wipe::wipe",
    // hex
    "hex::encode",
    "hex::encode_upper",
    "hex::decode",
    "hex::encoded_len",
    "hex::decoded_len",
    "hex::display",
    "Hex::encode",
    "Hex::encode_into",
    "Hex::decode",
    "Hex::decode_into",
    "hex::Display: Display",
    "hex::Display: Debug",
    // base64
    "base64::encode",
    "base64::decode",
    "Base64::decode_padding",
    "Base64::ignore_whitespace",
    "Base64::encode",
    "Base64::encode_into",
    "Base64::encoded_len",
    "Base64::decode",
    "Base64::decode_into",
    "Base64::decoded_len_max",
    // base32
    "base32::encode",
    "base32::decode",
    "Base32::decode_padding",
    "Base32::ignore_case",
    "Base32::ignore_whitespace",
    "Base32::encode",
    "Base32::encode_into",
    "Base32::encoded_len",
    "Base32::decode",
    "Base32::decode_into",
    "Base32::decoded_len_max",
    // random
    "random::ready",
    "random::fill",
    "random::bytes",
    "random::array",
    "random::u8",
    "random::u16",
    "random::u32",
    "random::u64",
    "random::u128",
    "random::bool",
    "random::f64",
    "random::below",
    "random::between",
    "random::between_i64",
    "random::shuffle",
    "random::choose",
    "random::token",
    "random::token_hex",
    // uuid
    "Uuid::v4",
    "Uuid::v7",
    "Uuid::v4_from_bytes",
    "Uuid::v7_from_parts",
    "Uuid::v8_from_bytes",
    "Uuid::from_bytes",
    "Uuid::from_slice",
    "Uuid::from_u128",
    "Uuid::as_bytes",
    "Uuid::to_bytes",
    "Uuid::to_u128",
    "Uuid::parse",
    "Uuid::parse_lenient",
    "Uuid::parse_bytes",
    "Uuid::version",
    "Uuid::version_number",
    "Uuid::variant",
    "Uuid::is_nil",
    "Uuid::is_max",
    "Uuid::unix_millis",
    "Uuid::gregorian_ticks",
    "Uuid::clock_sequence",
    "Uuid::node",
    "Uuid::to_simple",
    "Uuid::to_urn",
    "Uuid::to_upper",
    "Uuid::encode_into",
    "Uuid: Display",
    "Uuid: Debug",
    "Uuid: FromStr",
    "Uuid: TryFrom<&str>",
    "Uuid: TryFrom<&[u8]>",
    "Uuid: From<[u8; 16]>",
    "Uuid: From<u128>",
    "Uuid: From<Ulid>",
    "Uuid: Into<[u8; 16]>",
    "Uuid: Into<u128>",
    "Uuid: AsRef<[u8]>",
    "Uuid: Default",
    "UuidV7Generator::new",
    "UuidV7Generator::next",
    "UuidV7Generator::next_from_parts",
    "UuidV7Generator: Debug",
    "UuidV7Generator: Default",
    // ulid
    "Ulid::new",
    "Ulid::monotonic",
    "Ulid::from_parts",
    "Ulid::from_u128",
    "Ulid::from_bytes",
    "Ulid::to_u128",
    "Ulid::to_bytes",
    "Ulid::unix_millis",
    "Ulid::random",
    "Ulid::parse",
    "Ulid::parse_lenient",
    "Ulid::parse_bytes",
    "Ulid::encode_into",
    "Ulid: Display",
    "Ulid: Debug",
    "Ulid: FromStr",
    "Ulid: TryFrom<&str>",
    "Ulid: From<[u8; 16]>",
    "Ulid: From<u128>",
    "Ulid: From<Uuid>",
    "Ulid: Into<[u8; 16]>",
    "Ulid: Into<u128>",
    "Ulid: Default",
    "UlidGenerator::new",
    "UlidGenerator::next",
    "UlidGenerator::next_from_parts",
    "UlidGenerator: Debug",
    "UlidGenerator: Default",
    // log: levels and values
    "Level::as_str",
    "Level: Display",
    "Level: FromStr",
    "LevelFilter: FromStr",
    "LevelFilter: From<Level>",
    "log::display",
    "log::debug",
    "log::redacted",
    "DisplayValue::into_value",
    "DebugValue::into_value",
    "Value: From<DisplayValue>",
    "Value: From<DebugValue>",
    "ToValue::to_value",
    "Field::new",
    "Field::key",
    "Field::value",
    "Record::level",
    "Record::target",
    "Record::message",
    "Record::fields",
    "Record::time",
    // log: loggers and sinks
    "Logger::new",
    "Logger::with_level",
    "Logger::level",
    "Logger::set_level",
    "Logger::enabled",
    "Logger::log",
    "Logger::flush",
    "Logger: Clone",
    "TextSink::stderr",
    "TextSink::stdout",
    "TextSink::new",
    "TextSink::timestamps",
    "TextSink::clock",
    "TextSink::redact_keys",
    "TextSink::default_redaction",
    "TextSink::max_value_bytes",
    "TextSink: Sink",
    "JsonSink::stderr",
    "JsonSink::stdout",
    "JsonSink::new",
    "JsonSink::timestamps",
    "JsonSink::clock",
    "JsonSink::redact_keys",
    "JsonSink::default_redaction",
    "JsonSink::max_value_bytes",
    "JsonSink: Sink",
    "MemorySink::text",
    "MemorySink::json",
    "MemorySink::lines",
    "MemorySink::clear",
    "MemorySink: Sink",
    // log: the logger of the program and of the thread
    "log::init",
    "log::init_json",
    "log::set_logger",
    "log::clear_logger",
    "log::logger",
    "log::set_level",
    "log::level",
    "log::enabled",
    "log::flush",
    "log::flush_guard",
    "log::stats",
    "log::scoped",
    "FlushGuard: Drop",
    "FlushGuard: Debug",
    "ScopeGuard: Drop",
    "ScopeGuard: Debug",
    "log::__enabled",
    "log::__key",
    "log::__log",
    // macros
    "log!",
    "trace!",
    "debug!",
    "info!",
    "warn!",
    "error!",
];
// <<< ENTRY POINTS

#[test]
fn the_entry_points_are_listed_once() {
    let mut sorted = ENTRY_POINTS.to_vec();
    sorted.sort_unstable();
    for pair in sorted.windows(2) {
        assert_ne!(pair[0], pair[1], "listed twice");
    }
    // 181 functions and methods (the number rustdoc gives), 6 macros,
    // 1 trait method that programs call directly (`Wipe::wipe`) and 1
    // more (`ToValue::to_value`), and the trait impls.
    let callable = ENTRY_POINTS
        .iter()
        .filter(|name| !name.contains(": ") && !name.ends_with('!'))
        .count();
    assert_eq!(callable, 181 + 2, "functions and methods");
    let macros = ENTRY_POINTS.iter().filter(|n| n.ends_with('!')).count();
    assert_eq!(macros, 6);
}

// ---------------------------------------------------------------------
// Helpers for the compile-time uses
// ---------------------------------------------------------------------

fn implements_display<T: fmt::Display + ?Sized>() {}
fn implements_debug<T: fmt::Debug + ?Sized>() {}
fn implements_clone<T: Clone>() {}
fn implements_copy<T: Copy>() {}
fn implements_eq<T: PartialEq + Eq>() {}
fn implements_partial_eq<T: PartialEq>() {}
fn implements_ord<T: PartialOrd + Ord>() {}
fn implements_hash<T: Hash>() {}
fn implements_default<T: Default>() {}
fn implements_from<T: From<U>, U>() {}
fn implements_from_str<T: FromStr<Err = Error>>() {}
fn implements_try_from<T: TryFrom<U, Error = Error>, U>() {}
fn implements_to_value<T: ToValue + ?Sized>() {}
fn implements_wipe<T: Wipe>() {}
fn implements_sink<T: Sink>() {}
fn implements_std_error<T: std::error::Error>() {}

// ---------------------------------------------------------------------
// The crate root
// ---------------------------------------------------------------------

#[test]
fn the_crate_root() {
    let version: &str = xbase::VERSION;
    assert_eq!(version, env!("CARGO_PKG_VERSION"));
    assert_eq!(version, "2026.12.0");

    // The re-exports at the root are the same types as in their modules.
    let _: fn(xbase::Error) -> xbase::error::Error = |e| e;
    let _: fn(xbase::ErrorKind) -> xbase::error::ErrorKind = |k| k;
    let _: fn(xbase::Attr) -> xbase::error::Attr = |a| a;
    let _: fn(xbase::Report<'_>) -> xbase::error::Report<'_> = |r| r;
    let _: fn(xbase::Result<u8>) -> xbase::error::Result<u8> = |r| r;
    let _: fn(xbase::Result<u8, u16>) -> std::result::Result<u8, u16> = |r| r;
    let _: fn(xbase::Uuid) -> xbase::uuid::Uuid = |u| u;
    let _: fn(xbase::Ulid) -> xbase::ulid::Ulid = |u| u;
    let _: fn(base64::Padding) -> base32::Padding = |p| p;
    fn same_context<T, R: xbase::Context<T> + xbase::error::Context<T>>() {}
    same_context::<u8, Result<u8>>();
    fn same_wipe<T: xbase::Wipe>() {}
    same_wipe::<Vec<u8>>();
    let _: Option<xbase::Secret<String>> = None;
}

// ---------------------------------------------------------------------
// error
// ---------------------------------------------------------------------

#[test]
fn error_type() {
    type New = fn(ErrorKind, &'static str, &'static str) -> Error;
    type Short = fn(&'static str, &'static str) -> Error;
    let _: New = Error::new;
    let _: fn(ErrorKind, &'static str, String) -> Error = Error::new;
    let _: fn(ErrorKind, &'static str, Cow<'static, str>) -> Error = Error::new;
    let _: Short = Error::invalid_input;
    let _: Short = Error::invalid_argument;
    let _: Short = Error::out_of_range;
    let _: Short = Error::unsupported;
    let _: Short = Error::internal;
    let _: fn(&'static str, String) -> Error = Error::internal;

    let _: fn(&Error) -> ErrorKind = Error::kind;
    let _: fn(&Error) -> &'static str = Error::code;
    let _: for<'a> fn(&'a Error) -> &'a str = Error::message;
    let _: fn(&Error, ErrorKind) -> bool = Error::is;
    let _: fn(&Error, &str) -> bool = Error::has_code;

    let _: fn(Error, &'static str) -> Error = Error::context;
    let _: fn(Error, String) -> Error = Error::context;
    let _: fn(Error, std::io::Error) -> Error = Error::with_source;
    let _: fn(Error, Error) -> Error = Error::with_source;
    let _: fn(Error, &'static str, u64) -> Error = Error::with_attr;
    let _: fn(Error, &'static str, Attr) -> Error = Error::with_attr;

    fn contexts(error: &Error) -> impl Iterator<Item = &str> {
        error.contexts()
    }
    fn attrs(error: &Error) -> impl Iterator<Item = (&'static str, &Attr)> {
        error.attrs()
    }
    let _ = (contexts, attrs);
    let _: for<'a> fn(&'a Error, &str) -> Option<&'a Attr> = Error::attr;
    let _: fn(&Error) -> Option<u64> = Error::position;
    let _: for<'a> fn(&'a Error) -> Chain<'a> = Error::chain;
    let _: for<'a> fn(&'a Error) -> &'a (dyn std::error::Error + 'static) = Error::root_cause;
    let _: for<'a> fn(&'a Error) -> Option<&'a std::io::Error> =
        Error::find_source::<std::io::Error>;
    let _: for<'a> fn(&'a Error) -> Report<'a> = Error::report;

    implements_clone::<Error>();
    implements_display::<Error>();
    implements_debug::<Error>();
    implements_std_error::<Error>();
    implements_to_value::<Error>();

    implements_from::<Error, std::io::Error>();
    implements_from::<Error, std::fmt::Error>();
    implements_from::<Error, std::str::Utf8Error>();
    implements_from::<Error, std::string::FromUtf8Error>();
    implements_from::<Error, std::num::ParseIntError>();
    implements_from::<Error, std::num::ParseFloatError>();
    implements_from::<Error, std::num::TryFromIntError>();
    implements_from::<Error, std::time::SystemTimeError>();
    implements_from::<Error, std::char::ParseCharError>();
    implements_from::<Error, std::net::AddrParseError>();
    implements_from::<Error, std::collections::TryReserveError>();

    // `must_use` on the three builders: the result is used here, and
    // `#![deny(unused_must_use)]` in the library covers its own code.
    let error = Error::new(ErrorKind::Other, "app.a.b", "m")
        .context("c")
        .with_attr("n", 1u8)
        .with_source(std::fmt::Error);
    assert_eq!(error.code(), "app.a.b");
}

#[test]
fn error_kind_attr_report_chain_context() {
    // Every variant by name. Both enums are `#[non_exhaustive]`, so a
    // match from outside needs a wildcard arm and cannot see a new one;
    // the count of declarations (at the end of this file) does.
    let kinds = [
        (ErrorKind::InvalidInput, "invalid_input"),
        (ErrorKind::InvalidArgument, "invalid_argument"),
        (ErrorKind::OutOfRange, "out_of_range"),
        (ErrorKind::LimitExceeded, "limit_exceeded"),
        (ErrorKind::NotFound, "not_found"),
        (ErrorKind::AlreadyExists, "already_exists"),
        (ErrorKind::PermissionDenied, "permission_denied"),
        (ErrorKind::Unsupported, "unsupported"),
        (ErrorKind::Unavailable, "unavailable"),
        (ErrorKind::Timeout, "timeout"),
        (ErrorKind::Io, "io"),
        (ErrorKind::Exhausted, "exhausted"),
        (ErrorKind::OutOfMemory, "out_of_memory"),
        (ErrorKind::Cancelled, "cancelled"),
        (ErrorKind::Internal, "internal"),
        (ErrorKind::Other, "other"),
    ];
    for (kind, text) in kinds {
        assert_eq!(kind.as_str(), text);
        assert_eq!(kind.to_string(), text);
    }
    const AS_STR: &str = ErrorKind::Io.as_str();
    assert_eq!(AS_STR, "io");
    let _: fn(ErrorKind) -> &'static str = ErrorKind::as_str;
    implements_debug::<ErrorKind>();
    implements_copy::<ErrorKind>();
    implements_eq::<ErrorKind>();
    implements_hash::<ErrorKind>();
    implements_display::<ErrorKind>();

    let _ = [
        Attr::U64(1),
        Attr::I64(-1),
        Attr::Bool(true),
        Attr::Str(Cow::Borrowed("text")),
    ];
    implements_debug::<Attr>();
    implements_clone::<Attr>();
    implements_partial_eq::<Attr>();
    implements_from::<Attr, u8>();
    implements_from::<Attr, u16>();
    implements_from::<Attr, u32>();
    implements_from::<Attr, u64>();
    implements_from::<Attr, usize>();
    implements_from::<Attr, i8>();
    implements_from::<Attr, i16>();
    implements_from::<Attr, i32>();
    implements_from::<Attr, i64>();
    implements_from::<Attr, isize>();
    implements_from::<Attr, bool>();
    implements_from::<Attr, &'static str>();
    implements_from::<Attr, String>();

    implements_copy::<Report<'static>>();
    implements_display::<Report<'static>>();
    implements_debug::<Report<'static>>();

    implements_clone::<Chain<'static>>();
    implements_debug::<Chain<'static>>();
    fn chain_items<'a>(
        chain: Chain<'a>,
    ) -> impl Iterator<Item = &'a (dyn std::error::Error + 'static)> {
        chain
    }
    let _ = chain_items;

    // `Context`, for a `Result` with any error that converts.
    let _: fn(Result<u8>, &'static str) -> Result<u8> = Context::context;
    let _: fn(std::result::Result<u8, std::io::Error>, String) -> Result<u8> = Context::context;
    type Lazy = fn() -> String;
    type FmtResult = std::result::Result<u8, std::fmt::Error>;
    let _: fn(FmtResult, Lazy) -> Result<u8> = Context::with_context;

    let _: fn(&str) -> String = xbase::error::echo;
    let _: fn(&str) -> bool = xbase::error::is_valid_code;
}

#[test]
fn error_codes() {
    // The texts are pinned in `tests/error_codes.rs`; this pins the names.
    let named: [&'static str; 42] = [
        codes::ERROR_BAD_CODE,
        codes::ALLOC_FAILED,
        codes::ENCODING_TOO_LONG,
        codes::ENCODING_BUFFER_TOO_SMALL,
        codes::HEX_ODD_LENGTH,
        codes::HEX_INVALID_CHAR,
        codes::BASE64_INVALID_LENGTH,
        codes::BASE64_INVALID_CHAR,
        codes::BASE64_INVALID_PADDING,
        codes::BASE64_TRAILING_BITS,
        codes::BASE32_INVALID_LENGTH,
        codes::BASE32_INVALID_CHAR,
        codes::BASE32_INVALID_PADDING,
        codes::BASE32_TRAILING_BITS,
        codes::RANDOM_UNSUPPORTED,
        codes::RANDOM_UNAVAILABLE,
        codes::RANDOM_NOT_A_DEVICE,
        codes::RANDOM_READ_FAILED,
        codes::RANDOM_EMPTY_RANGE,
        codes::CLOCK_BEFORE_EPOCH,
        codes::CLOCK_TOO_FAR,
        codes::UUID_INVALID_LENGTH,
        codes::UUID_INVALID_CHAR,
        codes::UUID_INVALID_FORMAT,
        codes::UUID_EXHAUSTED,
        codes::ULID_INVALID_LENGTH,
        codes::ULID_INVALID_CHAR,
        codes::ULID_OVERFLOW,
        codes::ULID_INVALID_PARTS,
        codes::ULID_EXHAUSTED,
        codes::LOG_INVALID_LEVEL,
        codes::INTERNAL,
        codes::STD_IO,
        codes::STD_FMT,
        codes::STD_UTF8,
        codes::STD_PARSE_INT,
        codes::STD_PARSE_FLOAT,
        codes::STD_PARSE_CHAR,
        codes::STD_INT_CONVERSION,
        codes::STD_TIME,
        codes::STD_ADDR_PARSE,
        codes::STD_ALLOC,
    ];
    let all: &'static [&'static str] = codes::ALL;
    assert_eq!(all.len(), named.len());
    for code in named {
        assert!(all.contains(&code), "{code} is not in ALL");
    }
    // The module is reachable by both of its paths.
    assert_eq!(xbase::error::codes::INTERNAL, codes::INTERNAL);
}

// ---------------------------------------------------------------------
// ct, secret
// ---------------------------------------------------------------------

#[test]
fn ct_and_secret() {
    let _: fn(&[u8], &[u8]) -> bool = ct::eq;

    let _: fn(Vec<u8>) -> Secret<Vec<u8>> = Secret::new;
    let _: for<'a> fn(&'a Secret<String>) -> &'a String = Secret::expose;
    let _: for<'a> fn(&'a mut Secret<String>) -> &'a mut String = Secret::expose_mut;
    type Bytes = Secret<Vec<u8>>;
    type Key = Secret<[u8; 32]>;
    let _: fn(&Bytes, &Bytes) -> bool = Secret::eq_ct;
    let _: fn(&Key, &Key) -> bool = Secret::eq_ct;
    implements_from::<Secret<Vec<u8>>, Vec<u8>>();
    implements_clone::<Secret<Vec<u8>>>();
    implements_debug::<Secret<Vec<u8>>>();
    implements_to_value::<Secret<String>>();
    assert!(std::mem::needs_drop::<Secret<u8>>());

    let _: fn(&mut Vec<u8>) = Wipe::wipe;
    implements_wipe::<Vec<u8>>();
    implements_wipe::<String>();
    implements_wipe::<Box<[u8]>>();
    implements_wipe::<[u8; 0]>();
    implements_wipe::<[u8; 32]>();
    implements_wipe::<[u8; 4096]>();
    implements_wipe::<u8>();
    implements_wipe::<u16>();
    implements_wipe::<u32>();
    implements_wipe::<u64>();
    implements_wipe::<u128>();
}

// ---------------------------------------------------------------------
// hex, base64, base32
// ---------------------------------------------------------------------

type EncodeInto<C> = for<'a> fn(&C, &[u8], &'a mut [u8]) -> Result<&'a str>;
type DecodeInto<C> = for<'a> fn(&C, &[u8], &'a mut [u8]) -> Result<&'a [u8]>;

#[test]
fn hex_module() {
    use hex::Hex;
    let _: [Hex; 3] = [hex::LOWER, hex::UPPER, hex::ANY_CASE];
    const _LOWER: Hex = hex::LOWER;
    let _: fn(&Hex, &'static [u8]) -> Result<String> = Hex::encode;
    let _: fn(&Hex, Vec<u8>) -> Result<String> = Hex::encode;
    let _: EncodeInto<Hex> = Hex::encode_into;
    let _: fn(&Hex, &'static str) -> Result<Vec<u8>> = Hex::decode;
    let _: fn(&Hex, &'static [u8]) -> Result<Vec<u8>> = Hex::decode;
    let _: DecodeInto<Hex> = Hex::decode_into;

    let _: fn(&'static [u8]) -> Result<String> = hex::encode;
    let _: fn(&'static str) -> Result<String> = hex::encode;
    let _: fn([u8; 4]) -> Result<String> = hex::encode_upper;
    let _: fn(&'static str) -> Result<Vec<u8>> = hex::decode;
    let _: fn(String) -> Result<Vec<u8>> = hex::decode;
    let _: fn(usize) -> Result<usize> = hex::encoded_len;
    let _: fn(usize) -> Result<usize> = hex::decoded_len;
    let _: for<'a> fn(&'a [u8]) -> hex::Display<'a> = hex::display;

    implements_debug::<Hex>();
    implements_copy::<Hex>();
    implements_eq::<Hex>();
    implements_display::<hex::Display<'static>>();
    implements_debug::<hex::Display<'static>>();
    implements_copy::<hex::Display<'static>>();
}

#[test]
fn padding() {
    use base64::Padding;
    let _ = [Padding::Required, Padding::Forbidden, Padding::Optional];
    implements_debug::<Padding>();
    implements_copy::<Padding>();
    implements_eq::<Padding>();
}

#[test]
fn base64_module() {
    use base64::{Base64, Padding};
    let _: [Base64; 4] = [
        base64::STANDARD,
        base64::STANDARD_NO_PAD,
        base64::URL_SAFE,
        base64::URL_SAFE_NO_PAD,
    ];
    // The two option methods are `const fn`.
    const _OPTIONS: Base64 = base64::STANDARD
        .decode_padding(Padding::Optional)
        .ignore_whitespace(true);
    let _: fn(Base64, Padding) -> Base64 = Base64::decode_padding;
    let _: fn(Base64, bool) -> Base64 = Base64::ignore_whitespace;
    let _: fn(&Base64, &'static [u8]) -> Result<String> = Base64::encode;
    let _: fn(&Base64, &'static str) -> Result<String> = Base64::encode;
    let _: EncodeInto<Base64> = Base64::encode_into;
    let _: fn(&Base64, usize) -> Result<usize> = Base64::encoded_len;
    let _: fn(&Base64, &'static str) -> Result<Vec<u8>> = Base64::decode;
    let _: fn(&Base64, &'static [u8]) -> Result<Vec<u8>> = Base64::decode;
    let _: DecodeInto<Base64> = Base64::decode_into;
    let _: fn(&Base64, usize) -> usize = Base64::decoded_len_max;

    let _: fn(&'static str) -> Result<String> = base64::encode;
    let _: fn(Vec<u8>) -> Result<String> = base64::encode;
    let _: fn(&'static str) -> Result<Vec<u8>> = base64::decode;
    let _: fn(&'static [u8]) -> Result<Vec<u8>> = base64::decode;

    implements_debug::<Base64>();
    implements_copy::<Base64>();
    implements_eq::<Base64>();
}

#[test]
fn base32_module() {
    use base32::{Base32, Padding};
    let _: [Base32; 6] = [
        base32::STANDARD,
        base32::STANDARD_NO_PAD,
        base32::HEX,
        base32::HEX_NO_PAD,
        base32::CROCKFORD,
        base32::CROCKFORD_STRICT,
    ];
    const _OPTIONS: Base32 = base32::STANDARD
        .decode_padding(Padding::Optional)
        .ignore_case(true)
        .ignore_whitespace(true);
    let _: fn(Base32, Padding) -> Base32 = Base32::decode_padding;
    let _: fn(Base32, bool) -> Base32 = Base32::ignore_case;
    let _: fn(Base32, bool) -> Base32 = Base32::ignore_whitespace;
    let _: fn(&Base32, &'static [u8]) -> Result<String> = Base32::encode;
    let _: EncodeInto<Base32> = Base32::encode_into;
    let _: fn(&Base32, usize) -> Result<usize> = Base32::encoded_len;
    let _: fn(&Base32, &'static str) -> Result<Vec<u8>> = Base32::decode;
    let _: DecodeInto<Base32> = Base32::decode_into;
    let _: fn(&Base32, usize) -> usize = Base32::decoded_len_max;

    let _: fn(&'static [u8]) -> Result<String> = base32::encode;
    let _: fn(&'static str) -> Result<Vec<u8>> = base32::decode;

    implements_debug::<Base32>();
    implements_copy::<Base32>();
    implements_eq::<Base32>();
}

// ---------------------------------------------------------------------
// random
// ---------------------------------------------------------------------

#[test]
fn random_module() {
    let _: fn() -> Result<()> = random::ready;
    let _: fn(&mut [u8]) -> Result<()> = random::fill;
    let _: fn(usize) -> Result<Vec<u8>> = random::bytes;
    let _: fn() -> Result<[u8; 32]> = random::array::<32>;
    let _: fn() -> Result<[u8; 0]> = random::array::<0>;
    let _: fn() -> Result<u8> = random::u8;
    let _: fn() -> Result<u16> = random::u16;
    let _: fn() -> Result<u32> = random::u32;
    let _: fn() -> Result<u64> = random::u64;
    let _: fn() -> Result<u128> = random::u128;
    let _: fn() -> Result<bool> = random::bool;
    let _: fn() -> Result<f64> = random::f64;
    let _: fn(u64) -> Result<u64> = random::below;
    let _: fn(u64, u64) -> Result<u64> = random::between;
    let _: fn(i64, i64) -> Result<i64> = random::between_i64;
    let _: fn(&mut [String]) -> Result<()> = random::shuffle::<String>;
    let _: for<'a> fn(&'a [String]) -> Result<Option<&'a String>> = random::choose::<String>;
    let _: fn(usize) -> Result<String> = random::token;
    let _: fn(usize) -> Result<String> = random::token_hex;
}

// ---------------------------------------------------------------------
// uuid, ulid
// ---------------------------------------------------------------------

#[test]
fn uuid_module() {
    const _NIL: Uuid = Uuid::NIL;
    const _MAX: Uuid = Uuid::MAX;
    // The `const fn` items, used in constants.
    const V4: Uuid = Uuid::v4_from_bytes([0; 16]);
    const V8: Uuid = Uuid::v8_from_bytes([0; 16]);
    const RAW: Uuid = Uuid::from_bytes([7; 16]);
    const FROM_U128: Uuid = Uuid::from_u128(7);
    const BYTES: [u8; 16] = RAW.to_bytes();
    const AS_BYTES: &[u8; 16] = RAW.as_bytes();
    const NUMBER: u128 = FROM_U128.to_u128();
    const NIBBLE: u8 = V4.version_number();
    const VARIANT: Variant = V8.variant();
    const _GENERATOR: UuidV7Generator = UuidV7Generator::new();
    assert_eq!((BYTES, AS_BYTES, NUMBER, NIBBLE), ([7; 16], &[7; 16], 7, 4));
    assert_eq!(VARIANT, Variant::Rfc);

    let _: fn() -> Result<Uuid> = Uuid::v4;
    let _: fn() -> Result<Uuid> = Uuid::v7;
    let _: fn([u8; 16]) -> Uuid = Uuid::v4_from_bytes;
    let _: fn(u64, [u8; 10]) -> Result<Uuid> = Uuid::v7_from_parts;
    let _: fn([u8; 16]) -> Uuid = Uuid::v8_from_bytes;
    let _: fn([u8; 16]) -> Uuid = Uuid::from_bytes;
    let _: fn(&[u8]) -> Result<Uuid> = Uuid::from_slice;
    let _: fn(u128) -> Uuid = Uuid::from_u128;
    let _: for<'a> fn(&'a Uuid) -> &'a [u8; 16] = Uuid::as_bytes;
    let _: fn(Uuid) -> [u8; 16] = Uuid::to_bytes;
    let _: fn(Uuid) -> u128 = Uuid::to_u128;
    let _: fn(&str) -> Result<Uuid> = Uuid::parse;
    let _: fn(&str) -> Result<Uuid> = Uuid::parse_lenient;
    let _: fn(&[u8]) -> Result<Uuid> = Uuid::parse_bytes;
    let _: fn(&Uuid) -> Option<Version> = Uuid::version;
    let _: fn(&Uuid) -> u8 = Uuid::version_number;
    let _: fn(&Uuid) -> Variant = Uuid::variant;
    let _: fn(&Uuid) -> bool = Uuid::is_nil;
    let _: fn(&Uuid) -> bool = Uuid::is_max;
    let _: fn(&Uuid) -> Option<i64> = Uuid::unix_millis;
    let _: fn(&Uuid) -> Option<u64> = Uuid::gregorian_ticks;
    let _: fn(&Uuid) -> Option<u16> = Uuid::clock_sequence;
    let _: fn(&Uuid) -> Option<[u8; 6]> = Uuid::node;
    let _: fn(&Uuid) -> String = Uuid::to_simple;
    let _: fn(&Uuid) -> String = Uuid::to_urn;
    let _: fn(&Uuid) -> String = Uuid::to_upper;
    let _: for<'a> fn(&Uuid, &'a mut [u8; 36]) -> &'a str = Uuid::encode_into;

    implements_display::<Uuid>();
    implements_debug::<Uuid>();
    implements_copy::<Uuid>();
    implements_eq::<Uuid>();
    implements_ord::<Uuid>();
    implements_hash::<Uuid>();
    implements_default::<Uuid>();
    implements_from_str::<Uuid>();
    implements_try_from::<Uuid, &str>();
    implements_try_from::<Uuid, &[u8]>();
    implements_from::<Uuid, [u8; 16]>();
    implements_from::<[u8; 16], Uuid>();
    implements_from::<Uuid, u128>();
    implements_from::<u128, Uuid>();
    implements_from::<Uuid, Ulid>();
    let _: for<'a> fn(&'a Uuid) -> &'a [u8] = <Uuid as AsRef<[u8]>>::as_ref;

    let versions = [
        (Version::V1, 1u8),
        (Version::V2, 2),
        (Version::V3, 3),
        (Version::V4, 4),
        (Version::V5, 5),
        (Version::V6, 6),
        (Version::V7, 7),
        (Version::V8, 8),
    ];
    for (version, number) in versions {
        assert_eq!(version as u8, number);
    }
    let _ = [
        Variant::Ncs,
        Variant::Rfc,
        Variant::Microsoft,
        Variant::Future,
    ];
    implements_debug::<Version>();
    implements_copy::<Version>();
    implements_eq::<Version>();
    implements_hash::<Version>();
    implements_debug::<Variant>();
    implements_copy::<Variant>();
    implements_eq::<Variant>();
    implements_hash::<Variant>();

    let _: fn() -> UuidV7Generator = UuidV7Generator::new;
    let _: fn(&mut UuidV7Generator) -> Result<Uuid> = UuidV7Generator::next;
    let _: fn(&mut UuidV7Generator, u64, [u8; 10]) -> Result<Uuid> =
        UuidV7Generator::next_from_parts;
    implements_debug::<UuidV7Generator>();
    implements_default::<UuidV7Generator>();
}

#[test]
fn ulid_module() {
    const _MIN: Ulid = Ulid::MIN;
    const _MAX: Ulid = Ulid::MAX;
    const LIMIT: u64 = Ulid::MAX_UNIX_MILLIS;
    assert_eq!(LIMIT, (1 << 48) - 1);
    const FROM_U128: Ulid = Ulid::from_u128(7);
    const FROM_BYTES: Ulid = Ulid::from_bytes([0; 16]);
    const NUMBER: u128 = FROM_U128.to_u128();
    const BYTES: [u8; 16] = FROM_BYTES.to_bytes();
    const MILLIS: u64 = FROM_U128.unix_millis();
    const RANDOM: u128 = FROM_U128.random();
    const _GENERATOR: UlidGenerator = UlidGenerator::new();
    assert_eq!((NUMBER, BYTES, MILLIS, RANDOM), (7, [0; 16], 0, 7));

    let _: fn() -> Result<Ulid> = Ulid::new;
    let _: fn() -> Result<Ulid> = Ulid::monotonic;
    let _: fn(u64, u128) -> Result<Ulid> = Ulid::from_parts;
    let _: fn(u128) -> Ulid = Ulid::from_u128;
    let _: fn([u8; 16]) -> Ulid = Ulid::from_bytes;
    let _: fn(Ulid) -> u128 = Ulid::to_u128;
    let _: fn(Ulid) -> [u8; 16] = Ulid::to_bytes;
    let _: fn(Ulid) -> u64 = Ulid::unix_millis;
    let _: fn(Ulid) -> u128 = Ulid::random;
    let _: fn(&str) -> Result<Ulid> = Ulid::parse;
    let _: fn(&str) -> Result<Ulid> = Ulid::parse_lenient;
    let _: fn(&[u8]) -> Result<Ulid> = Ulid::parse_bytes;
    let _: for<'a> fn(&Ulid, &'a mut [u8; 26]) -> &'a str = Ulid::encode_into;

    implements_display::<Ulid>();
    implements_debug::<Ulid>();
    implements_copy::<Ulid>();
    implements_eq::<Ulid>();
    implements_ord::<Ulid>();
    implements_hash::<Ulid>();
    implements_default::<Ulid>();
    implements_from_str::<Ulid>();
    implements_try_from::<Ulid, &str>();
    implements_from::<Ulid, [u8; 16]>();
    implements_from::<[u8; 16], Ulid>();
    implements_from::<Ulid, u128>();
    implements_from::<u128, Ulid>();
    implements_from::<Ulid, Uuid>();

    let _: fn() -> UlidGenerator = UlidGenerator::new;
    let _: fn(&mut UlidGenerator) -> Result<Ulid> = UlidGenerator::next;
    let _: fn(&mut UlidGenerator, u64, u128) -> Result<Ulid> = UlidGenerator::next_from_parts;
    implements_debug::<UlidGenerator>();
    implements_default::<UlidGenerator>();
}

// ---------------------------------------------------------------------
// log
// ---------------------------------------------------------------------

#[test]
fn log_levels() {
    // Both enums are exhaustive: a new variant breaks these two matches.
    fn level_number(level: Level) -> u8 {
        match level {
            Level::Trace => 1,
            Level::Debug => 2,
            Level::Info => 3,
            Level::Warn => 4,
            Level::Error => 5,
        }
    }
    fn filter_number(filter: LevelFilter) -> u8 {
        match filter {
            LevelFilter::Trace => 1,
            LevelFilter::Debug => 2,
            LevelFilter::Info => 3,
            LevelFilter::Warn => 4,
            LevelFilter::Error => 5,
            LevelFilter::Off => 6,
        }
    }
    for level in [
        Level::Trace,
        Level::Debug,
        Level::Info,
        Level::Warn,
        Level::Error,
    ] {
        assert_eq!(level as u8, level_number(level));
        assert_eq!(
            LevelFilter::from(level) as u8,
            filter_number(LevelFilter::from(level))
        );
        assert_eq!(level as u8, LevelFilter::from(level) as u8);
    }
    assert_eq!(LevelFilter::Off as u8, filter_number(LevelFilter::Off));
    const AS_STR: &str = Level::Warn.as_str();
    assert_eq!(AS_STR, "WARN");
    let _: fn(Level) -> &'static str = Level::as_str;

    implements_debug::<Level>();
    implements_copy::<Level>();
    implements_eq::<Level>();
    implements_ord::<Level>();
    implements_hash::<Level>();
    implements_display::<Level>();
    implements_from_str::<Level>();
    implements_debug::<LevelFilter>();
    implements_copy::<LevelFilter>();
    implements_eq::<LevelFilter>();
    implements_ord::<LevelFilter>();
    implements_hash::<LevelFilter>();
    implements_from_str::<LevelFilter>();
    implements_from::<LevelFilter, Level>();
}

#[test]
fn log_values() {
    let text = String::from("t");
    let error = Error::internal("app.a.b", "m");
    let values: [Value<'_>; 12] = [
        Value::Null,
        Value::Bool(true),
        Value::I64(-1),
        Value::U64(1),
        Value::F64(0.5),
        Value::F32(0.5),
        Value::Str("s"),
        Value::Bytes(b"b"),
        Value::Display(&text),
        Value::Debug(&text),
        Value::Error(&error),
        Value::Redacted,
    ];
    implements_clone::<Value<'static>>();
    assert_eq!(values.len(), 12);

    let _: fn(&bool) -> Value<'_> = ToValue::to_value;
    implements_to_value::<bool>();
    implements_to_value::<i8>();
    implements_to_value::<i16>();
    implements_to_value::<i32>();
    implements_to_value::<i64>();
    implements_to_value::<isize>();
    implements_to_value::<u8>();
    implements_to_value::<u16>();
    implements_to_value::<u32>();
    implements_to_value::<u64>();
    implements_to_value::<usize>();
    implements_to_value::<f32>();
    implements_to_value::<f64>();
    implements_to_value::<char>();
    implements_to_value::<str>();
    implements_to_value::<String>();
    implements_to_value::<Cow<'static, str>>();
    implements_to_value::<Option<u8>>();
    implements_to_value::<Option<&str>>();
    implements_to_value::<&u8>();
    implements_to_value::<&&str>();
    implements_to_value::<Error>();
    implements_to_value::<Secret<Vec<u8>>>();
    implements_to_value::<Option<Secret<String>>>();
    implements_to_value::<Value<'static>>();
    implements_to_value::<DisplayValue<'static>>();
    implements_to_value::<DebugValue<'static>>();

    let _: for<'a> fn(&'a String) -> DisplayValue<'a> = xbase::log::display::<String>;
    let _: for<'a> fn(&'a String) -> DebugValue<'a> = xbase::log::debug::<String>;
    let _: fn() -> Value<'static> = xbase::log::redacted;
    // Methods of a type with a lifetime of its own cannot be written as
    // one function pointer for every lifetime; a function with the full
    // signature pins them as well.
    fn display_into<'a>(value: DisplayValue<'a>) -> [Value<'a>; 2] {
        [value.into_value(), Value::from(value)]
    }
    fn debug_into<'a>(value: DebugValue<'a>) -> [Value<'a>; 2] {
        [value.into_value(), Value::from(value)]
    }
    let _ = (display_into, debug_into);
    implements_copy::<DisplayValue<'static>>();
    implements_copy::<DebugValue<'static>>();

    fn field_new<'a>(key: &'a str, value: Value<'a>) -> Field<'a> {
        Field::new(key, value)
    }
    fn field_parts<'f, 'a>(field: &'f Field<'a>) -> (&'f str, &'f Value<'a>) {
        (field.key(), field.value())
    }
    let _ = (field_new, field_parts);
    implements_clone::<Field<'static>>();
}

#[test]
fn log_records_loggers_sinks() {
    fn record_parts<'r, 'a>(
        record: &'r Record<'a>,
    ) -> (
        Level,
        &'r str,
        &'r dyn fmt::Display,
        &'r [Field<'a>],
        SystemTime,
    ) {
        (
            record.level(),
            record.target(),
            record.message(),
            record.fields(),
            record.time(),
        )
    }
    let _ = record_parts;

    // The trait: one required method, one provided, and `Send + Sync`.
    struct Quiet;
    impl Sink for Quiet {
        fn write(&self, _record: &Record<'_>) -> Result<()> {
            Ok(())
        }
    }
    fn sink_is_shared<T: Sink + ?Sized + Send + Sync>() {}
    sink_is_shared::<dyn Sink>();
    let _: fn(&Quiet, &Record<'_>) -> Result<()> = Sink::write;
    let _: fn(&Quiet) -> Result<()> = Sink::flush;

    let _: fn(Quiet) -> Logger = Logger::new;
    let _: fn(Logger, LevelFilter) -> Logger = Logger::with_level;
    let _: fn(&Logger) -> LevelFilter = Logger::level;
    let _: fn(&Logger, LevelFilter) = Logger::set_level;
    let _: fn(&Logger, Level) -> bool = Logger::enabled;
    let _: fn(&Logger, Level, &str, &dyn fmt::Display, &[Field<'_>]) = Logger::log;
    let _: fn(&Logger) = Logger::flush;
    implements_clone::<Logger>();

    type Clock = fn() -> SystemTime;
    let _: fn() -> TextSink = TextSink::stderr;
    let _: fn() -> TextSink = TextSink::stdout;
    let _: fn(Vec<u8>) -> TextSink = TextSink::new;
    let _: fn(TextSink, bool) -> TextSink = TextSink::timestamps;
    let _: fn(TextSink, Clock) -> TextSink = TextSink::clock;
    let _: fn(TextSink, &[&str]) -> TextSink = TextSink::redact_keys;
    let _: fn(TextSink, bool) -> TextSink = TextSink::default_redaction;
    let _: fn(TextSink, usize) -> TextSink = TextSink::max_value_bytes;
    implements_sink::<TextSink>();

    let _: fn() -> JsonSink = JsonSink::stderr;
    let _: fn() -> JsonSink = JsonSink::stdout;
    let _: fn(std::io::Sink) -> JsonSink = JsonSink::new;
    let _: fn(JsonSink, bool) -> JsonSink = JsonSink::timestamps;
    let _: fn(JsonSink, Clock) -> JsonSink = JsonSink::clock;
    let _: fn(JsonSink, &[&str]) -> JsonSink = JsonSink::redact_keys;
    let _: fn(JsonSink, bool) -> JsonSink = JsonSink::default_redaction;
    let _: fn(JsonSink, usize) -> JsonSink = JsonSink::max_value_bytes;
    implements_sink::<JsonSink>();

    let _: fn() -> MemorySink = MemorySink::text;
    let _: fn() -> MemorySink = MemorySink::json;
    let _: fn(&MemorySink) -> Vec<String> = MemorySink::lines;
    let _: fn(&MemorySink) = MemorySink::clear;
    implements_clone::<MemorySink>();
    implements_sink::<MemorySink>();
}

#[test]
fn log_global_and_scoped() {
    use xbase::log;
    let _: fn(LevelFilter) = log::init;
    let _: fn(LevelFilter) = log::init_json;
    let _: fn(Logger) -> Option<Logger> = log::set_logger;
    let _: fn() -> Option<Logger> = log::clear_logger;
    let _: fn() -> Option<Logger> = log::logger;
    let _: fn(LevelFilter) = log::set_level;
    let _: fn() -> LevelFilter = log::level;
    let _: fn(Level) -> bool = log::enabled;
    let _: fn() = log::flush;
    let _: fn() -> FlushGuard = log::flush_guard;
    let _: fn() -> Stats = log::stats;
    let _: fn(Logger) -> ScopeGuard = log::scoped;

    // `Stats`: three public fields and no more (the literal names all).
    let stats = Stats {
        reentrant_dropped: 0u64,
        write_errors: 0u64,
        sink_panics: 0u64,
    };
    assert_eq!(stats, Stats::default());
    implements_debug::<Stats>();
    implements_copy::<Stats>();
    implements_eq::<Stats>();
    implements_default::<Stats>();

    implements_debug::<FlushGuard>();
    implements_debug::<ScopeGuard>();
    assert!(std::mem::needs_drop::<FlushGuard>());
    assert!(std::mem::needs_drop::<ScopeGuard>());

    // What the macros call. Hidden from the documents, public by need.
    let _: fn(Level) -> bool = log::__enabled;
    let _: fn(&'static str) -> &'static str = log::__key;
    let _: fn(Level, &str, &dyn fmt::Display, &[Field<'_>]) = log::__log;
}

#[test]
fn the_macros() {
    // Every form of the grammar, at the root of the crate. Logging is
    // off for this thread (a scoped logger at `Off`), so nothing is
    // written; the calls only have to compile and to be of type `()`.
    let sink = MemorySink::text();
    let _scope = xbase::log::scoped(Logger::new(sink.clone()).with_level(LevelFilter::Off));
    let name = String::from("alice");
    let _: () = xbase::log!(Level::Info, "m");
    let _: () = xbase::log!(Level::Info, "m", a = 1, b = name,);
    let _: () = xbase::log!(target: "t", Level::Info, "m", a = 1);
    let _: () = xbase::trace!("m");
    let _: () = xbase::trace!(target: "t", "m", a = 1);
    let _: () = xbase::debug!("m", a = name);
    let _: () = xbase::debug!(target: "t", format_args!("{}", 1));
    let _: () = xbase::info!("m", r#type = 1);
    let _: () = xbase::info!(target: name, "m");
    let _: () = xbase::warn!("m", a = Some(1u8), b = xbase::log::display(&name));
    let _: () = xbase::warn!(target: "t", "m",);
    let _: () = xbase::error!(name, error = Error::internal("app.a.b", "m"));
    let _: () = xbase::error!(target: "t", "m", s = Secret::new(vec![1u8]));
    assert!(sink.lines().is_empty());
}

// ---------------------------------------------------------------------
// The count of declarations in the sources
// ---------------------------------------------------------------------

/// For every file of `src/`: the lines that declare something with
/// `pub` (not `pub(crate)`), the `impl` blocks, and the `macro_rules!`
/// definitions, all outside the test module of the file.
///
/// A change of one of these numbers means the public surface may have
/// changed. Add the item to the uses above, to [`ENTRY_POINTS`] if it
/// runs code, to `tests/never_panic.rs` and `tests/send_sync.rs`, and
/// then change the number.
const DECLARED: &[(&str, usize, usize, usize)] = &[
    // (file, `pub` declarations, `impl` blocks, macros)
    ("base32.rs", 19, 2, 0),
    ("base64.rs", 16, 1, 0),
    ("ct.rs", 1, 0, 0),
    ("error/attr.rs", 1, 13, 0),
    ("error/code.rs", 45, 0, 0),
    ("error/context.rs", 1, 1, 0),
    ("error/convert.rs", 0, 11, 0),
    ("error/kind.rs", 2, 2, 0),
    ("error/mod.rs", 30, 5, 0),
    ("error/report.rs", 2, 7, 0),
    ("hex.rs", 15, 3, 0),
    ("lib.rs", 14, 0, 0),
    ("log/global.rs", 16, 1, 0),
    ("log/json.rs", 9, 2, 0),
    ("log/level.rs", 3, 6, 0),
    ("log/line.rs", 0, 8, 0),
    ("log/logger.rs", 9, 1, 0),
    ("log/macros.rs", 0, 0, 6),
    ("log/memory.rs", 5, 2, 0),
    ("log/mod.rs", 10, 0, 0),
    ("log/record.rs", 6, 1, 0),
    ("log/redact.rs", 0, 2, 0),
    ("log/scope.rs", 2, 3, 0),
    ("log/text.rs", 9, 2, 0),
    ("log/value.rs", 13, 29, 0),
    ("padding.rs", 1, 0, 0),
    ("random/mod.rs", 16, 0, 0),
    ("random/os_unix.rs", 0, 4, 0),
    ("random/seq.rs", 2, 0, 0),
    ("random/token.rs", 2, 0, 0),
    ("random/uniform.rs", 0, 3, 0),
    ("secret.rs", 6, 15, 0),
    ("ulid/codec.rs", 4, 3, 0),
    ("ulid/mod.rs", 13, 10, 0),
    ("ulid/monotonic.rs", 5, 3, 0),
    ("uuid/fmt.rs", 4, 3, 0),
    ("uuid/inspect.rs", 9, 1, 0),
    ("uuid/mod.rs", 17, 10, 0),
    ("uuid/parse.rs", 3, 1, 0),
    ("uuid/v7.rs", 5, 3, 0),
];

/// One file of the sources, counted as [`DECLARED`] says.
fn count_declarations(source: &str) -> (usize, usize, usize) {
    let (mut public, mut impls, mut macros) = (0, 0, 0);
    for line in source.lines() {
        if line == "#[cfg(test)]" {
            break;
        }
        let code = line.trim_start();
        let declares = [
            "pub fn ",
            "pub const fn ",
            "pub const ",
            "pub struct ",
            "pub enum ",
            "pub trait ",
            "pub type ",
            "pub mod ",
            "pub use ",
            "pub static ",
        ];
        if declares.iter().any(|start| code.starts_with(start)) {
            public += 1;
        }
        if code.starts_with("impl ") || code.starts_with("impl<") {
            impls += 1;
        }
        if code.starts_with("macro_rules!") {
            macros += 1;
        }
    }
    (public, impls, macros)
}

fn rust_files(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn the_sources_declare_what_is_listed_here() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&root, &mut files);
    let mut counted = Vec::new();
    for path in &files {
        let name = path
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let source = std::fs::read_to_string(path).unwrap();
        let (public, impls, macros) = count_declarations(&source);
        if (public, impls, macros) != (0, 0, 0) {
            counted.push((name, public, impls, macros));
        }
    }
    let mut differences = Vec::new();
    for (name, public, impls, macros) in &counted {
        match DECLARED.iter().find(|row| row.0 == name) {
            Some(&(_, p, i, m)) if (p, i, m) == (*public, *impls, *macros) => {}
            Some(&(_, p, i, m)) => differences.push(format!(
                "src/{name}: listed ({p}, {i}, {m}), found ({public}, {impls}, {macros})"
            )),
            None => differences.push(format!(
                "src/{name}: not listed, found ({public}, {impls}, {macros})"
            )),
        }
    }
    for row in DECLARED {
        if !counted.iter().any(|(name, ..)| name == row.0) {
            differences.push(format!(
                "src/{}: listed, but the file declares nothing",
                row.0
            ));
        }
    }
    assert!(
        differences.is_empty(),
        "the declarations in src/ changed; see the comment on DECLARED\n{}",
        differences.join("\n")
    );
    // The functions and methods of the list are the `pub fn` lines of
    // the sources, plus the two trait methods programs call directly.
    let functions: usize = files
        .iter()
        .map(|path| {
            let source = std::fs::read_to_string(path).unwrap();
            source
                .lines()
                .take_while(|line| *line != "#[cfg(test)]")
                .map(str::trim_start)
                .filter(|code| code.starts_with("pub fn ") || code.starts_with("pub const fn "))
                .count()
        })
        .sum();
    let listed = ENTRY_POINTS
        .iter()
        .filter(|name| !name.contains(": ") && !name.ends_with('!'))
        .count();
    assert_eq!(
        functions + 2,
        listed,
        "`pub fn` lines in src/ and names in ENTRY_POINTS"
    );
}

#[test]
fn the_counter_counts_what_it_says() {
    let source = "\
pub fn a() {}
    pub const fn b() {}
pub(crate) fn hidden() {}
pub const C: u8 = 1;
pub struct S;
impl S {
    pub fn m(&self) {}
}
impl<T> From<T> for S {}
macro_rules! m { () => {} }

#[cfg(test)]
mod tests {
    pub fn not_counted() {}
    impl X {}
}
";
    assert_eq!(count_declarations(source), (5, 2, 1));
}
