// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! No public function of xbase panics, for any input (plan section 2;
//! proposal 8.4, property 12; threat T13).
//!
//! [`TABLE`] has one row for every entry point of the crate: every
//! public function, method, macro and hand-written trait impl. A row is
//! a list of names and one driver, a function that calls those entry
//! points many times with input from the deterministic generator of
//! `tests/common`: random, mutated, empty, not UTF-8, at the limits of
//! the number types, and oversized (1 MiB, and lengths near
//! `usize::MAX` where only a length is passed).
//!
//! `no_entry_point_panics` runs every driver inside
//! `std::panic::catch_unwind` and fails with the names of the rows that
//! panicked. `the_table_covers_every_entry_point` reads the list
//! `ENTRY_POINTS` out of `tests/api_surface.rs` (the list of the whole
//! public surface) and fails when a name there has no row here, or a
//! row here names something that is not there. So an entry point cannot
//! be added without a never-panic row.
//!
//! What "does not panic" covers is the code of xbase. Three kinds of
//! caller code are used here on purpose, because xbase must survive
//! them: a `Display` that returns `Err` (anywhere), and a `Display`, a
//! writer or a sink that panics (inside a log call, where xbase
//! promises to catch it).

mod common;

use std::borrow::Cow;
use std::fmt::{self, Write as _};
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::str::FromStr;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::{Rng, mutate};
use xbase::log::{
    Field, JsonSink, Level, LevelFilter, Logger, MemorySink, Record, Sink, TextSink, ToValue, Value,
};
use xbase::ulid::UlidGenerator;
use xbase::uuid::UuidV7Generator;
use xbase::{
    Attr, Context, Error, ErrorKind, Secret, Ulid, Uuid, Wipe, base32, base64, ct, hex, random,
};

/// One function that drives one or more entry points.
type Driver = fn(&mut Rng);

/// Rounds of random input per driver.
const ROUNDS: usize = 300;

/// The size of an "oversized" input: 1 MiB.
const BIG: usize = 1 << 20;

/// Lengths for functions that take only a length. None of them is
/// between "fits in memory" and "the allocator refuses at once": a
/// length there could succeed and take the machine down, which is the
/// overcommit limit the documents state.
const LENGTHS: &[usize] = &[
    0,
    1,
    2,
    3,
    4,
    5,
    7,
    8,
    9,
    63,
    64,
    65,
    1_023,
    1_024,
    4_096,
    usize::MAX,
    usize::MAX - 1,
    usize::MAX / 2,
    usize::MAX / 2 + 1,
    usize::MAX / 3,
    usize::MAX / 4,
    usize::MAX / 4 * 3,
    usize::MAX / 4 * 3 + 1,
    usize::MAX / 8 * 5,
    usize::MAX / 8 * 5 + 1,
    isize::MAX as usize,
    isize::MAX as usize - 1,
    1 << 62,
    1 << 60,
];

/// The table: the entry points, and the driver that calls them.
// >>> TABLE
const TABLE: &[(&[&str], Driver)] = &[
    // error
    (
        &[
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
            "Error: Display",
            "Error: Debug",
            "Error: Clone",
            "Error: Drop",
            "Error: std::error::Error",
            "Report: Display",
            "Report: Debug",
            "Chain: Iterator",
            "Chain: Debug",
        ],
        errors,
    ),
    (&["ErrorKind::as_str", "ErrorKind: Display"], error_kinds),
    (&["error::echo", "error::is_valid_code"], echo_and_codes),
    (
        &[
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
            "Result: Context",
        ],
        conversions,
    ),
    (&["Attr: From<integers, bool, text>"], attrs),
    // ct, secret
    (&["ct::eq"], constant_time),
    (
        &[
            "Secret::new",
            "Secret::expose",
            "Secret::expose_mut",
            "Secret::eq_ct",
            "Secret: From<T>",
            "Secret: Clone",
            "Secret: Debug",
            "Secret: Drop",
            "Wipe::wipe",
        ],
        secrets,
    ),
    // hex
    (
        &[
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
        ],
        hex_codec,
    ),
    // base64
    (
        &[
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
        ],
        base64_codec,
    ),
    // base32
    (
        &[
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
        ],
        base32_codec,
    ),
    // random
    (
        &[
            "random::ready",
            "random::fill",
            "random::bytes",
            "random::array",
        ],
        random_bytes,
    ),
    (
        &[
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
        ],
        random_numbers,
    ),
    (&["random::shuffle", "random::choose"], random_sequences),
    (&["random::token", "random::token_hex"], random_tokens),
    // uuid
    (
        &[
            "Uuid::parse",
            "Uuid::parse_lenient",
            "Uuid::parse_bytes",
            "Uuid::from_slice",
            "Uuid: FromStr",
            "Uuid: TryFrom<&str>",
            "Uuid: TryFrom<&[u8]>",
        ],
        uuid_parsers,
    ),
    (
        &[
            "Uuid::v4_from_bytes",
            "Uuid::v7_from_parts",
            "Uuid::v8_from_bytes",
            "Uuid::from_bytes",
            "Uuid::from_u128",
            "Uuid::as_bytes",
            "Uuid::to_bytes",
            "Uuid::to_u128",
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
            "Uuid: From<[u8; 16]>",
            "Uuid: From<u128>",
            "Uuid: From<Ulid>",
            "Uuid: Into<[u8; 16]>",
            "Uuid: Into<u128>",
            "Uuid: AsRef<[u8]>",
            "Uuid: Default",
        ],
        uuid_values,
    ),
    (
        &[
            "Uuid::v4",
            "Uuid::v7",
            "UuidV7Generator::new",
            "UuidV7Generator::next",
            "UuidV7Generator::next_from_parts",
            "UuidV7Generator: Debug",
            "UuidV7Generator: Default",
        ],
        uuid_generators,
    ),
    // ulid
    (
        &[
            "Ulid::parse",
            "Ulid::parse_lenient",
            "Ulid::parse_bytes",
            "Ulid: FromStr",
            "Ulid: TryFrom<&str>",
        ],
        ulid_parsers,
    ),
    (
        &[
            "Ulid::from_parts",
            "Ulid::from_u128",
            "Ulid::from_bytes",
            "Ulid::to_u128",
            "Ulid::to_bytes",
            "Ulid::unix_millis",
            "Ulid::random",
            "Ulid::encode_into",
            "Ulid: Display",
            "Ulid: Debug",
            "Ulid: From<[u8; 16]>",
            "Ulid: From<u128>",
            "Ulid: From<Uuid>",
            "Ulid: Into<[u8; 16]>",
            "Ulid: Into<u128>",
            "Ulid: Default",
        ],
        ulid_values,
    ),
    (
        &[
            "Ulid::new",
            "Ulid::monotonic",
            "UlidGenerator::new",
            "UlidGenerator::next",
            "UlidGenerator::next_from_parts",
            "UlidGenerator: Debug",
            "UlidGenerator: Default",
        ],
        ulid_generators,
    ),
    // log
    (
        &[
            "Level::as_str",
            "Level: Display",
            "Level: FromStr",
            "LevelFilter: FromStr",
            "LevelFilter: From<Level>",
        ],
        log_levels,
    ),
    (
        &[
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
        ],
        log_values,
    ),
    (
        &[
            "Record::level",
            "Record::target",
            "Record::message",
            "Record::fields",
            "Record::time",
            "Logger::new",
            "Logger::with_level",
            "Logger::level",
            "Logger::set_level",
            "Logger::enabled",
            "Logger::log",
            "Logger::flush",
            "Logger: Clone",
        ],
        log_loggers,
    ),
    (
        &[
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
        ],
        log_sinks,
    ),
    (
        &[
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
        ],
        log_global,
    ),
    (
        &["log!", "trace!", "debug!", "info!", "warn!", "error!"],
        log_macros,
    ),
];
// <<< TABLE

// ---------------------------------------------------------------------
// The two tests
// ---------------------------------------------------------------------

/// The quoted names between two marker lines of a source text.
fn names_between(source: &str, begin: &str, end: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut inside = false;
    for line in source.lines() {
        if line.trim() == begin {
            inside = true;
        } else if line.trim() == end {
            inside = false;
        } else if inside && !line.trim_start().starts_with("//") {
            let mut parts = line.split('"');
            parts.next();
            while let Some(name) = parts.next() {
                names.push(name.to_string());
                parts.next();
            }
        }
    }
    names
}

#[test]
fn the_table_covers_every_entry_point() {
    let surface = include_str!("api_surface.rs");
    let listed = names_between(surface, "// >>> ENTRY POINTS", "// <<< ENTRY POINTS");
    assert!(
        listed.len() > 250,
        "the list of entry points in tests/api_surface.rs was not found ({} names)",
        listed.len()
    );
    let mut in_table: Vec<&str> = TABLE.iter().flat_map(|row| row.0.iter().copied()).collect();
    in_table.sort_unstable();
    for pair in in_table.windows(2) {
        assert_ne!(pair[0], pair[1], "in the table twice");
    }
    let missing: Vec<&String> = listed
        .iter()
        .filter(|name| !in_table.contains(&name.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "entry points of tests/api_surface.rs with no never-panic row: {missing:?}"
    );
    let unknown: Vec<&&str> = in_table
        .iter()
        .filter(|name| !listed.iter().any(|l| l == *name))
        .collect();
    assert!(
        unknown.is_empty(),
        "rows that name nothing in tests/api_surface.rs: {unknown:?}"
    );
    // The table in this file is read the same way, so the reader itself
    // is tested: it must find exactly the names of the table.
    let own = names_between(
        include_str!("never_panic.rs"),
        "// >>> TABLE",
        "// <<< TABLE",
    );
    assert_eq!(own.len(), in_table.len());
}

/// The panic hook is one for the whole test program, and this file
/// swaps it; the lock keeps two tests from doing so at once.
static HOOK: Mutex<()> = Mutex::new(());

/// Runs every driver of a table inside `catch_unwind` and returns one
/// line for each row that panicked.
fn run(table: &[(&[&str], Driver)]) -> Vec<String> {
    let _hook = HOOK.lock().unwrap_or_else(|e| e.into_inner());
    // Panics that xbase catches inside a log call (a sink or a `Display`
    // that panics, which some drivers use on purpose) would each print
    // through the default hook. The hook is silent while the table
    // runs; a panic that gets out is still reported, by name and text.
    let earlier = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let mut failures = Vec::new();
    for (index, (names, driver)) in table.iter().enumerate() {
        let mut rng = Rng::new(common::DEFAULT_SEED ^ (index as u64).wrapping_mul(0x9E37));
        let outcome = catch_unwind(AssertUnwindSafe(|| driver(&mut rng)));
        if let Err(payload) = outcome {
            let text = payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| String::from("(a payload that is not text)"));
            failures.push(format!("{} (and its row): {text}", names[0]));
        }
    }
    std::panic::set_hook(earlier);
    failures
}

