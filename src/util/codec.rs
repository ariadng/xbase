// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the three codecs (`hex`, `base64`, `base32`) share: the two
//! errors of the `xbase.encoding.*` group, each with one wording, the
//! white space that can be skipped, a mask for settings, and the one
//! place where the rules for output buffers are written down.
//!
//! The rules for buffers:
//!
//! - Encoding into a buffer that is too short writes nothing.
//! - Decoding sets the **whole** buffer to zero on **every** error, a
//!   buffer that is too short included.
//! - A buffer that is too short is reported only for text that is
//!   valid. Bad text is always reported as bad text, whatever the size
//!   of the buffer is.

use crate::error::{Error, ErrorKind, Result, codes};
use crate::util::alloc::vec_with_capacity;
use crate::util::internal;

/// `xbase.encoding.too_long`: a length does not fit in `usize`.
pub(crate) fn too_long() -> Error {
    Error::new(
        ErrorKind::LimitExceeded,
        codes::ENCODING_TOO_LONG,
        "the encoded length does not fit the address space",
    )
}

/// `xbase.encoding.buffer_too_small`, with the attributes `needed` and
/// `got`.
pub(crate) fn buffer_too_small(needed: usize, got: usize) -> Error {
    Error::invalid_argument(
        codes::ENCODING_BUFFER_TOO_SMALL,
        "the output buffer is too small",
    )
    .with_attr("needed", needed)
    .with_attr("got", got)
}

/// `0xFF` for `true`, `0x00` for `false`. For settings, not for data:
/// it may compile to a branch.
pub(crate) fn mask_of(flag: bool) -> u8 {
    if flag { 0xFF } else { 0x00 }
}

/// Space, tab, CR or LF: the white space that `ignore_whitespace`
/// skips. Nothing else is white space to a codec.
pub(crate) const fn is_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

/// The first `needed` bytes of `out` for an encoder, or
/// `xbase.encoding.buffer_too_small`. Nothing is written here, so a
/// buffer that is too short stays as it was.
pub(crate) fn encode_room(out: &mut [u8], needed: usize) -> Result<&mut [u8]> {
    let got = out.len();
    match out.get_mut(..needed) {
        Some(room) => Ok(room),
        None => Err(buffer_too_small(needed, got)),
    }
}

/// The text an encoder wrote, as `&str`. `what` is the message of the
/// error for bytes that are not ASCII, which no encoder writes. The
/// bytes are dropped with the cause, so the error carries no data.
pub(crate) fn written_text<'a>(written: &'a [u8], what: &'static str) -> Result<&'a str> {
    std::str::from_utf8(written).map_err(|_| internal(what))
}

/// The end of every `decode_into`.
///
/// `result` is what the decoder said after it wrote as many bytes into
/// `out` as there was room for: the number of bytes the text holds, or
/// the error of the text. Valid text that did not fit is
/// `xbase.encoding.buffer_too_small`. On every error the whole of `out`
/// is set to zero.
pub(crate) fn finish_decode_into(out: &mut [u8], result: Result<usize>) -> Result<&[u8]> {
    let got = out.len();
    let checked = match result {
        Ok(needed) if needed > got => Err(buffer_too_small(needed, got)),
        other => other,
    };
    match checked {
        Ok(needed) => out
            .get(..needed)
            .ok_or_else(|| internal("a decoder lost its output buffer")),
        Err(error) => {
            out.fill(0);
            Err(error)
        }
    }
}

