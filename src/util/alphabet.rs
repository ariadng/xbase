// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The Crockford and hex alphabets, plain value lookups for the ID
//! parsers, and the mask helpers the codecs are built from.
//!
//! Two kinds of function live here. Know which one you call:
//!
//! - [`hex_value`] and [`crockford_value`] are **plain**: they branch on
//!   the byte. They are for IDs, which are not secrets.
//! - [`mask_in_range`], [`mask_eq`] and [`select`] are written with no
//!   branch and no table lookup on the data. The hex, base64 and base32
//!   codecs are built from them, so that the same code is fit for keys.

/// The Crockford base32 alphabet: the digits, then the letters without
/// `I`, `L`, `O` and `U`. Symbol `n` stands for the value `n`.
pub(crate) const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// The hex digits in lower case. Symbol `n` stands for the value `n`.
pub(crate) const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";

/// The hex digits in upper case.
pub(crate) const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

/// The value (0 to 15) of a hex digit in either case, or `None`.
///
/// Plain code with branches: not for secrets.
pub(crate) fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte.wrapping_sub(b'0')),
        b'a'..=b'f' => Some(byte.wrapping_sub(b'a').wrapping_add(10)),
        b'A'..=b'F' => Some(byte.wrapping_sub(b'A').wrapping_add(10)),
        _ => None,
    }
}

/// The value (0 to 31) of a Crockford symbol, or `None`.
///
/// Both cases are read. With `lenient`, Crockford's rules for text typed
/// by hand are added: `I`, `i`, `L`, `l` read as 1, and `O`, `o` as 0.
/// `U` and `u` are never accepted.
///
/// Plain code with branches: not for secrets.
pub(crate) fn crockford_value(byte: u8, lenient: bool) -> Option<u8> {
    let upper = byte.to_ascii_uppercase();
    let value = match upper {
        b'0'..=b'9' => upper.wrapping_sub(b'0'),
        b'A'..=b'H' => upper.wrapping_sub(b'A').wrapping_add(10),
        b'J' | b'K' => upper.wrapping_sub(b'J').wrapping_add(18),
        b'M' | b'N' => upper.wrapping_sub(b'M').wrapping_add(20),
        b'P'..=b'T' => upper.wrapping_sub(b'P').wrapping_add(22),
        b'V'..=b'Z' => upper.wrapping_sub(b'V').wrapping_add(27),
        b'I' | b'L' if lenient => 1,
        b'O' if lenient => 0,
        _ => return None,
    };
    Some(value)
}

/// `0xFF` when `low <= byte <= high`, else `0x00`. No branch on `byte`.
///
/// When `low > high` the result is `0x00` for every byte.
pub(crate) fn mask_in_range(byte: u8, low: u8, high: u8) -> u8 {
    let byte = u16::from(byte);
    // Each subtraction borrows into the high byte exactly when the byte
    // is on the wrong side of that bound.
    let below = byte.wrapping_sub(u16::from(low));
    let above = u16::from(high).wrapping_sub(byte);
    let [_, borrow] = (below | above).to_le_bytes();
    // `borrow` is 0xFF when out of range, 0x00 when inside.
    !borrow
}

/// `0xFF` when `a == b`, else `0x00`. No branch on the data.
pub(crate) fn mask_eq(a: u8, b: u8) -> u8 {
    let diff = u16::from(a ^ b);
    // 0 - 0 is 0; 0 - (1..=255) borrows into the high byte.
    let [_, borrow] = 0u16.wrapping_sub(diff).to_le_bytes();
    !borrow
}

/// `a` when `mask` is `0xFF`, `b` when it is `0x00`. No branch.
///
/// `mask` must be one of the two; the mask helpers above give nothing else.
pub(crate) fn select(mask: u8, a: u8, b: u8) -> u8 {
    (a & mask) | (b & !mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_alphabets_are_the_documented_ones() {
        assert_eq!(CROCKFORD, b"0123456789ABCDEFGHJKMNPQRSTVWXYZ");
        assert_eq!(HEX_LOWER, b"0123456789abcdef");
        assert_eq!(HEX_UPPER, b"0123456789ABCDEF");
        for missing in *b"ILOU" {
            assert!(!CROCKFORD.contains(&missing));
        }
    }

    #[test]
    fn hex_value_matches_the_tables_for_all_bytes() {
        for byte in 0..=255u8 {
            let lower = HEX_LOWER.iter().position(|&c| c == byte);
            let upper = HEX_UPPER.iter().position(|&c| c == byte);
            let expected = lower.or(upper).map(|n| n as u8);
            assert_eq!(hex_value(byte), expected, "byte {byte:#04x}");
        }
    }

    #[test]
    fn crockford_value_matches_the_table_for_all_bytes() {
        for byte in 0..=255u8 {
            let upper = byte.to_ascii_uppercase();
            let strict = CROCKFORD.iter().position(|&c| c == upper).map(|n| n as u8);
            assert_eq!(crockford_value(byte, false), strict, "byte {byte:#04x}");
            let lenient = match byte {
                b'I' | b'i' | b'L' | b'l' => Some(1),
                b'O' | b'o' => Some(0),
                _ => strict,
            };
            assert_eq!(crockford_value(byte, true), lenient, "byte {byte:#04x}");
        }
        for byte in [b'U', b'u', b'-', b' ', b'=', 0, 0x80, 0xFF] {
            assert_eq!(crockford_value(byte, false), None);
            assert_eq!(crockford_value(byte, true), None);
        }
    }

    #[test]
    fn mask_in_range_for_all_bytes_and_bounds() {
        for low in 0..=255u8 {
            for high in 0..=255u8 {
                for byte in 0..=255u8 {
                    let expected = if low <= byte && byte <= high {
                        0xFF
                    } else {
                        0x00
                    };
                    assert_eq!(mask_in_range(byte, low, high), expected);
                }
            }
        }
    }

    #[test]
    fn mask_eq_for_all_pairs() {
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                assert_eq!(mask_eq(a, b), if a == b { 0xFF } else { 0x00 });
            }
        }
    }

    #[test]
    fn select_picks_by_mask() {
        for a in [0u8, 1, 0x55, 0xAA, 0xFF] {
            for b in [0u8, 2, 0x0F, 0xF0, 0xFF] {
                assert_eq!(select(0xFF, a, b), a);
                assert_eq!(select(0x00, a, b), b);
            }
        }
    }
}