#[test]
fn no_entry_point_panics() {
    let failures = run(TABLE);
    assert!(failures.is_empty(), "panics:\n{}", failures.join("\n"));
}

#[test]
fn the_runner_reports_a_driver_that_panics() {
    fn fine(_: &mut Rng) {}
    fn broken(rng: &mut Rng) {
        let empty: [u8; 0] = [];
        let _ = empty[rng.range(1, 2)];
    }
    fn caught_inside_a_log_call(_: &mut Rng) {
        let logger = Logger::new(MemorySink::text());
        logger.log(Level::Error, "t", &Panicking, &[]);
    }
    let table: &[(&[&str], Driver)] = &[
        (&["fine"], fine),
        (&["broken"], broken),
        (&["caught"], caught_inside_a_log_call),
    ];
    let failures = run(table);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].starts_with("broken (and its row): index out of bounds"));
}

// ---------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------

/// Bytes of any kind: empty, random, patterns, text, text that is cut
/// inside a character, a mutated copy of `seed` (a valid input of the
/// parser under test).
fn hostile_bytes(rng: &mut Rng, seed: &[u8]) -> Vec<u8> {
    match rng.below(10) {
        0 => Vec::new(),
        1 | 2 => rng.byte_string(),
        3 => rng.string(40).into_bytes(),
        4 => mutate::cut_in_char(rng, "é中\u{1f600}語ß".as_bytes()),
        5 => seed.to_vec(),
        6 => {
            let once = mutate::any(rng, seed);
            mutate::any(rng, &once)
        }
        _ => mutate::any(rng, seed),
    }
}

/// Text of any kind, often with control, direction and invisible
/// characters.
fn hostile_text(rng: &mut Rng) -> String {
    match rng.below(8) {
        0 => String::new(),
        1 => "\u{202e}\n\r\t\0\u{1b}[31m\"\\=[] ".repeat(rng.range(1, 20)),
        2 => rng.string(2_000),
        _ => rng.string(60),
    }
}

/// Text that lives for the rest of the test program, for the places
/// that take `&'static str`. Only a few hundred small ones are made.
fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// Error codes of every shape: valid, malformed in each way E3 names,
/// very long, with control characters.
fn hostile_code(rng: &mut Rng) -> &'static str {
    const FIXED: &[&str] = &[
        "app.area.name",
        "a.b",
        "xbase.internal",
        "",
        ".",
        "a",
        "a.",
        ".a",
        "a..b",
        "A.b",
        "a.B",
        "1a.b",
        "a.1b",
        "_a.b",
        "a b.c",
        "a.b\n",
        "a.b\0",
        "a.\u{202e}b",
        "é.b",
        "a.b\r\ncaused by: x",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.\u{1f600}",
    ];
    if rng.one_in(20) {
        leak(rng.string(100))
    } else {
        FIXED[rng.below(FIXED.len() as u64) as usize]
    }
}

/// Attribute keys of every shape.
fn hostile_key(rng: &mut Rng) -> &'static str {
    const FIXED: &[&str] = &[
        "position",
        "length",
        "needed",
        "got",
        "bad_code",
        "",
        " ",
        "a=1 b",
        "a\nb",
        "\"",
        "[x.y, internal]",
        "\u{202e}key",
        "k0",
        "k1",
        "k2",
        "k3",
        "k4",
        "k5",
        "k6",
        "k7",
        "k8",
        "k9",
        "k10",
        "k11",
        "k12",
        "k13",
        "k14",
        "k15",
        "k16",
        "k17",
    ];
    FIXED[rng.below(FIXED.len() as u64) as usize]
}

fn any_kind(rng: &mut Rng) -> ErrorKind {
    *rng.pick(&[
        ErrorKind::InvalidInput,
        ErrorKind::InvalidArgument,
        ErrorKind::OutOfRange,
        ErrorKind::LimitExceeded,
        ErrorKind::NotFound,
        ErrorKind::AlreadyExists,
        ErrorKind::PermissionDenied,
        ErrorKind::Unsupported,
        ErrorKind::Unavailable,
        ErrorKind::Timeout,
        ErrorKind::Io,
        ErrorKind::Exhausted,
        ErrorKind::OutOfMemory,
        ErrorKind::Cancelled,
        ErrorKind::Internal,
        ErrorKind::Other,
    ])
}

/// A number that is often at a limit of its type.
fn edge_u64(rng: &mut Rng) -> u64 {
    match rng.below(12) {
        0 => 0,
        1 => 1,
        2 => u64::MAX,
        3 => u64::MAX - 1,
        4 => (1 << 48) - 1,
        5 => 1 << 48,
        6 => (1 << 48) + 1,
        7 => (1 << 48) - 2,
        8 => i64::MAX as u64,
        9 => rng.below(1_000),
        _ => rng.next_u64(),
    }
}

fn edge_u128(rng: &mut Rng) -> u128 {
    match rng.below(10) {
        0 => 0,
        1 => 1,
        2 => u128::MAX,
        3 => (1 << 80) - 1,
        4 => 1 << 80,
        5 => (1 << 80) + 1,
        6 => u128::MAX - 1,
        _ => rng.next_u128(),
    }
}

// ---------------------------------------------------------------------
// Caller code that misbehaves
// ---------------------------------------------------------------------

/// A `Display` and `Debug` that writes a little and then fails.
struct Failing;

impl fmt::Display for Failing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("half\n")?;
        Err(fmt::Error)
    }
}

impl fmt::Debug for Failing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for Failing {}

/// A `Display` and `Debug` that panics. Used inside log calls only.
struct Panicking;

impl fmt::Display for Panicking {
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
        panic!("a Display of the caller panics")
    }
}

impl fmt::Debug for Panicking {
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
        panic!("a Debug of the caller panics")
    }
}

/// A `Display` that writes until it is refused. Used inside log calls
/// only, where the writer has a cap.
struct Endless;

impl fmt::Display for Endless {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        loop {
            f.write_str("0123456789abcdef\u{1}\n")?;
        }
    }
}

/// A `fmt::Write` that takes `0` bytes more and then fails.
struct Limited(usize);

impl fmt::Write for Limited {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if s.len() > self.0 {
            self.0 = 0;
            Err(fmt::Error)
        } else {
            self.0 -= s.len();
            Ok(())
        }
    }
}

/// Every way to format a `Display` value: all flags, widths and
/// precisions, and a writer that fails part of the way.
macro_rules! display_forms {
    ($rng:expr, $value:expr) => {{
        let v = &$value;
        let w = $rng.range(0, 90);
        let p = $rng.range(0, 90);
        let _ = format!("{v}");
        let _ = format!("{v:#}");
        let _ = format!("{v:+}");
        let _ = format!("{v:-}");
        let _ = format!("{v:012}");
        let _ = format!("{v:w$}");
        let _ = format!("{v:<w$}");
        let _ = format!("{v:^w$}");
        let _ = format!("{v:>w$}");
        let _ = format!("{v:.p$}");
        let _ = format!("{v:.0}");
        let _ = format!("{v:\u{1f600}^w$.p$}");
        let _ = format!("{v:\0<w$.p$}");
        let _ = format!("{v:#>+#0w$.p$}");
        let _ = format!("{v:65535.65535}");
        let _ = v.to_string();
        let mut limited = Limited($rng.range(0, 60));
        let _ = write!(limited, "{v}");
        let mut limited = Limited($rng.range(0, 60));
        let _ = write!(limited, "{v:>w$.p$}");
    }};
}

/// The same for `Debug`.
macro_rules! debug_forms {
    ($rng:expr, $value:expr) => {{
        let v = &$value;
        let w = $rng.range(0, 90);
        let p = $rng.range(0, 90);
        let _ = format!("{v:?}");
        let _ = format!("{v:#?}");
        let _ = format!("{v:+?}");
        let _ = format!("{v:012?}");
        let _ = format!("{v:x?}");
        let _ = format!("{v:#X?}");
        let _ = format!("{v:w$?}");
        let _ = format!("{v:<w$.p$?}");
        let _ = format!("{v:\u{202e}^w$.p$?}");
        let _ = format!("{:?}", Some(v));
        let _ = format!("{:#?}", [v, v]);
        let mut limited = Limited($rng.range(0, 60));
        let _ = write!(limited, "{v:?}");
        let mut limited = Limited($rng.range(0, 60));
        let _ = write!(limited, "{v:#?}");
    }};
}

// ---------------------------------------------------------------------
// error
// ---------------------------------------------------------------------