/// The frame of every `decode`: one allocation of `size` bytes, then
/// `decode` fills it. On an error the bytes are set to zero before the
/// memory is given back.
pub(crate) fn decode_to_vec(
    size: usize,
    decode: impl FnOnce(&mut [u8]) -> Result<()>,
) -> Result<Vec<u8>> {
    let mut bytes = vec_with_capacity(size)?;
    bytes.resize(size, 0);
    match decode(&mut bytes) {
        Ok(()) => Ok(bytes),
        Err(error) => {
            bytes.fill(0);
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Attr;

    #[test]
    fn the_two_errors_have_one_wording() {
        let error = too_long();
        assert_eq!(error.code(), "xbase.encoding.too_long");
        assert_eq!(error.kind(), ErrorKind::LimitExceeded);
        assert_eq!(
            error.message(),
            "the encoded length does not fit the address space"
        );

        let error = buffer_too_small(7, 3);
        assert_eq!(error.code(), "xbase.encoding.buffer_too_small");
        assert_eq!(error.kind(), ErrorKind::InvalidArgument);
        assert_eq!(error.message(), "the output buffer is too small");
        assert_eq!(error.attr("needed"), Some(&Attr::from(7usize)));
        assert_eq!(error.attr("got"), Some(&Attr::from(3usize)));
    }

    #[test]
    fn mask_of_is_all_or_nothing() {
        assert_eq!(mask_of(true), 0xFF);
        assert_eq!(mask_of(false), 0x00);
    }

    #[test]
    fn white_space_is_four_bytes() {
        for byte in 0..=255u8 {
            let expected = byte == b' ' || byte == b'\t' || byte == b'\r' || byte == b'\n';
            assert_eq!(is_whitespace(byte), expected, "byte {byte:#04x}");
        }
    }

    #[test]
    fn encode_room_leaves_a_short_buffer_alone() {
        let mut buf = [0x5Au8; 4];
        assert_eq!(encode_room(&mut buf, 4).unwrap().len(), 4);
        assert_eq!(encode_room(&mut buf, 0).unwrap().len(), 0);
        assert_eq!(encode_room(&mut buf, 3).unwrap().len(), 3);
        let error = encode_room(&mut buf, 5).unwrap_err();
        assert_eq!(error.code(), "xbase.encoding.buffer_too_small");
        assert_eq!(error.attr("needed"), Some(&Attr::from(5usize)));
        assert_eq!(error.attr("got"), Some(&Attr::from(4usize)));
        assert_eq!(buf, [0x5A; 4]);
    }

    #[test]
    fn finish_decode_into_gives_the_written_part() {
        let mut buf = [1u8, 2, 3, 4];
        assert_eq!(finish_decode_into(&mut buf, Ok(3)).unwrap(), [1, 2, 3]);
        assert_eq!(buf, [1, 2, 3, 4]);
        assert_eq!(finish_decode_into(&mut buf, Ok(4)).unwrap(), [1, 2, 3, 4]);
        assert_eq!(finish_decode_into(&mut buf, Ok(0)).unwrap(), []);
        assert_eq!(finish_decode_into(&mut [], Ok(0)).unwrap(), []);
    }

    #[test]
    fn finish_decode_into_zeroes_the_whole_buffer_on_every_error() {
        // Valid text that does not fit.
        let mut buf = [0x5Au8; 4];
        let error = finish_decode_into(&mut buf, Ok(5)).unwrap_err();
        assert_eq!(error.code(), "xbase.encoding.buffer_too_small");
        assert_eq!(error.attr("needed"), Some(&Attr::from(5usize)));
        assert_eq!(error.attr("got"), Some(&Attr::from(4usize)));
        assert_eq!(buf, [0u8; 4]);

        // Bad text: its own error, and zeros too.
        let mut buf = [0x5Au8; 4];
        let error = finish_decode_into(&mut buf, Err(too_long())).unwrap_err();
        assert_eq!(error.code(), "xbase.encoding.too_long");
        assert_eq!(buf, [0u8; 4]);
    }

    #[test]
    fn decode_to_vec_passes_the_result_on() {
        let bytes = decode_to_vec(3, |buf| {
            buf.fill(7);
            Ok(())
        })
        .unwrap();
        assert_eq!(bytes, [7, 7, 7]);
        assert!(decode_to_vec(0, |_| Ok(())).unwrap().is_empty());
        let error = decode_to_vec(3, |buf| {
            buf.fill(7);
            Err(too_long())
        })
        .unwrap_err();
        assert_eq!(error.code(), "xbase.encoding.too_long");
        let error = decode_to_vec(usize::MAX, |_| Ok(())).unwrap_err();
        assert_eq!(error.code(), "xbase.alloc.failed");
    }
}
