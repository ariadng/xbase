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
//! The rule: a key is folded, and its value is hidden when the folded key
//! **contains** one of the words, folded the same way. Folding is: lower
//! case, and every `_`, `-`, `.` and space taken out. So `password`,
//! `Password`, `user_password`, `X-Api-Key`, `api.key`, `apiKey`,
//! `ApiKey`, `privateKey`, `private.key` and `Set-Cookie` are all hidden:
//! snake case, camel case and joined forms fold to the same text.
//! Matching by "contains" on the folded key hides too much now and then
//! (`token_count`, and also `pass_word` or `to.ken`); too much is the
//! safe side.
//!
//! What the default words do **not** hide, for the record: `pwd`,
//! `pass`, `auth`, `bearer`, `key`, `access_key`, `jwt`, `signature`,
//! `otp`, `pin`, `cvv`, `card_number`, `dsn`, `database_url`, and a key
//! spelled with look-alike letters or with an invisible character inside
//! a word. Add words with `redact_keys`, or keep the value in a
//! `Secret`.
//!
//! The whole key is looked at, also the part past the 64 bytes a line
//! shows, and no memory is allocated for it. The message of a record is
//! never scanned, and neither is the text that a `Display` or `Debug`
//! value writes: only keys decide.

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

/// Which keys a sink redacts.
#[derive(Debug, Clone)]
pub(crate) struct Redact {
    /// Use [`DEFAULT_REDACTED_WORDS`].
    pub(crate) use_defaults: bool,
    /// More words, in lower case, added by `redact_keys`.
    pub(crate) extra_words: Vec<String>,
}

impl Redact {
    /// The default: the built-in list is on and nothing is added.
    pub(crate) fn new() -> Redact {
        Redact {
            use_defaults: true,
            extra_words: Vec::new(),
        }
    }

    /// True when the value of a field with this key must be hidden.
    ///
    /// An added word that is empty, or made only of the separators that
    /// folding takes out, hides nothing: it would otherwise hide every
    /// field of every record.
    pub(crate) fn hides(&self, key: &str) -> bool {
        if self.use_defaults
            && DEFAULT_REDACTED_WORDS
                .iter()
                .any(|word| folded_contains(key, word))
        {
            return true;
        }
        self.extra_words
            .iter()
            .any(|word| folded_contains(key, word))
    }
}

/// One character as the matching sees it: lower case (which can be more
/// than one character), and nothing at all for the usual word
/// separators.
fn fold(c: char) -> impl Iterator<Item = char> {
    c.to_lowercase()
        .filter(|lower| !matches!(lower, '_' | '-' | '.' | ' '))
}

/// True when the folded `key` contains the folded `word`. Nothing is
/// allocated, however long the key is.
fn folded_contains(key: &str, word: &str) -> bool {
    if word.chars().flat_map(fold).next().is_none() {
        return false;
    }
    for (index, first) in key.char_indices() {
        let Some(rest) = key.get(index..) else {
            continue;
        };
        // A match may begin inside the lower-case form of one character
        // (U+0130 becomes two), so every offset into it is tried.
        for skip in 0..fold(first).count() {
            let mut stream = rest.chars().flat_map(fold).skip(skip);
            if word
                .chars()
                .flat_map(fold)
                .all(|w| stream.next() == Some(w))
            {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_words(words: &[&str]) -> Redact {
        let mut redact = Redact::new();
        redact.extra_words = words.iter().map(|w| w.to_lowercase()).collect();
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
}