fn any_attr(rng: &mut Rng) -> Attr {
    match rng.below(6) {
        0 => Attr::U64(edge_u64(rng)),
        1 => Attr::I64(edge_u64(rng) as i64),
        2 => Attr::Bool(rng.bool()),
        3 => Attr::Str(Cow::Borrowed("static \"text\"\n")),
        4 => Attr::from(hostile_text(rng)),
        _ => Attr::from(rng.next_u64() as usize),
    }
}

fn any_error(rng: &mut Rng, depth: usize) -> Error {
    let code = hostile_code(rng);
    let message = hostile_text(rng);
    let mut error = match rng.below(7) {
        0 => Error::invalid_input(code, message),
        1 => Error::invalid_argument(code, message),
        2 => Error::out_of_range(code, message),
        3 => Error::unsupported(code, message),
        4 => Error::internal(code, message),
        5 => Error::new(any_kind(rng), code, "a static message"),
        _ => Error::new(any_kind(rng), code, Cow::Owned(message)),
    };
    for _ in 0..rng.range(0, 40) {
        error = match rng.below(4) {
            0 => error.context(hostile_text(rng)),
            1 => error.context("a static frame"),
            2 => error.with_attr(hostile_key(rng), any_attr(rng)),
            _ => error.with_attr("position", edge_u64(rng)),
        };
    }
    match rng.below(8) {
        0 if depth < 4 => error.with_source(any_error(rng, depth + 1)),
        1 => error.with_source(io::Error::other(hostile_text(rng))),
        2 => error.with_source(Failing),
        3 => error.with_source(fmt::Error),
        4 => error.with_source(io::Error::other(Failing)),
        _ => error,
    }
}

fn use_error(rng: &mut Rng, error: &Error) {
    let kind = error.kind();
    let _ = (error.code(), error.message(), error.is(kind));
    let _ = error.is(any_kind(rng));
    let _ = error.has_code(error.code());
    let _ = error.has_code(&hostile_text(rng));
    let _ = error.contexts().count();
    let _ = error.contexts().map(str::len).sum::<usize>();
    for (key, value) in error.attrs() {
        let _ = (error.attr(key), value.clone() == *value);
        debug_forms!(rng, value);
    }
    let _ = error.attr(&hostile_text(rng));
    let _ = error.attr(hostile_key(rng));
    let _ = error.position();
    let chain = error.chain();
    debug_forms!(rng, chain);
    let mut count = 0;
    for cause in chain.clone() {
        let _ = cause.source();
        count += 1;
    }
    assert!(count <= 33, "the chain is capped");
    let _ = chain.last();
    let root = error.root_cause();
    let _ = root.source();
    let _ = error.find_source::<io::Error>();
    let _ = error.find_source::<Error>();
    let _ = error.find_source::<Failing>();
    let _ = std::error::Error::source(error);
    let report = error.report();
    display_forms!(rng, report);
    debug_forms!(rng, report);
    display_forms!(rng, error);
    debug_forms!(rng, error);
    let copy = error.clone();
    display_forms!(rng, copy);
    drop(copy);
}

/// The plain forms only, for errors whose text is very long.
fn print_error(error: &Error) {
    let _ = error.to_string();
    let _ = format!("{error:?}");
    let _ = format!("{error:#?}");
    let _ = error.report().to_string();
    let _ = format!("{:?}", error.report());
    let _ = format!("{error:>70.40}");
    let _ = error.contexts().count();
    let _ = error.attrs().count();
    let _ = error.chain().count();
    drop(error.clone());
}

fn errors(rng: &mut Rng) {
    for _ in 0..ROUNDS / 2 {
        let error = any_error(rng, 0);
        use_error(rng, &error);
    }
    // Oversized: a message, a frame and an attribute of 1 MiB each.
    let big = "\u{1}é".repeat(BIG / 3);
    let error = Error::new(ErrorKind::Other, "app.a.b", big.clone())
        .context(big.clone())
        .with_attr("text", big.clone())
        .with_source(io::Error::other(big));
    print_error(&error);
    // Past every cap: frames, attributes, causes.
    let mut error = Error::internal("app.a.b", "m");
    for i in 0..200u32 {
        error = error
            .context(format!("frame {i}"))
            .with_attr(hostile_key(rng), i);
    }
    use_error(rng, &error);
    let mut chained = Error::internal("app.a.b", "first");
    for _ in 0..5_000 {
        chained = Error::internal("app.a.b", "next").with_source(chained);
    }
    print_error(&chained);
    use_error(rng, &chained);
    drop(chained);
    // A cause that is the error's own clone, many times over.
    let mut shared = Error::internal("app.a.b", "shared");
    for _ in 0..50 {
        shared = shared.clone().with_source(shared);
    }
    use_error(rng, &shared);
}

fn error_kinds(rng: &mut Rng) {
    for _ in 0..ROUNDS {
        let kind = any_kind(rng);
        let _ = kind.as_str();
        display_forms!(rng, kind);
        debug_forms!(rng, kind);
    }
}

fn echo_and_codes(rng: &mut Rng) {
    for _ in 0..ROUNDS {
        let text = hostile_text(rng);
        let _ = xbase::error::echo(&text);
        let _ = xbase::error::is_valid_code(&text);
        let _ = xbase::error::is_valid_code(hostile_code(rng));
        let _ = xbase::error::echo(hostile_code(rng));
    }
    let big = "\u{202e}\u{1f600}a".repeat(BIG / 8);
    let _ = xbase::error::echo(&big);
    let _ = xbase::error::is_valid_code(&big);
    let _ = xbase::error::is_valid_code(&"a.".repeat(BIG / 2));
    for len in 0..300 {
        let _ = xbase::error::echo(&"é\u{301}".repeat(len));
        let _ = xbase::error::is_valid_code(&format!("a.{}", "b".repeat(len)));
    }
}

fn conversions(rng: &mut Rng) {
    for _ in 0..ROUNDS / 3 {
        let bytes = hostile_bytes(rng, "text é".as_bytes());
        let text = hostile_text(rng);
        let mut made: Vec<Error> = vec![
            io::Error::other(text.clone()).into(),
            io::Error::other(Failing).into(),
            io::Error::from(io::ErrorKind::NotFound).into(),
            io::Error::from_raw_os_error(rng.below(200) as i32).into(),
            io::Error::new(io::ErrorKind::PermissionDenied, any_error(rng, 3)).into(),
            fmt::Error.into(),
        ];
        if let Err(e) = std::str::from_utf8(&bytes) {
            made.push(e.into());
        }
        if let Err(e) = String::from_utf8(bytes.clone()) {
            made.push(e.into());
        }
        if let Err(e) = text.parse::<i64>() {
            made.push(e.into());
        }
        if let Err(e) = text.parse::<f64>() {
            made.push(e.into());
        }
        if let Err(e) = u8::try_from(rng.next_u64() | 0x100) {
            made.push(e.into());
        }
        let later = UNIX_EPOCH + Duration::from_secs(1 + rng.below(1 << 40));
        if let Err(e) = UNIX_EPOCH.duration_since(later) {
            made.push(e.into());
        }
        if let Err(e) = text.parse::<char>() {
            made.push(e.into());
        }
        if let Err(e) = text.parse::<std::net::IpAddr>() {
            made.push(e.into());
        }
        if let Err(e) = Vec::<u8>::new().try_reserve(usize::MAX) {
            made.push(e.into());
        }
        for error in &made {
            use_error(rng, error);
        }

        // `Context`, on results with every kind of error.
        let plain: Result<u8, Error> = Err(any_error(rng, 3));
        let framed = plain.context(hostile_text(rng));
        let framed = framed.with_context(|| hostile_text(rng));
        let framed = framed.context("static");
        use_error(rng, &framed.unwrap_err());
        let io_result: Result<u8, io::Error> = Err(io::Error::other(Failing));
        use_error(rng, &io_result.context(text.clone()).unwrap_err());
        let parsed: Result<u8, _> = text.parse::<u8>();
        if let Err(error) = parsed.with_context(|| "reading a number") {
            use_error(rng, &error);
        }
        let fine: Result<u8, io::Error> = Ok(7);
        assert_eq!(fine.context("unused").ok(), Some(7));
        let fine: Result<u8, Error> = Ok(7);
        assert_eq!(
            fine.with_context(|| -> String { panic!("not called for Ok") })
                .ok(),
            Some(7)
        );
    }
    // 1 MiB of text inside a std error.
    let error: Error = io::Error::other("\u{1b}x".repeat(BIG / 2)).into();
    print_error(&error);
}

fn attrs(rng: &mut Rng) {
    for _ in 0..ROUNDS {
        let n = rng.next_u64();
        let all = [
            Attr::from(n as u8),
            Attr::from(n as u16),
            Attr::from(n as u32),
            Attr::from(n),
            Attr::from(n as usize),
            Attr::from(n as i8),
            Attr::from(n as i16),
            Attr::from(n as i32),
            Attr::from(n as i64),
            Attr::from(n as isize),
            Attr::from(rng.bool()),
            Attr::from("static"),
            Attr::from(hostile_text(rng)),
            Attr::from(u64::MAX),
            Attr::from(i64::MIN),
            Attr::from(usize::MAX),
            Attr::from(isize::MIN),
        ];
        for attr in &all {
            debug_forms!(rng, attr);
            let _ = attr.clone() == *attr;
        }
    }
}

// ---------------------------------------------------------------------
// ct, secret
// ---------------------------------------------------------------------

fn constant_time(rng: &mut Rng) {
    for _ in 0..ROUNDS {
        let a = rng.byte_string();
        let mut b = if rng.bool() {
            a.clone()
        } else {
            rng.byte_string()
        };
        if rng.bool() {
            b = mutate::flip_bit(rng, &b);
        }
        assert_eq!(ct::eq(&a, &b), a == b);
        assert!(ct::eq(&a, &a));
    }
    assert!(ct::eq(&[], &[]));
    let big = rng.bytes(BIG);
    let mut other = big.clone();
    assert!(ct::eq(&big, &other));
    other[BIG - 1] ^= 1;
    assert!(!ct::eq(&big, &other));
    assert!(!ct::eq(&big, &other[..BIG - 1]));
}

