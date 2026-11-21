// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The one rule for "is this character unsafe to print", and the writers
//! that escape by it.
//!
//! Every string that xbase puts into an error text or a log line goes
//! through this file. After escaping, a string holds no character that
//! could start a new line, drive a terminal or change the direction of
//! text, and none of the invisible characters listed at
//! [`is_unsafe_char`]. That list is the whole promise: it is not "every
//! character a reader cannot see".
//!
//! # The set, and where it differs from the proposal
//!
//! Proposal 5.7 lists: the C0 controls, DEL, the C1 controls, U+2028,
//! U+2029, the direction controls, U+200B to U+200D, U+2060, U+FEFF,
//! U+FFF9 to U+FFFB and the tag block. The orchestrator widened the set
//! on purpose by characters that print as nothing or as a blank and
//! could hide text from a reader: U+00AD, U+034F, U+115F, U+1160,
//! U+17B4, U+17B5, U+180B to U+180F, U+2061 to U+2064, U+206A to U+206F,
//! U+3164 and U+FFA0.
//!
//! Deliberately **not** in the set, and so written as they are:
//!
//! - the variation selectors, U+FE00 to U+FE0F and U+E0100 to U+E01EF:
//!   emoji and CJK text need them;
//! - spaces of every kind (U+00A0, U+2000 to U+200A, U+202F, U+205F,
//!   U+3000); in a text log line they are inside quotes;
//! - the other format characters (U+0600 to U+0605, U+06DD, U+070F,
//!   U+110BD, U+1D173 to U+1D17A), U+2800, U+FFFC, non-characters and
//!   private-use characters.
//!
//! None of these can break a line or change the direction of text.
//!
//! `tests/common` holds its own copy of the set (`first_unsafe_char`),
//! so that a test does not check the escaper against itself. The two
//! must be changed together; `tests/common_check.rs` compares the copy
//! with the ranges written out here.
//!
//! There are three forms. All three escape the unsafe characters of
//! [`is_unsafe_char`] and the backslash.
//!
//! | Form | Also escapes | Written as |
//! |---|---|---|
//! | `Plain` (error text) | nothing more | `\n` `\r` `\t` `\\`, else `\u{hex}` |
//! | `Text` (text log lines) | `"` | `\n` `\r` `\t` `\\` `\"`, else `\u{hex}` |
//! | `Json` (JSON strings) | `"` | `\n` `\r` `\t` `\b` `\f` `\\` `\"`, else `\uXXXX`, as a surrogate pair above U+FFFF |
//!
//! The output of the `Json` form is the inside of a JSON string; the
//! caller writes the two quotes.

use std::fmt;

/// True for a character that must never reach a terminal or a log file
/// as it is:
///
/// - C0 controls, U+0000 to U+001F (CR, LF, ESC, ...);
/// - DEL, U+007F, and the C1 controls, U+0080 to U+009F;
/// - the line and paragraph separators, U+2028 and U+2029;
/// - the direction controls: U+061C, U+200E, U+200F, U+202A to U+202E,
///   U+2066 to U+2069;
/// - invisible characters: U+200B to U+200D, U+2060, U+FEFF, U+FFF9 to
///   U+FFFB;
/// - more characters that print as nothing or as a blank: the soft hyphen
///   U+00AD, U+034F, U+115F, U+1160, U+17B4, U+17B5, U+180B to U+180F,
///   U+2061 to U+2064, U+206A to U+206F, U+3164, U+FFA0;
/// - the tag block, U+E0000 to U+E007F.
///
/// The backslash and the double quote are not in this set. The writers
/// below escape them as their form needs.
pub(crate) fn is_unsafe_char(c: char) -> bool {
    matches!(
        u32::from(c),
        0x0000..=0x001F
            | 0x007F..=0x009F
            | 0x00AD
            | 0x034F
            | 0x061C
            | 0x115F..=0x1160
            | 0x17B4..=0x17B5
            | 0x180B..=0x180F
            | 0x200B..=0x200F
            | 0x2028..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0x3164
            | 0xFFA0
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0xE0000..=0xE007F
    )
}

