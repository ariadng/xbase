// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The table of every error code of xbase (proposal 4.4).
//!
//! A code is a promise: once released it keeps its text and its meaning.
//! This test fails when a code is changed, removed or added without the
//! table below being changed too. Changing the table is then a decision
//! made on purpose, and belongs in the changelog.

use std::collections::HashSet;

use xbase::error::{codes, is_valid_code};
use xbase::{Error, ErrorKind};

/// Every code: the constant, its pinned text, and the kind the proposal
/// gives it (`None` where the kind comes from somewhere else).
const TABLE: &[(&str, &str, Option<ErrorKind>)] = &[
    (codes::ERROR_BAD_CODE, "xbase.error.bad_code", None),
    (
        codes::ALLOC_FAILED,
        "xbase.alloc.failed",
        Some(ErrorKind::OutOfMemory),
    ),
    (
        codes::ENCODING_TOO_LONG,
        "xbase.encoding.too_long",
        Some(ErrorKind::LimitExceeded),
    ),
    (
        codes::ENCODING_BUFFER_TOO_SMALL,
        "xbase.encoding.buffer_too_small",
        Some(ErrorKind::InvalidArgument),
    ),
    (
        codes::HEX_ODD_LENGTH,
        "xbase.hex.odd_length",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::HEX_INVALID_CHAR,
        "xbase.hex.invalid_char",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::BASE64_INVALID_LENGTH,
        "xbase.base64.invalid_length",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::BASE64_INVALID_CHAR,
        "xbase.base64.invalid_char",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::BASE64_INVALID_PADDING,
        "xbase.base64.invalid_padding",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::BASE64_TRAILING_BITS,
        "xbase.base64.trailing_bits",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::BASE32_INVALID_LENGTH,
        "xbase.base32.invalid_length",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::BASE32_INVALID_CHAR,
        "xbase.base32.invalid_char",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::BASE32_INVALID_PADDING,
        "xbase.base32.invalid_padding",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::BASE32_TRAILING_BITS,
        "xbase.base32.trailing_bits",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::RANDOM_UNSUPPORTED,
        "xbase.random.unsupported",
        Some(ErrorKind::Unsupported),
    ),
    (
        codes::RANDOM_UNAVAILABLE,
        "xbase.random.unavailable",
        Some(ErrorKind::Unavailable),
    ),
    (
        codes::RANDOM_NOT_A_DEVICE,
        "xbase.random.not_a_device",
        Some(ErrorKind::Unavailable),
    ),
    (
        codes::RANDOM_READ_FAILED,
        "xbase.random.read_failed",
        Some(ErrorKind::Unavailable),
    ),
    (
        codes::RANDOM_EMPTY_RANGE,
        "xbase.random.empty_range",
        Some(ErrorKind::InvalidArgument),
    ),
    (
        codes::CLOCK_BEFORE_EPOCH,
        "xbase.clock.before_epoch",
        Some(ErrorKind::OutOfRange),
    ),
    (
        codes::CLOCK_TOO_FAR,
        "xbase.clock.too_far",
        Some(ErrorKind::OutOfRange),
    ),
    (
        codes::UUID_INVALID_LENGTH,
        "xbase.uuid.invalid_length",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::UUID_INVALID_CHAR,
        "xbase.uuid.invalid_char",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::UUID_INVALID_FORMAT,
        "xbase.uuid.invalid_format",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::UUID_EXHAUSTED,
        "xbase.uuid.exhausted",
        Some(ErrorKind::Exhausted),
    ),
    (
        codes::ULID_INVALID_LENGTH,
        "xbase.ulid.invalid_length",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::ULID_INVALID_CHAR,
        "xbase.ulid.invalid_char",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::ULID_OVERFLOW,
        "xbase.ulid.overflow",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::ULID_INVALID_PARTS,
        "xbase.ulid.invalid_parts",
        Some(ErrorKind::InvalidArgument),
    ),
    (
        codes::ULID_EXHAUSTED,
        "xbase.ulid.exhausted",
        Some(ErrorKind::Exhausted),
    ),
    (
        codes::LOG_INVALID_LEVEL,
        "xbase.log.invalid_level",
        Some(ErrorKind::InvalidInput),
    ),
    (codes::INTERNAL, "xbase.internal", Some(ErrorKind::Internal)),
    (codes::STD_IO, "std.io", None),
    (codes::STD_FMT, "std.fmt", Some(ErrorKind::Other)),
    (codes::STD_UTF8, "std.utf8", Some(ErrorKind::InvalidInput)),
    (
        codes::STD_PARSE_INT,
        "std.parse_int",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::STD_PARSE_FLOAT,
        "std.parse_float",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::STD_PARSE_CHAR,
        "std.parse_char",
        Some(ErrorKind::InvalidInput),
    ),
    (
        codes::STD_INT_CONVERSION,
        "std.int_conversion",
        Some(ErrorKind::InvalidInput),
    ),
    (codes::STD_TIME, "std.time", Some(ErrorKind::OutOfRange)),
    (
        codes::STD_ADDR_PARSE,
        "std.addr_parse",
        Some(ErrorKind::InvalidInput),
    ),
    (codes::STD_ALLOC, "std.alloc", Some(ErrorKind::OutOfMemory)),
];