fn secrets(rng: &mut Rng) {
    for _ in 0..ROUNDS {
        let bytes = rng.byte_string();
        let text = hostile_text(rng);

        let mut vec_secret = Secret::new(bytes.clone());
        let other = Secret::from(rng.byte_string());
        let _ = vec_secret.eq_ct(&other);
        assert!(vec_secret.eq_ct(&vec_secret.clone()));
        let _ = vec_secret.expose().len();
        vec_secret.expose_mut().extend_from_slice(&bytes);
        vec_secret.expose_mut().shrink_to_fit();
        vec_secret.expose_mut().truncate(rng.range(0, 10));
        debug_forms!(rng, vec_secret);
        drop(vec_secret);

        let mut text_secret = Secret::new(text.clone());
        text_secret.expose_mut().push_str(&text);
        let _ = text_secret.eq_ct(&Secret::from(text.clone()));
        debug_forms!(rng, text_secret);
        let copy = text_secret.clone();
        drop(text_secret);
        drop(copy);

        let boxed: Secret<Box<[u8]>> = Secret::new(bytes.clone().into_boxed_slice());
        let _ = boxed.eq_ct(&boxed.clone());
        debug_forms!(rng, boxed);

        let mut array = Secret::new([rng.next_u8(); 32]);
        array.expose_mut()[0] = 1;
        let _ = array.eq_ct(&Secret::new([0u8; 32]));
        debug_forms!(rng, array);
        let empty = Secret::new([0u8; 0]);
        let _ = empty.eq_ct(&empty.clone());

        let numbers = (
            Secret::new(rng.next_u8()),
            Secret::new(rng.next_u64() as u16),
            Secret::new(rng.next_u64() as u32),
            Secret::new(rng.next_u64()),
            Secret::new(rng.next_u128()),
        );
        debug_forms!(rng, numbers.0);
        debug_forms!(rng, numbers.4);
        let _ = (numbers.1.expose(), numbers.2.clone(), numbers.3.expose());

        // `Wipe`, called directly, on every type that has it.
        let mut v = bytes.clone();
        v.wipe();
        assert!(v.is_empty());
        let mut s = text.clone();
        s.wipe();
        assert!(s.is_empty());
        let mut b = bytes.clone().into_boxed_slice();
        b.wipe();
        assert!(b.iter().all(|&x| x == 0));
        let mut a = [0xAAu8; 67];
        a.wipe();
        assert_eq!(a, [0u8; 67]);
        let mut z = [0u8; 0];
        z.wipe();
        let (mut n8, mut n16, mut n32, mut n64, mut n128) = (1u8, 2u16, 3u32, 4u64, 5u128);
        n8.wipe();
        n16.wipe();
        n32.wipe();
        n64.wipe();
        n128.wipe();
        assert_eq!((n8, n16, n32, n64, n128), (0, 0, 0, 0, 0));
        v.wipe();
        s.wipe();
    }
    // Oversized, and a vector with far more capacity than length.
    let big = Secret::new(rng.bytes(BIG));
    assert!(big.eq_ct(&big.clone()));
    drop(big);
    let mut roomy = Vec::with_capacity(BIG);
    roomy.push(1u8);
    drop(Secret::new(roomy));
    let mut text = String::with_capacity(BIG);
    text.push('é');
    drop(Secret::new(text));
    drop(Secret::new(Vec::<u8>::new()));
    drop(Secret::new(String::new()));
}

// ---------------------------------------------------------------------
// hex, base64, base32
// ---------------------------------------------------------------------

/// A buffer of a size that is often wrong: empty, one short, exact,
/// larger.
fn buffer(rng: &mut Rng, around: usize) -> Vec<u8> {
    let len = match rng.below(6) {
        0 => 0,
        1 => around.saturating_sub(1),
        2 => around,
        3 => around + 1,
        4 => rng.range(0, around.saturating_mul(2).min(4_096)),
        _ => around + rng.range(0, 16),
    };
    vec![0xA5; len]
}

fn hex_codec(rng: &mut Rng) {
    let presets = [hex::LOWER, hex::UPPER, hex::ANY_CASE];
    for _ in 0..ROUNDS {
        let codec = *rng.pick(&presets);
        let data = rng.byte_string();
        let text = hostile_bytes(rng, b"00ffDEADbeef0123456789abcdefABCDEF");

        let _ = hex::encode(&data);
        let _ = hex::encode_upper(&data);
        let _ = hex::decode(&text);
        let _ = hex::decode(String::from_utf8_lossy(&text).as_ref());
        let _ = codec.encode(&data);
        let _ = codec.decode(&text);
        if let Ok(encoded) = codec.encode(&data) {
            let _ = codec.decode(&encoded);
            let _ = hex::decode(mutate::any(rng, encoded.as_bytes()));
        }
        let mut out = buffer(rng, data.len() * 2);
        let _ = codec.encode_into(&data, &mut out);
        let mut out = buffer(rng, text.len() / 2);
        let _ = codec.decode_into(&text, &mut out);
        let _ = codec.encode_into(&data, &mut []);
        let _ = codec.decode_into(&text, &mut []);

        let shown = hex::display(&data);
        display_forms!(rng, shown);
        debug_forms!(rng, shown);
        debug_forms!(rng, codec);
    }
    for &len in LENGTHS {
        let _ = hex::encoded_len(len);
        let _ = hex::decoded_len(len);
    }
    let big = rng.bytes(BIG);
    let encoded = hex::encode(&big).unwrap();
    assert_eq!(hex::decode(&encoded).unwrap(), big);
    let _ = hex::decode(&big);
    let _ = hex::UPPER.decode(&encoded);
    let _ = hex::LOWER.decode(&encoded.as_bytes()[..encoded.len() - 1]);
    let mut out = vec![0u8; BIG];
    let _ = hex::ANY_CASE.decode_into(encoded.as_bytes(), &mut out);
    let _ = hex::ANY_CASE.encode_into(&big, &mut out);
    let _ = hex::display(&big).to_string();
}

fn any_padding(rng: &mut Rng) -> base64::Padding {
    *rng.pick(&[
        base64::Padding::Required,
        base64::Padding::Forbidden,
        base64::Padding::Optional,
    ])
}

fn base64_codec(rng: &mut Rng) {
    let presets = [
        base64::STANDARD,
        base64::STANDARD_NO_PAD,
        base64::URL_SAFE,
        base64::URL_SAFE_NO_PAD,
    ];
    let samples: [&[u8]; 4] = [b"Zm9vYmFy", b"Zm9vYg==", b"-__-", b"Zm9v\nYmFy\n"];
    for _ in 0..ROUNDS {
        let mut codec = *rng.pick(&presets);
        if rng.bool() {
            codec = codec.decode_padding(any_padding(rng));
        }
        if rng.bool() {
            codec = codec.ignore_whitespace(rng.bool());
        }
        let data = rng.byte_string();
        let seed = *rng.pick(&samples);
        let text = hostile_bytes(rng, seed);

        let _ = base64::encode(&data);
        let _ = base64::decode(&text);
        let _ = codec.encode(&data);
        let _ = codec.decode(&text);
        if let Ok(encoded) = codec.encode(&data) {
            let _ = codec.decode(&encoded);
            let _ = codec.decode(mutate::any(rng, encoded.as_bytes()));
            let _ = codec.encoded_len(data.len());
        }
        let mut out = buffer(rng, data.len().div_ceil(3) * 4);
        let _ = codec.encode_into(&data, &mut out);
        let mut out = buffer(rng, codec.decoded_len_max(text.len()));
        let _ = codec.decode_into(&text, &mut out);
        let _ = codec.encode_into(&data, &mut []);
        let _ = codec.decode_into(&text, &mut []);
        debug_forms!(rng, codec);
    }
    for &len in LENGTHS {
        for codec in presets {
            let _ = codec.encoded_len(len);
            let _ = codec.decoded_len_max(len);
        }
    }
    let big = rng.bytes(BIG);
    for codec in presets {
        let encoded = codec.encode(&big).unwrap();
        assert_eq!(codec.decode(&encoded).unwrap(), big);
        let _ = codec.decode(&big);
        let _ = codec.ignore_whitespace(true).decode(vec![b'\n'; BIG]);
        let _ = codec.decode(vec![b'='; BIG]);
        let mut out = vec![0u8; BIG];
        let _ = codec.decode_into(encoded.as_bytes(), &mut out);
        let _ = codec.encode_into(&big, &mut out);
    }
}