/// Which escaped form to write. See the table at the top of this file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    /// For error text: unsafe characters and the backslash.
    Plain,
    /// For text log lines: as `Plain`, and the double quote.
    Text,
    /// For the inside of a JSON string.
    Json,
}

/// True when `c` cannot be written as it is in the given form.
fn needs_escape(c: char, form: Form) -> bool {
    match c {
        '\\' => true,
        '"' => form != Form::Plain,
        _ => is_unsafe_char(c),
    }
}

/// Writes the escape of one character that `needs_escape`.
fn write_one(out: &mut impl fmt::Write, c: char, form: Form) -> fmt::Result {
    match (c, form) {
        ('\n', _) => out.write_str("\\n"),
        ('\r', _) => out.write_str("\\r"),
        ('\t', _) => out.write_str("\\t"),
        ('\\', _) => out.write_str("\\\\"),
        ('"', _) => out.write_str("\\\""),
        ('\u{08}', Form::Json) => out.write_str("\\b"),
        ('\u{0C}', Form::Json) => out.write_str("\\f"),
        (_, Form::Json) => {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                write!(out, "\\u{unit:04x}")?;
            }
            Ok(())
        }
        (_, _) => write!(out, "\\u{{{:x}}}", u32::from(c)),
    }
}

/// How many bytes `c` takes in the given escaped form: what
/// [`write_escaped`] writes for it. The log caps count with this.
pub(crate) fn escaped_len(c: char, form: Form) -> usize {
    if !needs_escape(c, form) {
        return c.len_utf8();
    }
    match (c, form) {
        ('\n' | '\r' | '\t' | '\\' | '"', _) => 2,
        ('\u{08}' | '\u{0C}', Form::Json) => 2,
        // `\uXXXX` for each UTF-16 unit.
        (_, Form::Json) => c.len_utf16().saturating_mul(6),
        // `\u{` and `}` around the hex digits, at least one digit.
        (_, _) => {
            let bits = 32u32.saturating_sub(u32::from(c).leading_zeros()).max(1);
            let digits = bits.div_ceil(4);
            usize::try_from(digits).unwrap_or(8).saturating_add(4)
        }
    }
}

/// Writes `s` to `out` in the given escaped form.
pub(crate) fn write_escaped(out: &mut impl fmt::Write, s: &str, form: Form) -> fmt::Result {
    // Runs of characters that need no escape are written in one piece.
    let mut run_start = 0usize;
    for (index, c) in s.char_indices() {
        if needs_escape(c, form) {
            write_run(out, s.get(run_start..index))?;
            write_one(out, c, form)?;
            run_start = index.saturating_add(c.len_utf8());
        }
    }
    write_run(out, s.get(run_start..))
}

/// Writes a run of characters that need no escape. An empty run writes
/// nothing at all.
fn write_run(out: &mut impl fmt::Write, run: Option<&str>) -> fmt::Result {
    match run {
        Some(run) if !run.is_empty() => out.write_str(run),
        _ => Ok(()),
    }
}

/// Writes `s` escaped for error text: unsafe characters and `\`.
pub(crate) fn write_plain_escaped(out: &mut impl fmt::Write, s: &str) -> fmt::Result {
    write_escaped(out, s, Form::Plain)
}

/// Writes `s` escaped for a text log line: unsafe characters, `\` and `"`.
pub(crate) fn write_text_escaped(out: &mut impl fmt::Write, s: &str) -> fmt::Result {
    write_escaped(out, s, Form::Text)
}

/// Writes `s` escaped for the inside of a JSON string.
pub(crate) fn write_json_escaped(out: &mut impl fmt::Write, s: &str) -> fmt::Result {
    write_escaped(out, s, Form::Json)
}

