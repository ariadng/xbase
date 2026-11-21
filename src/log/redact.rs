// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Hiding field values by the name of their key.
//!
//! Not implemented yet (package G2).
#![allow(dead_code, unused_variables)] // SKELETON: remove when the file is written

/// A field whose lower-cased key contains one of these words is written
/// as `[redacted]`, unless the default list is turned off.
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
    pub(crate) fn hides(&self, key: &str) -> bool {
        // STUB
        false
    }
}