fn base32_codec(rng: &mut Rng) {
    let presets = [
        base32::STANDARD,
        base32::STANDARD_NO_PAD,
        base32::HEX,
        base32::HEX_NO_PAD,
        base32::CROCKFORD,
        base32::CROCKFORD_STRICT,
    ];
    let samples: [&[u8]; 5] = [
        b"MZXW6YTBOI======",
        b"MZXW6YTBOI",
        b"CPNMUOJ1E8======",
        b"CSQPYRK1E8",
        b"mzxw6 ytb\noi",
    ];
    for _ in 0..ROUNDS {
        let mut codec = *rng.pick(&presets);
        if rng.bool() {
            codec = codec.decode_padding(any_padding(rng));
        }
        if rng.bool() {
            codec = codec.ignore_case(rng.bool());
        }
        if rng.bool() {
            codec = codec.ignore_whitespace(rng.bool());
        }
        let data = rng.byte_string();
        let seed = *rng.pick(&samples);
        let text = hostile_bytes(rng, seed);

        let _ = base32::encode(&data);
        let _ = base32::decode(&text);
        let _ = codec.encode(&data);
        let _ = codec.decode(&text);
        if let Ok(encoded) = codec.encode(&data) {
            let _ = codec.decode(&encoded);
            let _ = codec.decode(mutate::any(rng, encoded.as_bytes()));
            let _ = codec.encoded_len(data.len());
        }
        let mut out = buffer(rng, data.len().div_ceil(5) * 8);
        let _ = codec.encode_into(&data, &mut out);
        let mut out = buffer(rng, codec.decoded_len_max(text.len()));
        let _ = codec.decode_into(&text, &mut out);
        let _ = codec.encode_into(&data, &mut []);
        let _ = codec.decode_into(&text, &mut []);
        debug_forms!(rng, codec);
    }
    for &len in LENGTHS {
        for codec in presets {
            let _ = codec.encoded_len(len);
            let _ = codec.decoded_len_max(len);
        }
    }
    for (index, codec) in presets.into_iter().enumerate() {
        // 1 MiB through the first preset, a quarter of it through the
        // others: the code is the same, only the alphabet differs.
        let big = rng.bytes(if index == 0 { BIG } else { BIG / 4 });
        let encoded = codec.encode(&big).unwrap();
        assert_eq!(codec.decode(&encoded).unwrap(), big);
        let _ = codec.decode(&big);
        let _ = codec.ignore_whitespace(true).decode(vec![b' '; big.len()]);
        let _ = codec.decode(vec![b'='; big.len()]);
        let mut out = vec![0u8; big.len()];
        let _ = codec.decode_into(encoded.as_bytes(), &mut out);
        let _ = codec.encode_into(&big, &mut out);
    }
}

// ---------------------------------------------------------------------
// random
// ---------------------------------------------------------------------

/// Lengths that an allocation either gets at once or is refused at
/// once (see [`LENGTHS`]).
const HUGE: &[usize] = &[
    usize::MAX,
    usize::MAX - 1,
    usize::MAX / 2 + 1,
    isize::MAX as usize,
    usize::MAX / 4 * 3,
    usize::MAX / 4 * 3 + 2,
    1 << 62,
    1 << 60,
];

fn random_bytes(rng: &mut Rng) {
    for _ in 0..40 {
        let _ = random::ready();
        let mut buf = vec![0u8; rng.len()];
        let _ = random::fill(&mut buf);
        let _ = random::bytes(rng.len());
    }
    let _ = random::fill(&mut []);
    let mut big = vec![0u8; BIG];
    let _ = random::fill(&mut big);
    let _ = random::bytes(BIG);
    for &len in HUGE {
        assert!(random::bytes(len).is_err(), "bytes({len})");
    }
    let _ = random::array::<0>();
    let _ = random::array::<1>();
    let _ = random::array::<16>();
    let _ = random::array::<32>();
    let _ = random::array::<257>();
    let _ = random::array::<65_536>();
}

fn random_numbers(rng: &mut Rng) {
    for _ in 0..40 {
        let _ = (random::u8(), random::u16(), random::u32());
        let _ = (random::u64(), random::u128(), random::bool());
        if let Ok(x) = random::f64() {
            assert!((0.0..1.0).contains(&x));
        }
        let end = edge_u64(rng);
        if let Ok(n) = random::below(end) {
            assert!(n < end);
        }
        let (low, high) = (edge_u64(rng), edge_u64(rng));
        if let Ok(n) = random::between(low, high) {
            assert!(low <= n && n <= high);
        }
        let (low, high) = (edge_u64(rng) as i64, edge_u64(rng) as i64);
        if let Ok(n) = random::between_i64(low, high) {
            assert!(low <= n && n <= high);
        }
    }
    assert!(random::below(0).is_err());
    assert!(random::between(1, 0).is_err());
    assert!(random::between(u64::MAX, 0).is_err());
    assert!(random::between_i64(0, -1).is_err());
    assert!(random::between_i64(i64::MAX, i64::MIN).is_err());
    let _ = random::below(1);
    let _ = random::below(u64::MAX);
    let _ = random::between(0, u64::MAX);
    let _ = random::between(u64::MAX, u64::MAX);
    let _ = random::between_i64(i64::MIN, i64::MAX);
    let _ = random::between_i64(i64::MIN, i64::MIN);
    let _ = random::between_i64(i64::MAX, i64::MAX);
}

fn random_sequences(rng: &mut Rng) {
    for _ in 0..40 {
        let mut items: Vec<String> = (0..rng.range(0, 40)).map(|i| i.to_string()).collect();
        let _ = random::shuffle(&mut items);
        let _ = random::choose(&items);
    }
    let mut none: [u8; 0] = [];
    let _ = random::shuffle(&mut none);
    assert!(matches!(random::choose(&none), Ok(None) | Err(_)));
    let mut one = [7u8];
    let _ = random::shuffle(&mut one);
    let _ = random::choose(&one);
    // Items of size zero, and many items.
    let mut units = [(); 1_000];
    let _ = random::shuffle(&mut units);
    let _ = random::choose(&units);
    let mut many: Vec<u32> = (0..100_000).collect();
    let _ = random::shuffle(&mut many);
    let _ = random::choose(&many);
}

fn random_tokens(rng: &mut Rng) {
    for _ in 0..40 {
        let len = rng.len();
        if let Ok(token) = random::token(len) {
            assert_eq!(token.len(), (len * 4).div_ceil(3));
        }
        if let Ok(token) = random::token_hex(len) {
            assert_eq!(token.len(), len * 2);
        }
    }
    let _ = random::token(0);
    let _ = random::token_hex(0);
    let _ = random::token(BIG);
    let _ = random::token_hex(BIG);
    for &len in HUGE {
        assert!(random::token(len).is_err(), "token({len})");
        assert!(random::token_hex(len).is_err(), "token_hex({len})");
    }
}

// ---------------------------------------------------------------------
// uuid
// ---------------------------------------------------------------------

const UUID_TEXTS: &[&str] = &[
    "017f22e2-79b0-7cc3-98c4-dc0c0c07398f",
    "017F22E2-79B0-7CC3-98C4-DC0C0C07398F",
    "017f22e279b07cc398c4dc0c0c07398f",
    "urn:uuid:017f22e2-79b0-7cc3-98c4-dc0c0c07398f",
    "URN:UUID:017f22e2-79b0-7cc3-98c4-dc0c0c07398f",
    "{017f22e2-79b0-7cc3-98c4-dc0c0c07398f}",
    "{017f22e279b07cc398c4dc0c0c07398f}",
    "00000000-0000-0000-0000-000000000000",
    "ffffffff-ffff-ffff-ffff-ffffffffffff",
];

fn uuid_parsers(rng: &mut Rng) {
    let try_all = |bytes: &[u8]| {
        let _ = Uuid::parse_bytes(bytes);
        let _ = Uuid::from_slice(bytes);
        let _ = Uuid::try_from(bytes);
        if let Ok(text) = std::str::from_utf8(bytes) {
            let _ = Uuid::parse(text);
            let _ = Uuid::parse_lenient(text);
            let _ = Uuid::from_str(text);
            let _ = text.parse::<Uuid>();
            let _ = Uuid::try_from(text);
        }
        let lossy = String::from_utf8_lossy(bytes);
        let _ = Uuid::parse(&lossy);
        let _ = Uuid::parse_lenient(&lossy);
    };
    for _ in 0..ROUNDS * 4 {
        let seed = rng.pick(UUID_TEXTS).as_bytes();
        let bytes = hostile_bytes(rng, seed);
        try_all(&bytes);
    }
    // Every byte value at every position of each form.
    for text in UUID_TEXTS {
        for position in 0..text.len() {
            for byte in [
                0u8, b' ', b'-', b'g', b'G', b'{', b'}', b':', 0x7F, 0x80, 0xC3, 0xFF,
            ] {
                let mut bytes = text.as_bytes().to_vec();
                bytes[position] = byte;
                try_all(&bytes);
            }
        }
        for len in 0..=text.len() {
            try_all(&text.as_bytes()[..len]);
            try_all(&text.as_bytes()[len..]);
        }
    }
    for len in 0..64 {
        try_all(&vec![b'0'; len]);
        try_all(&vec![0xFF; len]);
        try_all(&vec![b'-'; len]);
        try_all("é".repeat(len).as_bytes());
    }
    for fill in [b'0', b'-', b'{', 0xFF, b'u'] {
        try_all(&vec![fill; BIG]);
    }
    let mut prefixed = b"urn:uuid:".to_vec();
    prefixed.extend(vec![b'a'; BIG]);
    try_all(&prefixed);
}

fn use_uuid(rng: &mut Rng, id: Uuid) {
    let _ = (id.as_bytes(), id.to_bytes(), id.to_u128());
    let _ = (id.version(), id.version_number(), id.variant());
    let _ = (id.is_nil(), id.is_max());
    let _ = (id.unix_millis(), id.gregorian_ticks());
    let _ = (id.clock_sequence(), id.node());
    let simple = id.to_simple();
    let urn = id.to_urn();
    let upper = id.to_upper();
    let mut out = [0u8; 36];
    let text = id.encode_into(&mut out).to_string();
    assert_eq!(Uuid::parse(&text).unwrap(), id);
    assert_eq!(Uuid::parse(&upper).unwrap(), id);
    assert_eq!(Uuid::parse_lenient(&simple).unwrap(), id);
    assert_eq!(Uuid::parse_lenient(&urn).unwrap(), id);
    display_forms!(rng, id);
    debug_forms!(rng, id);
    if let Some(version) = id.version() {
        debug_forms!(rng, version);
    }
    let variant = id.variant();
    debug_forms!(rng, variant);
    let bytes: [u8; 16] = id.into();
    let number: u128 = id.into();
    assert_eq!(Uuid::from(bytes), Uuid::from(number));
    let as_ulid = Ulid::from(id);
    assert_eq!(Uuid::from(as_ulid), id);
    let slice: &[u8] = id.as_ref();
    assert_eq!(Uuid::from_slice(slice).unwrap(), id);
}