/// A writer that escapes everything written through it. Use it to print a
/// `Display` or `Debug` value that is not trusted:
/// `write!(escaped(out, Form::Text), "{value}")`.
pub(crate) struct Escaped<'a, W: fmt::Write> {
    out: &'a mut W,
    form: Form,
}

/// Wraps `out` in a writer that escapes in the given form.
pub(crate) fn escaped<W: fmt::Write>(out: &mut W, form: Form) -> Escaped<'_, W> {
    Escaped { out, form }
}

impl<W: fmt::Write> fmt::Write for Escaped<'_, W> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        write_escaped(self.out, s, self.form)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write as _;

    const FORMS: [Form; 3] = [Form::Plain, Form::Text, Form::Json];

    fn esc(s: &str, form: Form) -> String {
        let mut out = String::new();
        write_escaped(&mut out, s, form).unwrap();
        out
    }

    /// The escape set of proposal 5.7 and the characters the orchestrator
    /// added to it, written out range by range.
    fn in_escape_set(cp: u32) -> bool {
        const RANGES: &[(u32, u32)] = &[
            (0x0000, 0x001F),
            (0x007F, 0x007F),
            (0x0080, 0x009F),
            (0x2028, 0x2028),
            (0x2029, 0x2029),
            (0x061C, 0x061C),
            (0x200E, 0x200E),
            (0x200F, 0x200F),
            (0x202A, 0x202E),
            (0x2066, 0x2069),
            (0x200B, 0x200D),
            (0x2060, 0x2060),
            (0x00AD, 0x00AD),
            (0x034F, 0x034F),
            (0x115F, 0x1160),
            (0x17B4, 0x17B5),
            (0x180B, 0x180F),
            (0x2061, 0x2064),
            (0x206A, 0x206F),
            (0x3164, 0x3164),
            (0xFFA0, 0xFFA0),
            (0xFEFF, 0xFEFF),
            (0xFFF9, 0xFFFB),
            (0xE0000, 0xE007F),
        ];
        RANGES.iter().any(|&(low, high)| (low..=high).contains(&cp))
    }

    #[test]
    fn the_escaped_length_is_what_is_written_for_every_character() {
        for form in FORMS {
            for code in 0..=0x10_FFFFu32 {
                let Some(c) = char::from_u32(code) else {
                    continue;
                };
                let written = esc(c.encode_utf8(&mut [0u8; 4]), form);
                assert_eq!(escaped_len(c, form), written.len(), "U+{code:04X} {form:?}");
                // No character grows to more than 12 bytes.
                assert!(written.len() <= 12);
            }
        }
    }

    /// Reads a JSON string body back, the slow and obvious way.
    fn json_unescape(s: &str) -> String {
        let mut out = String::new();
        let mut units: Vec<u16> = Vec::new();
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                assert!(units.is_empty(), "lone surrogate in {s:?}");
                assert!(c != '"' && u32::from(c) >= 0x20, "raw {c:?} in {s:?}");
                out.push(c);
                continue;
            }
            let simple = match chars.next().unwrap() {
                'n' => Some('\n'),
                'r' => Some('\r'),
                't' => Some('\t'),
                'b' => Some('\u{08}'),
                'f' => Some('\u{0C}'),
                '\\' => Some('\\'),
                '"' => Some('"'),
                'u' => None,
                other => panic!("bad escape \\{other}"),
            };
            match simple {
                Some(c) => {
                    assert!(units.is_empty());
                    out.push(c);
                }
                None => {
                    let hex: String = chars.by_ref().take(4).collect();
                    assert_eq!(hex.len(), 4);
                    assert!(
                        hex.bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    );
                    units.push(u16::from_str_radix(&hex, 16).unwrap());
                    if let Ok(text) = String::from_utf16(&units) {
                        out.push_str(&text);
                        units.clear();
                    }
                }
            }
        }
        assert!(units.is_empty(), "lone surrogate in {s:?}");
        out
    }

    /// Reads a text or plain escape back.
    fn text_unescape(s: &str) -> String {
        let mut out = String::new();
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next().unwrap() {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                'u' => {
                    assert_eq!(chars.next(), Some('{'));
                    let hex: String = chars.by_ref().take_while(|&c| c != '}').collect();
                    assert!(!hex.is_empty() && hex.len() <= 6);
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).unwrap()).unwrap());
                }
                other => panic!("bad escape \\{other}"),
            }
        }
        out
    }

    #[test]
    fn the_unsafe_set_is_exactly_the_documented_one() {
        for cp in 0..=0x10FFFFu32 {
            if let Some(c) = char::from_u32(cp) {
                assert_eq!(is_unsafe_char(c), in_escape_set(cp), "U+{cp:04X}");
            }
        }
    }

    #[test]
    fn the_named_characters_are_unsafe() {
        // The characters of catalogue item G9. The log sinks test them in
        // whole lines; this test only pins the set.
        for c in [
            '\r',
            '\n',
            '\t',
            '\0',
            '\u{1b}',
            '\u{07}',
            '\u{7f}',
            '\u{85}',
            '\u{9b}',
            '\u{2028}',
            '\u{2029}',
            '\u{202e}',
            '\u{2066}',
            '\u{200b}',
            '\u{feff}',
            '\u{e0001}',
            '\u{61c}',
            '\u{200e}',
            '\u{200f}',
            '\u{202a}',
            '\u{2069}',
            '\u{200d}',
            '\u{2060}',
            '\u{fff9}',
            '\u{fffb}',
            '\u{e007f}',
        ] {
            assert!(is_unsafe_char(c), "{c:?}");
        }
        for c in [
            ' ',
            'a',
            '~',
            '\\',
            '"',
            '\u{a0}',
            'é',
            '\u{2027}',
            '\u{202f}',
            '\u{2065}',
            '\u{fffc}',
            '\u{fffd}',
            '\u{1f600}',
            '\u{dffff}',
            '\u{e0080}',
            '\u{10ffff}',
        ] {
            assert!(!is_unsafe_char(c), "{c:?}");
        }
    }

    #[test]
    fn every_character_escapes_and_reads_back() {
        // Every scalar value, alone and between two letters, in all forms.
        for cp in 0..=0x10FFFFu32 {
            let Some(c) = char::from_u32(cp) else {
                continue;
            };
            let special = is_unsafe_char(c) || c == '\\' || c == '"';
            // Outside the special set only a sample is checked in full.
            if !special && cp % 257 != 0 {
                continue;
            }
            let input = format!("a{c}b");
            for form in FORMS {
                let out = esc(&input, form);
                assert!(
                    !out.chars().any(is_unsafe_char),
                    "U+{cp:04X} {form:?}: {out:?}"
                );
                let back = match form {
                    Form::Json => json_unescape(&out),
                    _ => text_unescape(&out),
                };
                assert_eq!(back, input, "U+{cp:04X} {form:?}");
                let must_escape =
                    is_unsafe_char(c) || c == '\\' || (c == '"' && form != Form::Plain);
                assert_eq!(out != input, must_escape, "U+{cp:04X} {form:?}");
                if must_escape {
                    assert!(out.is_ascii(), "U+{cp:04X} {form:?}: {out:?}");
                }
            }
        }
    }

    #[test]
    fn exact_text_form() {
        assert_eq!(esc("a\nb", Form::Text), "a\\nb");
        assert_eq!(esc("\r\t", Form::Text), "\\r\\t");
        assert_eq!(esc("\\", Form::Text), "\\\\");
        assert_eq!(esc("\"", Form::Text), "\\\"");
        assert_eq!(esc("\0", Form::Text), "\\u{0}");
        assert_eq!(esc("\u{1b}[31m", Form::Text), "\\u{1b}[31m");
        assert_eq!(esc("\u{08}\u{0c}", Form::Text), "\\u{8}\\u{c}");
        assert_eq!(esc("\u{7f}\u{85}", Form::Text), "\\u{7f}\\u{85}");
        assert_eq!(esc("\u{202e}", Form::Text), "\\u{202e}");
        assert_eq!(esc("\u{2028}\u{2029}", Form::Text), "\\u{2028}\\u{2029}");
        assert_eq!(esc("\u{e0001}", Form::Text), "\\u{e0001}");
        assert_eq!(esc("é \u{1f600}", Form::Text), "é \u{1f600}");
    }

    #[test]
    fn exact_plain_form() {
        assert_eq!(esc("say \"hi\"\n", Form::Plain), "say \"hi\"\\n");
        assert_eq!(esc("C:\\dir", Form::Plain), "C:\\\\dir");
        assert_eq!(esc("\u{202e}x", Form::Plain), "\\u{202e}x");
        assert_eq!(esc("", Form::Plain), "");
    }

    #[test]
    fn exact_json_form() {
        assert_eq!(esc("a\nb", Form::Json), "a\\nb");
        assert_eq!(esc("\r\t\u{08}\u{0c}", Form::Json), "\\r\\t\\b\\f");
        assert_eq!(esc("\\\"", Form::Json), "\\\\\\\"");
        assert_eq!(esc("\0\u{1b}", Form::Json), "\\u0000\\u001b");
        assert_eq!(esc("\u{7f}\u{9b}", Form::Json), "\\u007f\\u009b");
        assert_eq!(esc("\u{2028}\u{202e}", Form::Json), "\\u2028\\u202e");
        assert_eq!(esc("\u{feff}\u{fffb}", Form::Json), "\\ufeff\\ufffb");
        // Above U+FFFF: a surrogate pair.
        assert_eq!(esc("\u{e0001}", Form::Json), "\\udb40\\udc01");
        assert_eq!(esc("\u{e007f}", Form::Json), "\\udb40\\udc7f");
        // Safe characters stay as UTF-8, also above U+FFFF.
        assert_eq!(esc("é \u{1f600} /", Form::Json), "é \u{1f600} /");
    }

    #[test]
    fn long_mixed_text_reads_back() {
        let mut input = String::new();
        for cp in (0..0x3000u32)
            .chain(0xFE00..0x10000)
            .chain(0xE0000..0xE0100)
        {
            if let Some(c) = char::from_u32(cp) {
                input.push(c);
                input.push('x');
            }
        }
        for form in FORMS {
            let out = esc(&input, form);
            assert!(!out.chars().any(is_unsafe_char));
            assert!(!out.contains('\n'));
            let back = match form {
                Form::Json => json_unescape(&out),
                _ => text_unescape(&out),
            };
            assert_eq!(back, input);
        }
    }

    #[test]
    fn the_adapter_escapes_what_display_writes() {
        struct Hostile;
        impl fmt::Display for Hostile {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a\n")?;
                f.write_str("\u{1b}\"")
            }
        }
        let mut out = String::new();
        write!(escaped(&mut out, Form::Text), "{Hostile}").unwrap();
        assert_eq!(out, "a\\n\\u{1b}\\\"");
        let mut out = String::new();
        write!(escaped(&mut out, Form::Json), "{Hostile}").unwrap();
        assert_eq!(out, "a\\n\\u001b\\\"");
        let mut out = String::new();
        write!(escaped(&mut out, Form::Plain), "{Hostile}").unwrap();
        assert_eq!(out, "a\\n\\u{1b}\"");
    }

    #[test]
    fn a_failing_writer_gives_an_error_not_a_panic() {
        struct Full;
        impl fmt::Write for Full {
            fn write_str(&mut self, _: &str) -> fmt::Result {
                Err(fmt::Error)
            }
        }
        assert!(write_text_escaped(&mut Full, "abc").is_err());
        assert!(write_json_escaped(&mut Full, "\n").is_err());
        assert!(write_plain_escaped(&mut Full, "").is_ok());
    }
}
