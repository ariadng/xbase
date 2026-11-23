// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Hiding field values by the name of their key.
//!
//! This is the seat belt, not the lock. The lock is the type: a
//! [`Secret`](crate::Secret) is `[redacted]` in every sink and that cannot
//! be turned off. The key list catches the day someone logs a password as
//! a plain `String` under a telling name.
//!
//! # The rule
//!
//! A key is folded, and its value is hidden when the folded key
//! **contains** one of the words, folded the same way. Folding is: lower
//! case, then every byte that is not `a` to `z` or `0` to `9` is taken
//! out. So `password`, `Password`, `user_password`, `X-Api-Key`,
//! `api.key`, `apiKey`, `ApiKey`, `privateKey`, `private.key` and
//! `Set-Cookie` are all hidden: snake case, camel case and joined forms
//! fold to the same text. So are `pass word`, `pass\tword`, `pass/word`,
//! `pass:word` and a key with an invisible character inside the word:
//! the text sink prints each of them as `pass_word`, and what reads as a
//! hidden word must be hidden (defect D5 of the edge-case audit). Both
//! sinks use the same rule. Matching by "contains" on the folded key
//! hides too much now and then (`token_count`, `to.ken`, `pass-word`);
//! too much is the safe side.
//!
//! A word added with `redact_keys` that has a letter outside ASCII
//! (`straße`) cannot be matched after such folding. For those words
//! only, the key is folded in a second way: lower case, then every
//! ASCII byte that is not a letter or a digit and every character of
//! the escape set is taken out, and the other characters stay.
//!
//! What the default words do **not** hide, for the record: `pwd`,
//! `pass`, `auth`, `bearer`, `key`, `access_key`, `jwt`, `signature`,
//! `otp`, `pin`, `cvv`, `card_number`, `dsn`, `database_url`, and a key
//! spelled with look-alike letters (a Cyrillic `а` in `pаssword`). Add
//! words with `redact_keys`, or keep the value in a `Secret`.
//!
//! # How much of a key is read
//!
//! At most the first 1 024 bytes of a key are read
//! ([`LOG_REDACT_KEY_BYTES`]). **A key longer than that is hidden
//! without being read**: no honest key is that long, and hiding is the
//! safe side. So the time spent on a key has a fixed upper bound,
//! whoever chose the key (finding S2 of the security review: the check
//! used to walk a key of any length, once per word). The folded key is
//! held in a buffer on the stack; nothing is allocated.
//!
//! The message of a record is never scanned, and neither is the text
//! that a `Display` or `Debug` value writes: only keys decide.

use crate::limits::LOG_REDACT_KEY_BYTES;
use crate::util::escape::is_unsafe_char;

/// A field whose folded key contains one of these words is written as
/// `[redacted]`, unless the default list is turned off.
pub(crate) const DEFAULT_REDACTED_WORDS: [&str; 11] = [
    "password",
    "passwd",
    "secret",
    "token",
    "authorization",
    "api_key",
    "apikey",
    "cookie",
    "credential",
    "private_key",
    "session",
];

/// Room for a key folded the second way: lower-casing can make a
/// character longer (U+023A, two bytes, becomes U+2C65, three), never
/// twice as long.
const WIDE_BYTES: usize = LOG_REDACT_KEY_BYTES.saturating_mul(2);

/// One word added with `redact_keys`, folded when it was added.
#[derive(Debug, Clone)]
struct Word {
    /// The folded word. Never empty.
    folded: String,
    /// The word has a letter outside ASCII and is matched against the
    /// key folded the second way.
    wide: bool,
}

/// Which keys a sink redacts.
#[derive(Debug, Clone)]
pub(crate) struct Redact {
    /// Use [`DEFAULT_REDACTED_WORDS`].
    pub(crate) use_defaults: bool,
    /// More words, added by `redact_keys`.
    extra_words: Vec<Word>,
}