fn uuid_values(rng: &mut Rng) {
    use_uuid(rng, Uuid::NIL);
    use_uuid(rng, Uuid::MAX);
    use_uuid(rng, Uuid::default());
    for _ in 0..ROUNDS {
        let number = edge_u128(rng);
        let bytes = number.to_be_bytes();
        use_uuid(rng, Uuid::from_u128(number));
        use_uuid(rng, Uuid::from_bytes(bytes));
        use_uuid(rng, Uuid::v4_from_bytes(bytes));
        use_uuid(rng, Uuid::v8_from_bytes(bytes));
        let mut random = [0u8; 10];
        rng.fill(&mut random);
        if let Ok(id) = Uuid::v7_from_parts(edge_u64(rng), random) {
            use_uuid(rng, id);
        }
    }
    // Every version nibble with every variant, at the ends of the time.
    for version in 0..16u128 {
        for variant in 0..4u128 {
            for fill in [0u128, u128::MAX] {
                let mask = (0xF << 76) | (0x3 << 62);
                let number = (fill & !mask) | (version << 76) | (variant << 62);
                use_uuid(rng, Uuid::from_u128(number));
            }
        }
    }
    assert!(Uuid::v7_from_parts(u64::MAX, [0xFF; 10]).is_err());
    assert!(Uuid::v7_from_parts(1 << 48, [0; 10]).is_err());
    assert!(Uuid::v7_from_parts((1 << 48) - 1, [0xFF; 10]).is_ok());
}

fn uuid_generators(rng: &mut Rng) {
    for _ in 0..40 {
        if let Ok(id) = Uuid::v4() {
            use_uuid(rng, id);
        }
        if let Ok(id) = Uuid::v7() {
            use_uuid(rng, id);
        }
    }
    let mut generator = UuidV7Generator::new();
    debug_forms!(rng, generator);
    for _ in 0..40 {
        let _ = generator.next();
    }
    debug_forms!(rng, generator);
    for _ in 0..20 {
        let mut generator = if rng.bool() {
            UuidV7Generator::new()
        } else {
            UuidV7Generator::default()
        };
        let mut last: Option<Uuid> = None;
        let mut high = 0u64;
        for _ in 0..ROUNDS {
            let mut random = [0u8; 10];
            match rng.below(4) {
                0 => random = [0xFF; 10],
                1 => {}
                _ => rng.fill(&mut random),
            }
            let time = edge_u64(rng);
            if let Ok(id) = generator.next_from_parts(time, random) {
                // The order holds except across a time that is more
                // than 10 seconds below the largest one given: that is
                // a corrected clock, and the generator starts again.
                match last {
                    Some(_) if high.saturating_sub(time) > 10_000 => {
                        assert_eq!(id.unix_millis(), i64::try_from(time).ok());
                        high = time;
                    }
                    Some(last) => {
                        assert!(id > last, "the generator went back");
                        high = high.max(time);
                    }
                    None => high = time,
                }
                last = Some(id);
            }
        }
        debug_forms!(rng, generator);
    }
    // The counter, filled at the last millisecond.
    let mut generator = UuidV7Generator::new();
    for _ in 0..5_000 {
        let _ = generator.next_from_parts((1 << 48) - 1, [0xFF; 10]);
    }
    // Full for every time up to 10 seconds below; a time further below
    // is a corrected clock and starts the generator again (finding S4
    // of the security review: it used to be full for ever).
    assert!(generator.next_from_parts((1 << 48) - 1, [0; 10]).is_err());
    assert!(
        generator
            .next_from_parts((1 << 48) - 1 - 10_000, [0; 10])
            .is_err()
    );
    assert!(generator.next_from_parts(0, [0; 10]).is_ok());
    let _ = generator.next();
}

// ---------------------------------------------------------------------
// ulid
// ---------------------------------------------------------------------

const ULID_TEXTS: &[&str] = &[
    "01ARZ3NDEKTSV4RRFFQ69G5FAV",
    "01arz3ndektsv4rrffq69g5fav",
    "00000000000000000000000000",
    "7ZZZZZZZZZZZZZZZZZZZZZZZZZ",
    "8ZZZZZZZZZZZZZZZZZZZZZZZZZ",
    "0IARZ3NDEKTSV4RRFFQ69G5FAV",
    "OlARZ3NDEKTSV4RRFFQ69G5FAU",
];

fn ulid_parsers(rng: &mut Rng) {
    let try_all = |bytes: &[u8]| {
        let _ = Ulid::parse_bytes(bytes);
        if let Ok(text) = std::str::from_utf8(bytes) {
            let _ = Ulid::parse(text);
            let _ = Ulid::parse_lenient(text);
            let _ = Ulid::from_str(text);
            let _ = text.parse::<Ulid>();
            let _ = Ulid::try_from(text);
        }
        let lossy = String::from_utf8_lossy(bytes);
        let _ = Ulid::parse(&lossy);
        let _ = Ulid::parse_lenient(&lossy);
    };
    for _ in 0..ROUNDS * 4 {
        let seed = rng.pick(ULID_TEXTS).as_bytes();
        let bytes = hostile_bytes(rng, seed);
        try_all(&bytes);
    }
    for text in ULID_TEXTS {
        for position in 0..text.len() {
            for byte in 0..=255u8 {
                let mut bytes = text.as_bytes().to_vec();
                bytes[position] = byte;
                try_all(&bytes);
            }
        }
        for len in 0..=text.len() {
            try_all(&text.as_bytes()[..len]);
            try_all(&text.as_bytes()[len..]);
        }
    }
    for len in 0..64 {
        try_all(&vec![b'0'; len]);
        try_all(&vec![0xFF; len]);
        try_all("é".repeat(len).as_bytes());
    }
    for fill in [b'0', b'Z', 0xFF, b'-'] {
        try_all(&vec![fill; BIG]);
    }
}

fn use_ulid(rng: &mut Rng, id: Ulid) {
    let _ = (id.to_u128(), id.to_bytes(), id.unix_millis(), id.random());
    let mut out = [0u8; 26];
    let text = id.encode_into(&mut out).to_string();
    assert_eq!(Ulid::parse(&text).unwrap(), id);
    assert_eq!(Ulid::parse_lenient(&text.to_lowercase()).unwrap(), id);
    assert_eq!(Ulid::parse_bytes(text.as_bytes()).unwrap(), id);
    assert_eq!(Ulid::from_parts(id.unix_millis(), id.random()).unwrap(), id);
    display_forms!(rng, id);
    debug_forms!(rng, id);
    let bytes: [u8; 16] = id.into();
    let number: u128 = id.into();
    assert_eq!(Ulid::from(bytes), Ulid::from(number));
    assert_eq!(Ulid::from(Uuid::from(id)), id);
}

fn ulid_values(rng: &mut Rng) {
    use_ulid(rng, Ulid::MIN);
    use_ulid(rng, Ulid::MAX);
    use_ulid(rng, Ulid::default());
    assert_eq!(Ulid::MAX.unix_millis(), Ulid::MAX_UNIX_MILLIS);
    for _ in 0..ROUNDS {
        let number = edge_u128(rng);
        use_ulid(rng, Ulid::from_u128(number));
        use_ulid(rng, Ulid::from_bytes(number.to_be_bytes()));
        if let Ok(id) = Ulid::from_parts(edge_u64(rng), edge_u128(rng)) {
            use_ulid(rng, id);
        }
    }
    assert!(Ulid::from_parts(u64::MAX, 0).is_err());
    assert!(Ulid::from_parts(1 << 48, 0).is_err());
    assert!(Ulid::from_parts(0, 1 << 80).is_err());
    assert!(Ulid::from_parts(0, u128::MAX).is_err());
    assert!(Ulid::from_parts((1 << 48) - 1, (1 << 80) - 1).is_ok());
}

fn ulid_generators(rng: &mut Rng) {
    for _ in 0..40 {
        if let Ok(id) = Ulid::new() {
            use_ulid(rng, id);
        }
        if let Ok(id) = Ulid::monotonic() {
            use_ulid(rng, id);
        }
    }
    let mut generator = UlidGenerator::new();
    debug_forms!(rng, generator);
    for _ in 0..40 {
        let _ = generator.next();
    }
    debug_forms!(rng, generator);
    for _ in 0..20 {
        let mut generator = if rng.bool() {
            UlidGenerator::new()
        } else {
            UlidGenerator::default()
        };
        let mut last: Option<Ulid> = None;
        let mut high = 0u64;
        for _ in 0..ROUNDS {
            let time = edge_u64(rng);
            if let Ok(id) = generator.next_from_parts(time, edge_u128(rng)) {
                // As for the UUID generator: the order holds except
                // across a corrected clock.
                match last {
                    Some(_) if high.saturating_sub(time) > 10_000 => {
                        assert_eq!(id.unix_millis(), time);
                        high = time;
                    }
                    Some(last) => {
                        assert!(id > last, "the generator went back");
                        high = high.max(time);
                    }
                    None => high = time,
                }
                last = Some(id);
            }
        }
        debug_forms!(rng, generator);
    }
    // The random part, full at the last millisecond.
    let mut generator = UlidGenerator::new();
    let _ = generator.next_from_parts((1 << 48) - 1, (1 << 80) - 1);
    assert!(generator.next_from_parts((1 << 48) - 1, 0).is_err());
    assert!(
        generator
            .next_from_parts((1 << 48) - 1 - 10_000, 0)
            .is_err()
    );
    // More than 10 seconds below: a corrected clock (finding S4 of the
    // security review).
    assert!(generator.next_from_parts(0, 0).is_ok());
    let _ = generator.next();
}

