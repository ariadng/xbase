// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The rules for error codes, and the codes of xbase.

use crate::limits::MAX_CODE_BYTES;
use crate::util::escape::write_plain_escaped;

/// True when `code` follows the rules for an error code: two or more
/// parts joined by `.`, each part a lower-case ASCII letter followed by
/// lower-case ASCII letters, digits or `_`, and 64 bytes at most in all.
///
/// [`Error::new`](crate::Error::new) replaces a code that breaks the
/// rules, so a library should check each of its code constants with this
/// function in a unit test.
///
/// # Examples
///
/// ```
/// use xbase::error::is_valid_code;
///
/// assert!(is_valid_code("xbase.hex.odd_length"));
/// assert!(is_valid_code("mylib.parse"));
/// assert!(!is_valid_code("mylib"));
/// assert!(!is_valid_code("MyLib.Parse"));
/// assert!(!is_valid_code("mylib..parse"));
/// assert!(!is_valid_code("mylib.1st"));
/// ```
pub fn is_valid_code(code: &str) -> bool {
    if code.len() > MAX_CODE_BYTES {
        return false;
    }
    let mut parts = 0usize;
    for part in code.split('.') {
        let mut bytes = part.bytes();
        if !matches!(bytes.next(), Some(b'a'..=b'z')) {
            return false;
        }
        if !bytes.all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_')) {
            return false;
        }
        parts = parts.saturating_add(1);
    }
    parts >= 2
}

/// The text kept in the attribute `bad_code`: the first 64 bytes of the
/// given code (fewer when a character would be split), escaped.
pub(super) fn escaped_bad_code(code: &str) -> String {
    let mut end = 0usize;
    for (index, c) in code.char_indices() {
        let after = index.saturating_add(c.len_utf8());
        if after > MAX_CODE_BYTES {
            break;
        }
        end = after;
    }
    let mut out = String::new();
    // Writing into a `String` cannot fail.
    let _ = write_plain_escaped(&mut out, code.get(..end).unwrap_or(""));
    out
}