/// One byte as the first folding sees it: a lower-case letter or a
/// digit, or nothing.
fn fold_byte(byte: u8) -> Option<u8> {
    let lower = byte.to_ascii_lowercase();
    (lower.is_ascii_lowercase() || lower.is_ascii_digit()).then_some(lower)
}

/// The lower-case form of `text`, one character at a time.
fn lower(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars().flat_map(char::to_lowercase)
}

/// True for a character the second folding keeps: an ASCII letter or
/// digit, or a character outside ASCII that the escaper would print as
/// it is.
fn wide_keeps(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_lowercase() || c.is_ascii_digit()
    } else {
        !is_unsafe_char(c)
    }
}

/// A folded key in a buffer on the stack.
struct Folded<const N: usize> {
    bytes: [u8; N],
    len: usize,
    /// The folded key did not fit. The sizes make sure it always does;
    /// if it ever does not, the field is hidden.
    full: bool,
}

impl<const N: usize> Folded<N> {
    fn new() -> Folded<N> {
        Folded {
            bytes: [0u8; N],
            len: 0,
            full: false,
        }
    }

    fn push(&mut self, byte: u8) {
        match self.bytes.get_mut(self.len) {
            Some(place) => {
                *place = byte;
                self.len = self.len.saturating_add(1);
            }
            None => self.full = true,
        }
    }

    fn as_bytes(&self) -> &[u8] {
        self.bytes.get(..self.len).unwrap_or(&[])
    }

    /// True when the folded key contains `word`, which is not empty.
    fn contains(&self, word: &[u8]) -> bool {
        !word.is_empty() && self.as_bytes().windows(word.len()).any(|part| part == word)
    }

    /// True when the folded key contains the bytes that `word` gives.
    /// `word` is short (a word of the built-in list) and is folded as it
    /// is compared.
    fn contains_folded(&self, word: &str) -> bool {
        let folded = || word.bytes().filter_map(fold_byte);
        if folded().next().is_none() {
            return false;
        }
        let key = self.as_bytes();
        (0..key.len()).any(|start| {
            let mut rest = key.get(start..).unwrap_or(&[]).iter().copied();
            folded().all(|byte| rest.next() == Some(byte))
        })
    }
}

impl Redact {
    /// The default: the built-in list is on and nothing is added.
    pub(crate) fn new() -> Redact {
        Redact {
            use_defaults: true,
            extra_words: Vec::new(),
        }
    }

    /// Adds one word to the list.
    ///
    /// A word that folds to nothing (it is empty, or made only of
    /// separators) is not added: it would hide every field of every
    /// record.
    pub(crate) fn add_word(&mut self, word: &str) {
        let wide = lower(word).any(|c| !c.is_ascii() && wide_keeps(c));
        let folded: String = if wide {
            lower(word).filter(|&c| wide_keeps(c)).collect()
        } else {
            lower(word)
                .filter_map(|c| u8::try_from(c).ok())
                .filter_map(fold_byte)
                .map(char::from)
                .collect()
        };
        if !folded.is_empty() {
            self.extra_words.push(Word { folded, wide });
        }
    }