// ---------------------------------------------------------------------
// log
// ---------------------------------------------------------------------

const LEVELS: [Level; 5] = [
    Level::Trace,
    Level::Debug,
    Level::Info,
    Level::Warn,
    Level::Error,
];

const FILTERS: [LevelFilter; 6] = [
    LevelFilter::Trace,
    LevelFilter::Debug,
    LevelFilter::Info,
    LevelFilter::Warn,
    LevelFilter::Error,
    LevelFilter::Off,
];

fn log_levels(rng: &mut Rng) {
    for level in LEVELS {
        let _ = level.as_str();
        display_forms!(rng, level);
        debug_forms!(rng, level);
        let filter = LevelFilter::from(level);
        debug_forms!(rng, filter);
        assert_eq!(level.as_str().parse::<Level>().unwrap(), level);
        assert_eq!(level.as_str().parse::<LevelFilter>().unwrap(), filter);
    }
    let samples: [&[u8]; 8] = [
        b"trace", b"DEBUG", b"Info", b"warn", b"error", b"off", b"OFF", b"warning",
    ];
    for _ in 0..ROUNDS * 2 {
        let seed = *rng.pick(&samples);
        let bytes = hostile_bytes(rng, seed);
        let text = String::from_utf8_lossy(&bytes);
        let _ = text.parse::<Level>();
        let _ = text.parse::<LevelFilter>();
        let _ = Level::from_str(&hostile_text(rng));
        let _ = LevelFilter::from_str(&hostile_text(rng));
    }
    let big = "info".repeat(BIG / 4);
    let _ = big.parse::<Level>();
    let _ = big.parse::<LevelFilter>();
    let _ = "İnfo".parse::<Level>();
    let _ = "ınfo".parse::<LevelFilter>();
}

/// Values of every kind for a record. The ones that misbehave are in
/// the list too: a log call must survive them.
struct Stock {
    text: String,
    bytes: Vec<u8>,
    error: Error,
    io_error: io::Error,
    secret: Secret<String>,
    cow: Cow<'static, str>,
    some: Option<u64>,
    none: Option<String>,
    key: String,
    target: String,
    message: String,
}

impl Stock {
    fn new(rng: &mut Rng) -> Stock {
        Stock {
            text: hostile_text(rng),
            bytes: rng.byte_string(),
            error: any_error(rng, 0),
            io_error: io::Error::other(hostile_text(rng)),
            secret: Secret::new(String::from("never-panic-secret")),
            cow: Cow::Owned(hostile_text(rng)),
            some: Some(edge_u64(rng)),
            none: None,
            key: match rng.below(6) {
                0 => String::new(),
                1 => String::from("password"),
                2 => "k".repeat(rng.range(1, 200)),
                3 => String::from("ts"),
                _ => hostile_text(rng),
            },
            target: hostile_text(rng),
            message: hostile_text(rng),
        }
    }

    fn value(&self, rng: &mut Rng) -> Value<'_> {
        match rng.below(26) {
            0 => Value::Null,
            1 => Value::Bool(rng.bool()),
            2 => Value::I64(edge_u64(rng) as i64),
            3 => Value::U64(edge_u64(rng)),
            4 => Value::F64(*rng.pick(&[
                0.0,
                -0.0,
                0.1,
                1e300,
                -1e-300,
                f64::NAN,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::MAX,
                f64::MIN_POSITIVE,
            ])),
            5 => Value::F32(*rng.pick(&[
                0.1f32,
                f32::NAN,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::MAX,
                -0.0,
            ])),
            6 => Value::Str(&self.text),
            7 => Value::Bytes(&self.bytes),
            8 => Value::Display(&self.text),
            9 => Value::Debug(&self.text),
            10 => Value::Error(&self.error),
            11 => Value::Error(&self.io_error),
            12 => Value::Redacted,
            13 => Value::Display(&Failing),
            14 => Value::Debug(&Failing),
            15 => Value::Display(&Panicking),
            16 => Value::Debug(&Panicking),
            17 => Value::Display(&Endless),
            18 => Value::Error(&Failing),
            19 => self.secret.to_value(),
            20 => self.cow.to_value(),
            21 => self.some.to_value(),
            22 => self.none.to_value(),
            23 => self.error.to_value(),
            24 => xbase::log::display(&self.text).into_value(),
            _ => xbase::log::debug(&self.bytes).into(),
        }
    }

    fn fields(&self, rng: &mut Rng) -> Vec<Field<'_>> {
        let count = match rng.below(8) {
            0 => 0,
            1 => rng.range(60, 70),
            2 => rng.range(100, 300),
            _ => rng.range(1, 8),
        };
        (0..count)
            .map(|_| {
                let key: &str = match rng.below(5) {
                    0 => &self.key,
                    1 => "user",
                    2 => "token",
                    3 => "",
                    _ => &self.text,
                };
                Field::new(key, self.value(rng))
            })
            .collect()
    }

    fn message(&self, rng: &mut Rng) -> &dyn fmt::Display {
        match rng.below(8) {
            0 => &Failing,
            1 => &Panicking,
            2 => &Endless,
            _ => &self.message,
        }
    }
}

fn log_values(rng: &mut Rng) {
    for _ in 0..ROUNDS {
        let stock = Stock::new(rng);
        let n = rng.next_u64();
        let c = rng.char();
        let text: &str = &stock.text;
        let (flag, float, double) = (rng.bool(), n as f32, f64::from_bits(n));
        let (i8v, i16v, i32v, i64v, isizev) = (n as i8, n as i16, n as i32, n as i64, n as isize);
        let (u8v, u16v, u32v, usizev) = (n as u8, n as u16, n as u32, n as usize);
        let (reference, some_secret) = (&&n, Some(&stock.secret));
        let (shown, debugged) = (
            xbase::log::display(&stock.text),
            xbase::log::debug(&stock.bytes),
        );
        let redacted = Value::Redacted;
        let values = [
            flag.to_value(),
            i8v.to_value(),
            i16v.to_value(),
            i32v.to_value(),
            i64v.to_value(),
            isizev.to_value(),
            u8v.to_value(),
            u16v.to_value(),
            u32v.to_value(),
            n.to_value(),
            usizev.to_value(),
            float.to_value(),
            double.to_value(),
            c.to_value(),
            text.to_value(),
            stock.text.to_value(),
            stock.cow.to_value(),
            stock.some.to_value(),
            stock.none.to_value(),
            reference.to_value(),
            stock.error.to_value(),
            stock.secret.to_value(),
            some_secret.to_value(),
            redacted.to_value(),
            xbase::log::redacted(),
            shown.to_value(),
            debugged.to_value(),
            shown.into_value(),
            debugged.into_value(),
            Value::from(xbase::log::display(&Failing)),
            Value::from(xbase::log::debug(&Failing)),
        ];
        for value in values {
            let field = Field::new(&stock.key, value.clone());
            let _ = (field.key().len(), field.value().to_value());
            let copy = field.clone();
            let _ = copy.key();
        }
    }
}

/// A sink that reads every part of the record, and misbehaves when the
/// target asks for it.
struct Reader;