/// Every error code that xbase itself uses.
///
/// A code is stable: once released it keeps its meaning. Compare with
/// [`Error::has_code`](crate::Error::has_code).
///
/// # Examples
///
/// ```
/// use xbase::error::{codes, is_valid_code};
///
/// assert_eq!(codes::HEX_ODD_LENGTH, "xbase.hex.odd_length");
/// assert!(codes::ALL.iter().all(|code| is_valid_code(code)));
///
/// let error: xbase::Error = std::fmt::Error.into();
/// assert!(error.has_code(codes::STD_FMT));
/// ```
pub mod codes {
    /// A code that breaks the rules was passed to `Error::new`. The kind
    /// is the one that was given. Attribute `bad_code`.
    pub const ERROR_BAD_CODE: &str = "xbase.error.bad_code";
    /// An allocation was refused. Kind `OutOfMemory`.
    pub const ALLOC_FAILED: &str = "xbase.alloc.failed";
    /// A length computation overflowed `usize`. Kind `LimitExceeded`.
    pub const ENCODING_TOO_LONG: &str = "xbase.encoding.too_long";
    /// An output buffer is too short. Kind `InvalidArgument`. Attributes
    /// `needed` and `got`.
    pub const ENCODING_BUFFER_TOO_SMALL: &str = "xbase.encoding.buffer_too_small";
    /// Hex text with an odd number of characters. Kind `InvalidInput`.
    pub const HEX_ODD_LENGTH: &str = "xbase.hex.odd_length";
    /// A character that is not a hex digit. Kind `InvalidInput`.
    /// Attribute `position`.
    pub const HEX_INVALID_CHAR: &str = "xbase.hex.invalid_char";
    /// Base64 text of a length that no valid text has. Kind `InvalidInput`.
    pub const BASE64_INVALID_LENGTH: &str = "xbase.base64.invalid_length";
    /// A character outside the base64 alphabet, white space that is not
    /// allowed, or `=` in a wrong place. Kind `InvalidInput`. Attribute
    /// `position`.
    pub const BASE64_INVALID_CHAR: &str = "xbase.base64.invalid_char";
    /// Missing, extra or forbidden base64 padding. Kind `InvalidInput`.
    pub const BASE64_INVALID_PADDING: &str = "xbase.base64.invalid_padding";
    /// The unused bits of the last base64 character are not zero. Kind
    /// `InvalidInput`.
    pub const BASE64_TRAILING_BITS: &str = "xbase.base64.trailing_bits";
    /// Base32 text of a length that no valid text has. Kind `InvalidInput`.
    pub const BASE32_INVALID_LENGTH: &str = "xbase.base32.invalid_length";
    /// A character outside the base32 alphabet, white space that is not
    /// allowed, or `=` in a wrong place. Kind `InvalidInput`. Attribute
    /// `position`.
    pub const BASE32_INVALID_CHAR: &str = "xbase.base32.invalid_char";
    /// Missing, extra or forbidden base32 padding. Kind `InvalidInput`.
    pub const BASE32_INVALID_PADDING: &str = "xbase.base32.invalid_padding";
    /// The unused bits of the last base32 character are not zero. Kind
    /// `InvalidInput`.
    pub const BASE32_TRAILING_BITS: &str = "xbase.base32.trailing_bits";
    /// No random source of the operating system on this platform. Kind
    /// `Unsupported`.
    pub const RANDOM_UNSUPPORTED: &str = "xbase.random.unsupported";
    /// The random device cannot be opened. Kind `Unavailable`.
    pub const RANDOM_UNAVAILABLE: &str = "xbase.random.unavailable";
    /// The opened file is not the expected random device. Kind
    /// `Unavailable`.
    pub const RANDOM_NOT_A_DEVICE: &str = "xbase.random.not_a_device";
    /// Reading the random device failed or hit the end of the file. Kind
    /// `Unavailable`.
    pub const RANDOM_READ_FAILED: &str = "xbase.random.read_failed";
    /// A range with nothing in it was asked for. Kind `InvalidArgument`.
    pub const RANDOM_EMPTY_RANGE: &str = "xbase.random.empty_range";
    /// The system clock is before 1970. Kind `OutOfRange`.
    pub const CLOCK_BEFORE_EPOCH: &str = "xbase.clock.before_epoch";
    /// The time does not fit 48 bits of milliseconds. Kind `OutOfRange`.
    pub const CLOCK_TOO_FAR: &str = "xbase.clock.too_far";
    /// UUID text or bytes of a wrong length. Kind `InvalidInput`.
    pub const UUID_INVALID_LENGTH: &str = "xbase.uuid.invalid_length";
    /// A character in UUID text that is not a hex digit. Kind
    /// `InvalidInput`. Attribute `position`.
    pub const UUID_INVALID_CHAR: &str = "xbase.uuid.invalid_char";
    /// A hyphen is missing or misplaced in UUID text, or the prefix or
    /// the braces of a lenient form are wrong. Kind `InvalidInput`.
    pub const UUID_INVALID_FORMAT: &str = "xbase.uuid.invalid_format";
    /// The UUID version 7 counter is full at the largest time value. Kind
    /// `Exhausted`.
    pub const UUID_EXHAUSTED: &str = "xbase.uuid.exhausted";
    /// ULID text of a wrong length. Kind `InvalidInput`.
    pub const ULID_INVALID_LENGTH: &str = "xbase.ulid.invalid_length";
    /// A character in ULID text that is not in the alphabet. Kind
    /// `InvalidInput`. Attribute `position`.
    pub const ULID_INVALID_CHAR: &str = "xbase.ulid.invalid_char";
    /// ULID text whose first character is above `7`. Kind `InvalidInput`.
    pub const ULID_OVERFLOW: &str = "xbase.ulid.overflow";
    /// ULID parts where the random value does not fit 80 bits. Kind
    /// `InvalidArgument`.
    pub const ULID_INVALID_PARTS: &str = "xbase.ulid.invalid_parts";
    /// The 80 random bits of a monotonic ULID are full. Kind `Exhausted`.
    pub const ULID_EXHAUSTED: &str = "xbase.ulid.exhausted";
    /// Text that names no log level. Kind `InvalidInput`.
    pub const LOG_INVALID_LEVEL: &str = "xbase.log.invalid_level";
    /// A check that should never fail did fail. Kind `Internal`.
    pub const INTERNAL: &str = "xbase.internal";
    /// A converted `std::io::Error`. The kind follows its `io::ErrorKind`.
    pub const STD_IO: &str = "std.io";
    /// A converted `std::fmt::Error`. Kind `Other`.
    pub const STD_FMT: &str = "std.fmt";
    /// A converted `Utf8Error` or `FromUtf8Error`. Kind `InvalidInput`.
    pub const STD_UTF8: &str = "std.utf8";
    /// A converted `ParseIntError`. Kind `InvalidInput`.
    pub const STD_PARSE_INT: &str = "std.parse_int";
    /// A converted `ParseFloatError`. Kind `InvalidInput`.
    pub const STD_PARSE_FLOAT: &str = "std.parse_float";
    /// A converted `ParseCharError`. Kind `InvalidInput`.
    pub const STD_PARSE_CHAR: &str = "std.parse_char";
    /// A converted `TryFromIntError`. Kind `InvalidInput`.
    pub const STD_INT_CONVERSION: &str = "std.int_conversion";
    /// A converted `SystemTimeError`. Kind `OutOfRange`.
    pub const STD_TIME: &str = "std.time";
    /// A converted `AddrParseError`. Kind `InvalidInput`.
    pub const STD_ADDR_PARSE: &str = "std.addr_parse";
    /// A converted `TryReserveError`. Kind `OutOfMemory`.
    pub const STD_ALLOC: &str = "std.alloc";

    /// Every code of this module, in the order of the list above.
    pub const ALL: &[&str] = &[
        ERROR_BAD_CODE,
        ALLOC_FAILED,
        ENCODING_TOO_LONG,
        ENCODING_BUFFER_TOO_SMALL,
        HEX_ODD_LENGTH,
        HEX_INVALID_CHAR,
        BASE64_INVALID_LENGTH,
        BASE64_INVALID_CHAR,
        BASE64_INVALID_PADDING,
        BASE64_TRAILING_BITS,
        BASE32_INVALID_LENGTH,
        BASE32_INVALID_CHAR,
        BASE32_INVALID_PADDING,
        BASE32_TRAILING_BITS,
        RANDOM_UNSUPPORTED,
        RANDOM_UNAVAILABLE,
        RANDOM_NOT_A_DEVICE,
        RANDOM_READ_FAILED,
        RANDOM_EMPTY_RANGE,
        CLOCK_BEFORE_EPOCH,
        CLOCK_TOO_FAR,
        UUID_INVALID_LENGTH,
        UUID_INVALID_CHAR,
        UUID_INVALID_FORMAT,
        UUID_EXHAUSTED,
        ULID_INVALID_LENGTH,
        ULID_INVALID_CHAR,
        ULID_OVERFLOW,
        ULID_INVALID_PARTS,
        ULID_EXHAUSTED,
        LOG_INVALID_LEVEL,
        INTERNAL,
        STD_IO,
        STD_FMT,
        STD_UTF8,
        STD_PARSE_INT,
        STD_PARSE_FLOAT,
        STD_PARSE_CHAR,
        STD_INT_CONVERSION,
        STD_TIME,
        STD_ADDR_PARSE,
        STD_ALLOC,
    ];
}