#[test]
fn every_code_has_its_pinned_text() {
    // E23
    assert_eq!(TABLE.len(), 42);
    for &(constant, text, _) in TABLE {
        assert_eq!(constant, text);
    }
}

#[test]
fn the_list_of_all_codes_is_the_table() {
    // E23
    let pinned: Vec<&str> = TABLE.iter().map(|&(_, text, _)| text).collect();
    assert_eq!(codes::ALL, pinned.as_slice());
}

#[test]
fn every_code_is_valid_and_unique() {
    // E23
    let mut seen = HashSet::new();
    for &(_, text, _) in TABLE {
        assert!(is_valid_code(text), "{text}");
        assert!(seen.insert(text), "{text} is there twice");
        assert!(
            text.starts_with("xbase.") || text.starts_with("std."),
            "{text}"
        );
        // `Error::new` takes it as it is.
        let error = Error::new(ErrorKind::Other, text, "m");
        assert_eq!(error.code(), text);
        assert!(error.has_code(text));
        assert_eq!(error.attr("bad_code"), None);
    }
}

#[test]
fn the_codes_that_exist_today_carry_their_kind() {
    // E23
    // Only the errors the foundation can make are checked here. The
    // packages that make the others check the kind in their own tests.
    let made: Vec<Error> = vec![
        Error::new(ErrorKind::Timeout, "Bad Code", "m"),
        std::fmt::Error.into(),
        "x".parse::<u8>().unwrap_err().into(),
        "x".parse::<f64>().unwrap_err().into(),
        "xy".parse::<char>().unwrap_err().into(),
        u8::try_from(-1i8).unwrap_err().into(),
        "x".parse::<std::net::IpAddr>().unwrap_err().into(),
        String::from_utf8(vec![0xFF]).unwrap_err().into(),
        Vec::<u8>::new().try_reserve(usize::MAX).unwrap_err().into(),
        "loud".parse::<xbase::log::Level>().unwrap_err(),
    ];
    let mut checked = 0;
    for error in &made {
        let row = TABLE.iter().find(|&&(_, text, _)| text == error.code());
        let &(_, text, kind) =
            row.unwrap_or_else(|| panic!("{} is not in the table", error.code()));
        match kind {
            Some(kind) => assert_eq!(error.kind(), kind, "{text}"),
            // `xbase.error.bad_code` keeps the kind that was given.
            None => assert_eq!(error.kind(), ErrorKind::Timeout, "{text}"),
        }
        checked += 1;
    }
    assert_eq!(checked, made.len());
}