    /// True when the value of a field with this key must be hidden.
    pub(crate) fn hides(&self, key: &str) -> bool {
        if key.len() > LOG_REDACT_KEY_BYTES {
            // Not read at all: see "How much of a key is read".
            return true;
        }
        let mut plain = Folded::<LOG_REDACT_KEY_BYTES>::new();
        for byte in lower(key)
            .filter_map(|c| u8::try_from(c).ok())
            .filter_map(fold_byte)
        {
            plain.push(byte);
        }
        if plain.full {
            return true;
        }
        if self.use_defaults
            && DEFAULT_REDACTED_WORDS
                .iter()
                .any(|word| plain.contains_folded(word))
        {
            return true;
        }
        if self
            .extra_words
            .iter()
            .any(|word| !word.wide && plain.contains(word.folded.as_bytes()))
        {
            return true;
        }
        if !self.extra_words.iter().any(|word| word.wide) {
            return false;
        }
        let mut wide = Folded::<WIDE_BYTES>::new();
        for c in lower(key).filter(|&c| wide_keeps(c)) {
            for &byte in c.encode_utf8(&mut [0u8; 4]).as_bytes() {
                wide.push(byte);
            }
        }
        wide.full
            || self
                .extra_words
                .iter()
                .any(|word| word.wide && wide.contains(word.folded.as_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_words(words: &[&str]) -> Redact {
        let mut redact = Redact::new();
        for word in words {
            redact.add_word(word);
        }
        redact
    }

    #[test]
    fn the_default_list_is_the_one_of_the_plan() {
        assert_eq!(
            DEFAULT_REDACTED_WORDS,
            [
                "password",
                "passwd",
                "secret",
                "token",
                "authorization",
                "api_key",
                "apikey",
                "cookie",
                "credential",
                "private_key",
                "session"
            ]
        );
    }

    #[test]
    fn every_default_word_hides_in_any_case_and_any_place() {
        let redact = Redact::new();
        for word in DEFAULT_REDACTED_WORDS {
            assert!(redact.hides(word), "{word}");
            assert!(redact.hides(&word.to_uppercase()), "{word}");
            assert!(redact.hides(&format!("user_{word}")), "{word}");
            assert!(redact.hides(&format!("{word}_id")), "{word}");
            assert!(redact.hides(&format!("a.{word}.b")), "{word}");
            // One character short at either end is not the word.
            assert!(!redact.hides(&word[1..]), "{word}");
            assert!(!redact.hides(&word[..word.len() - 1]), "{word}");
        }
    }

    #[test]
    fn harmless_keys_are_shown() {
        let redact = Redact::new();
        for key in [
            "", "_", "user", "id", "pass", "word", "tok", "key", "api", "é", "sess",
        ] {
            assert!(!redact.hides(key), "{key:?}");
        }
    }

    #[test]
    fn separators_read_as_one() {
        let redact = Redact::new();
        for key in [
            "X-Api-Key",
            "api.key",
            "api key",
            "Private-Key",
            "PRIVATE KEY",
            "private.key",
            // Finding B11 of the wave 1 review: camel case and joined forms.
            "privateKey",
            "PrivateKey",
            "privatekey",
            "apiKey",
            "ApiKey",
            "API-KEY",
            "sess ion",
            "pass_word",
            "setCookie",
            "refreshToken",
        ] {
            assert!(redact.hides(key), "{key:?}");
        }
        // An added word is folded the same way.
        let redact = with_words(&["card-number"]);
        for key in ["card_number", "Card-Number", "card number", "x.card.number"] {
            assert!(redact.hides(key), "{key:?}");
        }
    }

    #[test]
    fn the_default_list_can_be_turned_off_and_added_words_stay() {
        let mut redact = with_words(&["ssn"]);
        redact.use_defaults = false;
        assert!(!redact.hides("password"));
        assert!(redact.hides("ssn"));
        assert!(redact.hides("USER_SSN"));
        assert!(!redact.hides("ss"));
    }

    #[test]
    fn an_empty_word_hides_nothing() {
        let mut redact = with_words(&["", "_", "-. _"]);
        redact.use_defaults = false;
        assert!(!redact.hides(""));
        assert!(!redact.hides("anything"));
    }

    #[test]
    fn letters_outside_ascii_are_folded_too() {
        let redact = with_words(&["geheim", "straße", "i\u{307}d"]);
        assert!(redact.hides("GEHEIM"));
        assert!(redact.hides("Straße"));
        // U+0130 lower-cases to `i` and U+0307: a word may match all of
        // it, or begin at its second character.
        assert!(redact.hides("\u{130}D"));
        let redact = with_words(&["\u{307}x"]);
        assert!(redact.hides("\u{130}X"));
        assert!(!redact.hides("ix"));
    }

    #[test]
    fn a_word_at_the_very_end_or_past_the_shown_part_is_found() {
        let redact = Redact::new();
        let long = format!("{}password", "a".repeat(1_000));
        assert!(redact.hides(&long));
        assert!(!redact.hides(&"a".repeat(1_000)));
        // A key that ends in the middle of a word.
        assert!(!redact.hides("my_passwor"));
        assert!(!redact.hides("my_tok"));
    }

    #[test]
    fn a_key_that_prints_as_a_hidden_word_is_hidden() {
        // G78. Defect D5 of the edge-case audit: the text sink printed
        // each of these keys as `pass_word`, with the value in the open.
        let redact = Redact::new();
        for key in [
            "pass\tword",
            "pass/word",
            "pass:word",
            "pass word",
            "pass\nword",
            "pass\u{200b}word",
            "pa\u{ad}ssword",
            "pass\u{a0}word",
            "p,a;s!s?w(o)r[d]",
            "pass\u{e9}word",
            "to\0ken",
            "API/KEY",
            "priv\u{1f600}ate=key",
        ] {
            assert!(redact.hides(key), "{key:?}");
        }
        // Look-alike letters are other letters: not hidden, as documented.
        for key in ["p\u{430}ssword", "\u{ff50}assword", "pa55word"] {
            assert!(!redact.hides(key), "{key:?}");
        }
        // An added word with letters outside ASCII is still found, with
        // separators and invisible characters taken out of the key.
        let redact = with_words(&["stra\u{df}e"]);
        for key in [
            "Stra\u{df}e",
            "stra-\u{df}e",
            "stra\u{200b}\u{df}e",
            "x_STRA.\u{df}E_y",
        ] {
            assert!(redact.hides(key), "{key:?}");
        }
        assert!(!redact.hides("strasse"));
        // A word of digits and letters keeps its digits.
        let redact = with_words(&["Card-2"]);
        assert!(redact.hides("card_2"));
        assert!(!redact.hides("card_3"));
    }

    #[test]
    fn a_key_past_the_cap_is_hidden_without_being_read() {
        // Finding S2 of the security review.
        let mut redact = Redact::new();
        let at_cap = "a".repeat(LOG_REDACT_KEY_BYTES);
        assert!(!redact.hides(&at_cap));
        let past_cap = "a".repeat(LOG_REDACT_KEY_BYTES + 1);
        assert!(redact.hides(&past_cap));
        // Also with the default list off and no word added: the rule
        // does not depend on the words.
        redact.use_defaults = false;
        assert!(redact.hides(&past_cap));
        assert!(!redact.hides(&at_cap));
        // A key at the cap is read to its last byte.
        let redact = Redact::new();
        let end = format!("{}token", "a".repeat(LOG_REDACT_KEY_BYTES - 5));
        assert_eq!(end.len(), LOG_REDACT_KEY_BYTES);
        assert!(redact.hides(&end));
        // Characters that grow when lower-cased do not overflow the
        // buffer of the second folding.
        let redact = with_words(&["\u{2c65}\u{2c65}"]);
        let grows = "\u{23a}".repeat(LOG_REDACT_KEY_BYTES / 2);
        assert_eq!(grows.len(), LOG_REDACT_KEY_BYTES);
        assert!(redact.hides(&grows));
        let redact = with_words(&["\u{2c65}x"]);
        assert!(!redact.hides(&grows));
    }

    #[test]
    fn an_eight_megabyte_key_costs_no_time() {
        // Finding S2: this took about four seconds per field.
        let redact = Redact::new();
        let huge = "A".repeat(8 << 20);
        let nearly = "passwor".repeat((8 << 20) / 7);
        for _ in 0..100_000 {
            assert!(redact.hides(&huge));
            assert!(redact.hides(&nearly));
        }
    }
}