impl Sink for Reader {
    fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
        let _ = (record.level(), record.target().len(), record.time());
        let mut limited = Limited(4_096);
        let _ = write!(limited, "{}", record.message());
        for field in record.fields() {
            let _ = (field.key(), field.value().to_value());
        }
        match record.target() {
            "panic" => panic!("a sink of the caller panics"),
            "error" => {
                Err(Error::internal("app.sink.failed", "the sink failed").with_source(Failing))
            }
            "again" => {
                // A sink that logs: dropped by the re-entry guard.
                xbase::error!("from inside a sink");
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn flush(&self) -> xbase::Result<()> {
        Err(Error::internal("app.sink.failed", "flush failed"))
    }
}

fn log_loggers(rng: &mut Rng) {
    for _ in 0..ROUNDS {
        let stock = Stock::new(rng);
        let logger = Logger::new(Reader).with_level(*rng.pick(&FILTERS));
        let copy = logger.clone();
        copy.set_level(*rng.pick(&FILTERS));
        assert_eq!(logger.level(), copy.level());
        let level = *rng.pick(&LEVELS);
        let _ = logger.enabled(level);
        let fields = stock.fields(rng);
        let target: &str = match rng.below(6) {
            0 => "panic",
            1 => "error",
            2 => "again",
            _ => &stock.target,
        };
        logger.log(level, target, stock.message(rng), &fields);
        copy.log(Level::Error, target, &"plain", &[]);
        logger.flush();
        drop(logger);
        copy.flush();
    }
}

/// Writers that misbehave in every way a writer can.
struct Writer {
    mode: u8,
    calls: usize,
}

impl io::Write for Writer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.calls += 1;
        match self.mode {
            0 => Ok(buf.len()),
            1 => Ok(1.min(buf.len())),
            2 => Ok(0),
            3 => Err(io::Error::from(io::ErrorKind::Interrupted)),
            4 if self.calls % 3 != 0 => Err(io::Error::from(io::ErrorKind::Interrupted)),
            4 => Ok(buf.len()),
            5 => Err(io::Error::other("the disk is full")),
            6 => panic!("a writer of the caller panics"),
            7 => Ok(buf.len() + 1),
            8 => Ok(usize::MAX),
            _ => Err(io::Error::other(Failing)),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.mode {
            5 => Err(io::Error::other("flush failed")),
            6 => panic!("a writer of the caller panics in flush"),
            _ => Ok(()),
        }
    }
}

fn clock_epoch() -> SystemTime {
    UNIX_EPOCH
}

fn clock_before_1970() -> SystemTime {
    UNIX_EPOCH
        .checked_sub(Duration::new(100_000_000_000, 999_999_999))
        .unwrap_or(UNIX_EPOCH)
}

fn clock_far() -> SystemTime {
    UNIX_EPOCH
        .checked_add(Duration::from_secs(i64::MAX as u64 / 2))
        .unwrap_or(UNIX_EPOCH)
}

fn clock_panics() -> SystemTime {
    panic!("a clock of the caller panics")
}

const CLOCKS: [fn() -> SystemTime; 5] = [
    clock_epoch,
    clock_before_1970,
    clock_far,
    SystemTime::now,
    clock_panics,
];

const CAPS: [usize; 9] = [0, 1, 2, 3, 64, 2_048, 65_536, 65_537, usize::MAX];

fn log_sinks(rng: &mut Rng) {
    for round in 0..ROUNDS / 2 {
        let stock = Stock::new(rng);
        let words_owned: Vec<String> = (0..rng.range(0, 4)).map(|_| hostile_text(rng)).collect();
        let mut words: Vec<&str> = words_owned.iter().map(String::as_str).collect();
        words.extend(["", "İ", "user", "_-. "]);
        let writer = Writer {
            mode: rng.below(10) as u8,
            calls: 0,
        };
        let memory = if rng.bool() {
            MemorySink::text()
        } else {
            MemorySink::json()
        };
        let logger = match rng.below(3) {
            0 => {
                let mut sink = TextSink::new(writer);
                if rng.bool() {
                    sink = sink.timestamps(rng.bool());
                }
                if rng.bool() {
                    sink = sink.clock(*rng.pick(&CLOCKS));
                }
                if rng.bool() {
                    sink = sink.redact_keys(&words);
                }
                if rng.bool() {
                    sink = sink.default_redaction(rng.bool());
                }
                if rng.bool() {
                    sink = sink.max_value_bytes(*rng.pick(&CAPS));
                }
                Logger::new(sink)
            }
            1 => {
                let mut sink = JsonSink::new(writer);
                if rng.bool() {
                    sink = sink.timestamps(rng.bool());
                }
                if rng.bool() {
                    sink = sink.clock(*rng.pick(&CLOCKS));
                }
                if rng.bool() {
                    sink = sink.redact_keys(&words);
                }
                if rng.bool() {
                    sink = sink.default_redaction(rng.bool());
                }
                if rng.bool() {
                    sink = sink.max_value_bytes(*rng.pick(&CAPS));
                }
                Logger::new(sink)
            }
            _ => Logger::new(memory.clone()),
        }
        .with_level(LevelFilter::Trace);
        for _ in 0..rng.range(1, 4) {
            let fields = stock.fields(rng);
            logger.log(
                *rng.pick(&LEVELS),
                &stock.target,
                stock.message(rng),
                &fields,
            );
        }
        logger.flush();
        for line in memory.lines() {
            assert!(line.len() <= 65_536, "a line over the cap");
            assert!(!line.contains("never-panic-secret"));
        }
        if round % 7 == 0 {
            memory.clear();
            assert!(memory.lines().is_empty());
        }
        // The sink traits, called directly with a record: only a sink
        // sees one, so a small sink hands it on.
        struct Forward<S: Sink>(S);
        impl<S: Sink> Sink for Forward<S> {
            fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
                let first = self.0.write(record);
                let _ = self.0.write(record);
                let _ = self.0.flush();
                first
            }
        }
        let mut fields = stock.fields(rng);
        fields.truncate(12);
        let message = stock.message(rng);
        let level = *rng.pick(&LEVELS);
        Logger::new(Forward(TextSink::new(io::sink()))).log(level, &stock.target, message, &fields);
        Logger::new(Forward(JsonSink::new(io::sink()))).log(level, &stock.target, message, &fields);
        Logger::new(Forward(MemorySink::json())).log(level, &stock.target, message, &fields);
        Logger::new(Forward(MemorySink::text())).log(level, &stock.target, message, &fields);
    }
    // The four sinks on the real streams are built and given their
    // options. Nothing is written through them here (their level is
    // `Off`), so the test output stays clean; flushing is harmless.
    for logger in [
        Logger::new(TextSink::stderr().timestamps(false).max_value_bytes(0)),
        Logger::new(TextSink::stdout().default_redaction(false)),
        Logger::new(JsonSink::stderr().redact_keys(&["x"])),
        Logger::new(JsonSink::stdout().clock(clock_epoch)),
    ] {
        let logger = logger.with_level(LevelFilter::Off);
        logger.log(Level::Error, "t", &"not written", &[]);
        logger.flush();
    }
    // More lines than a memory sink keeps.
    let memory = MemorySink::text();
    let logger = Logger::new(memory.clone());
    for i in 0..10_050u32 {
        logger.log(Level::Info, "t", &"m", &[Field::new("i", i.to_value())]);
    }
    assert_eq!(memory.lines().len(), 10_000);
    // Oversized: a message, a target, a key and a value of 1 MiB each.
    let big = "\u{1}\"é".repeat(BIG / 4);
    for memory in [MemorySink::text(), MemorySink::json()] {
        let logger = Logger::new(memory.clone());
        let fields = [
            Field::new(&big, Value::Str(&big)),
            Field::new("bytes", Value::Bytes(big.as_bytes())),
        ];
        logger.log(Level::Warn, &big, &big, &fields);
        let lines = memory.lines();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].len() <= 65_536);
    }
}

fn log_global(rng: &mut Rng) {
    use xbase::log;
    // Everything here is written with the level `Off` or into memory,
    // so that nothing reaches the real stderr of the test program.
    let before = log::stats();
    debug_forms!(rng, before);
    for _ in 0..40 {
        log::init(LevelFilter::Off);
        assert_eq!(log::level(), LevelFilter::Off);
        assert!(!log::enabled(Level::Error));
        log::init_json(LevelFilter::Off);
        let _ = log::logger();
        log::flush();
        let memory = MemorySink::json();
        let replaced = log::set_logger(Logger::new(memory.clone()).with_level(LevelFilter::Off));
        drop(replaced);
        log::set_level(*rng.pick(&FILTERS));
        let _ = log::level();
        for level in LEVELS {
            let _ = log::enabled(level);
            let _ = log::__enabled(level);
        }
        let stock = Stock::new(rng);
        let fields = stock.fields(rng);
        log::__log(
            *rng.pick(&LEVELS),
            &stock.target,
            stock.message(rng),
            &fields,
        );
        let guard = log::flush_guard();
        debug_forms!(rng, guard);
        drop(guard);
        let _ = log::stats();

        // Scopes on this thread: nested, dropped in and out of order.
        let first = log::scoped(Logger::new(MemorySink::text()));
        debug_forms!(rng, first);
        let second = log::scoped(Logger::new(Reader).with_level(LevelFilter::Trace));
        let third = log::scoped(Logger::new(MemorySink::json()).with_level(LevelFilter::Off));
        log::__log(Level::Error, "panic", &Panicking, &fields);
        log::flush();
        if rng.bool() {
            drop(first);
            drop(third);
            drop(second);
        } else {
            drop(third);
            drop(second);
            drop(first);
        }
        let cleared = log::clear_logger();
        drop(cleared);
        assert!(log::clear_logger().is_none() || log::logger().is_none());
        log::flush();
    }
    for name in [
        "", "a", "r#type", "r#", "r#r#x", "type", "é", "r#é", "\n", "password",
    ] {
        let key = log::__key(name);
        assert!(key.len() <= name.len());
    }
    let _ = log::__key(leak("k".repeat(10_000)));
    let _ = log::__key(leak(hostile_text(rng)));
    let after = log::stats();
    assert!(after.sink_panics >= before.sink_panics);
    // A scope on a thread that ends while guards are still open.
    std::thread::spawn(|| {
        std::mem::forget(xbase::log::scoped(Logger::new(MemorySink::text())));
        let _kept = xbase::log::scoped(Logger::new(MemorySink::json()));
        xbase::info!("a thread ends inside a scope");
    })
    .join()
    .unwrap();
}

fn log_macros(rng: &mut Rng) {
    for round in 0..ROUNDS {
        let stock = Stock::new(rng);
        let memory = if rng.bool() {
            MemorySink::text()
        } else {
            MemorySink::json()
        };
        let _scope =
            xbase::log::scoped(Logger::new(memory.clone()).with_level(*rng.pick(&FILTERS)));
        let level = *rng.pick(&LEVELS);
        let n = rng.next_u64();
        xbase::log!(level, stock.message, n = n, text = stock.text);
        xbase::log!(target: stock.target, level, stock.message(rng), secret = stock.secret);
        xbase::log!(
            level,
            Failing,
            a = stock.some,
            b = stock.none,
            c = stock.cow,
        );
        xbase::trace!(stock.message, error = stock.error);
        xbase::trace!(target: "t", "m", r#type = n as i8, r#fn = rng.bool());
        xbase::debug!(format_args!("{} {}", stock.text, n), c = rng.char());
        xbase::debug!(target: &stock.target, Endless);
        xbase::info!(stock.message, password = stock.text, f = f64::from_bits(n));
        xbase::info!(target: stock.target.as_str(), Panicking, k = 1);
        xbase::warn!("m", shown = xbase::log::display(&Failing));
        xbase::warn!(target: "t", "m", shown = xbase::log::debug(&Panicking));
        xbase::error!(stock.message, endless = xbase::log::display(&Endless));
        xbase::error!(target: "t", stock.message(rng), v = stock.value(rng));
        for line in memory.lines() {
            assert!(line.len() <= 65_536);
            assert!(!line.contains("never-panic-secret"));
        }
        if round == 0 {
            // With no logger at all for the thread or the program.
            drop(_scope);
            xbase::error!(stock.message, n = n);
        }
    }
}
