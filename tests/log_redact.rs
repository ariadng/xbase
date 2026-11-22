// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Redaction: what the sinks hide, by type and by key. Catalogue 7.9 of
//! the proposal, G26 to G30.

mod common;

use std::error::Error as StdError;
use std::fmt;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::first_unsafe_char;
use common::json::{self, Json};
use xbase::Secret;
use xbase::log::{Field, JsonSink, Level, Logger, MemorySink, TextSink, ToValue, Value};

/// A text no line may ever hold.
const MARKER: &str = "hunter2-MARKER";

/// The same as bytes; its hex form must not show either.
const MARKER_HEX: &str = "68756e746572322d4d41524b4552";

/// A writer whose bytes can be read back.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Shared {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).expect("a sink wrote invalid UTF-8")
    }
}

/// How the sinks of one test are set up.
#[derive(Clone, Copy, Default)]
struct Setup {
    defaults_off: bool,
    words: &'static [&'static str],
}

const DEFAULT: Setup = Setup {
    defaults_off: false,
    words: &[],
};

/// One record with message `m` through a `TextSink`: what follows the
/// message.
fn text(setup: Setup, fields: &[Field<'_>]) -> String {
    text_line(setup, &"m", fields)
        .strip_prefix("INFO  t \"m\"")
        .expect("unexpected start")
        .trim()
        .to_string()
}

fn text_line(setup: Setup, message: &dyn fmt::Display, fields: &[Field<'_>]) -> String {
    let out = Shared::default();
    let sink = TextSink::new(out.clone())
        .timestamps(false)
        .default_redaction(!setup.defaults_off)
        .redact_keys(setup.words);
    Logger::new(sink).log(Level::Info, "t", message, fields);
    let line = out.text();
    assert!(
        line.ends_with('\n') && line.matches('\n').count() == 1,
        "{line:?}"
    );
    assert_eq!(first_unsafe_char(line.trim_end_matches('\n')), None);
    line
}

/// The same record through a `JsonSink`, parsed (and so checked).
fn json(setup: Setup, fields: &[Field<'_>]) -> Json {
    json::parse_line(&json_line(setup, &"m", fields)).unwrap()
}

fn json_line(setup: Setup, message: &dyn fmt::Display, fields: &[Field<'_>]) -> String {
    let out = Shared::default();
    let sink = JsonSink::new(out.clone())
        .timestamps(false)
        .default_redaction(!setup.defaults_off)
        .redact_keys(setup.words);
    Logger::new(sink).log(Level::Info, "t", message, fields);
    let line = out.text();
    json::parse_line(&line).unwrap_or_else(|e| panic!("{e}: {line:?}"));
    line
}

fn redacted() -> Json {
    Json::String("[redacted]".to_string())
}

/// True when both sinks hide a text value under `key`.
fn is_hidden(setup: Setup, key: &str) -> bool {
    let fields = [Field::new(key, Value::Str(MARKER))];
    let text = text_line(setup, &"m", &fields);
    let json = json_line(setup, &"m", &fields);
    let in_text = !text.contains(MARKER);
    let in_json = !json.contains(MARKER);
    assert_eq!(in_text, in_json, "the two sinks differ on the key {key:?}");
    if in_text {
        assert!(text.ends_with("=[redacted]\n"), "{text:?}");
        assert!(json.ends_with(":\"[redacted]\"}\n"), "{json:?}");
    }
    in_text
}

/// An error whose text is the marker, with a cause that holds it too.
#[derive(Debug)]
struct Leaky(bool);

impl fmt::Display for Leaky {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(MARKER)
    }
}

impl StdError for Leaky {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        static CAUSE: Leaky = Leaky(false);
        if self.0 { Some(&CAUSE) } else { None }
    }
}

/// Counts how often it is printed.
struct Counted<'a>(&'a AtomicUsize);

impl fmt::Display for Counted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fetch_add(1, Ordering::Relaxed);
        f.write_str(MARKER)
    }
}

impl fmt::Debug for Counted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

// ---------------------------------------------------------------------
// By type
// ---------------------------------------------------------------------

#[test]
fn a_secret_is_redacted_under_any_key() {
    // G26
    let text_secret = Secret::new(String::from(MARKER));
    let byte_secret = Secret::new(MARKER.as_bytes().to_vec());
    let some = Some(Secret::new(String::from(MARKER)));
    for key in [
        "note", "a", "user", "", "id", "level", "msg", "x y", "password",
    ] {
        let fields = [
            Field::new(key, text_secret.to_value()),
            Field::new(key, byte_secret.to_value()),
            Field::new(key, some.to_value()),
        ];
        for setup in [
            DEFAULT,
            Setup {
                defaults_off: true,
                words: &[],
            },
        ] {
            let line = text_line(setup, &"m", &fields);
            assert!(
                !line.contains(MARKER) && !line.contains(MARKER_HEX),
                "{line:?}"
            );
            assert_eq!(line.matches("=[redacted]").count(), 3, "{line:?}");
            let line = json_line(setup, &"m", &fields);
            assert!(
                !line.contains(MARKER) && !line.contains(MARKER_HEX),
                "{line:?}"
            );
            assert_eq!(line.matches(":\"[redacted]\"").count(), 3, "{line:?}");
        }
    }
    assert_eq!(
        text(DEFAULT, &[Field::new("note", text_secret.to_value())]),
        "note=[redacted]"
    );
    assert_eq!(
        json(DEFAULT, &[Field::new("note", text_secret.to_value())]).get("note"),
        Some(&redacted())
    );
    // The memory sinks do the same.
    for sink in [MemorySink::text(), MemorySink::json()] {
        Logger::new(sink.clone()).log(
            Level::Info,
            "t",
            &"m",
            &[Field::new("note", text_secret.to_value())],
        );
        let lines = sink.lines();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("[redacted]") && !lines[0].contains(MARKER));
    }
}

#[test]
fn a_redacted_value_is_redacted_under_any_setup() {
    for setup in [
        DEFAULT,
        Setup {
            defaults_off: true,
            words: &[],
        },
    ] {
        let fields = [
            Field::new("note", xbase::log::redacted()),
            Field::new("n", 1.to_value()),
        ];
        assert_eq!(text(setup, &fields), "note=[redacted] n=1");
        assert_eq!(json(setup, &fields).get("note"), Some(&redacted()));
    }
}

// ---------------------------------------------------------------------
// By key
// ---------------------------------------------------------------------

#[test]
fn telling_keys_are_redacted_for_every_kind_of_value() {
    // G27
    let keys = [
        "password",
        "Password",
        "user_password",
        "API_KEY",
        "x-authorization",
        "session_id",
        "refresh_token",
        // Hidden although it is only a count: "contains" errs on the
        // safe side, and the documents say so.
        "token_count",
    ];
    let printed = AtomicUsize::new(0);
    let counted = Counted(&printed);
    let own = xbase::Error::internal("app.x.y", MARKER).with_source(Leaky(true));
    let leaky = Leaky(true);
    let values: [Value<'_>; 12] = [
        Value::Null,
        Value::Bool(true),
        Value::I64(-1_234_567),
        Value::U64(1_234_567),
        Value::F64(1234.5),
        Value::Str(MARKER),
        Value::Bytes(MARKER.as_bytes()),
        Value::Display(&counted),
        Value::Debug(&counted),
        Value::Error(&own),
        Value::Error(&leaky),
        Value::Redacted,
    ];
    for key in keys {
        for value in &values {
            let fields = [Field::new(key, value.clone())];
            let line = text_line(DEFAULT, &"m", &fields);
            assert!(line.ends_with("=[redacted]\n"), "{key}: {line:?}");
            for leak in [MARKER, MARKER_HEX, "1234", "true", "null"] {
                assert!(!line.contains(leak), "{key}: {line:?}");
            }
            let line = json_line(DEFAULT, &"m", &fields);
            assert!(line.ends_with(":\"[redacted]\"}\n"), "{key}: {line:?}");
            for leak in [MARKER, MARKER_HEX, "1234", "true", "null"] {
                assert!(!line.contains(leak), "{key}: {line:?}");
            }
        }
    }
    // A hidden value is not even printed into memory.
    assert_eq!(printed.load(Ordering::Relaxed), 0);
}

#[test]
fn every_word_of_the_list_hides_in_any_case_and_any_place() {
    // G27 (named here after the edge-case audit: this is the test that
    // holds every word of the list, `passwd` and `credential` too).
    let words = [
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
    for word in words {
        let upper = word.to_uppercase();
        let mixed: String = word
            .chars()
            .enumerate()
            .map(|(i, c)| {
                if i % 2 == 0 {
                    c.to_ascii_uppercase()
                } else {
                    c
                }
            })
            .collect();
        let keys = [
            word.to_string(),
            upper,
            mixed,
            format!("user_{word}"),
            format!("{word}_id"),
            format!("my{word}s"),
            // Keys that look nested.
            format!("user.{word}"),
            format!("request.headers.{word}.value"),
            format!("db[{word}]"),
            format!("auth/{word}"),
            format!("a::{word}::b"),
            format!("{{\"{word}\":1}}"),
            format!("x {word} y"),
        ];
        for key in keys {
            assert!(is_hidden(DEFAULT, &key), "{key:?}");
        }
    }
}

#[test]
fn separators_in_a_key_read_as_one() {
    for key in [
        "X-Api-Key",
        "x-api-key",
        "api.key",
        "api key",
        "API KEY",
        "Private-Key",
        "private.key",
        "private key",
        "Set-Cookie",
        "Proxy-Authorization",
    ] {
        assert!(is_hidden(DEFAULT, key), "{key:?}");
    }
}

#[test]
fn camel_case_and_joined_keys_are_hidden() {
    // G69 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Finding B11 of the wave 1 review: `privateKey` was shown.
    for key in [
        "privateKey",
        "PrivateKey",
        "PRIVATEKEY",
        "privatekey",
        "private.key",
        "private-key",
        "private_key",
        "userPrivateKeyPem",
        "apiKey",
        "ApiKey",
        "X-Api-Key",
        "xApiKey",
        "api__key",
        "sessionId",
        "refreshToken",
        "setCookie",
        "clientSecret",
        "userPassword",
        "pass_word",
        "to_ken",
        "p.a.s.s.w.o.r.d",
    ] {
        assert!(is_hidden(DEFAULT, key), "{key:?}");
    }
    // With the list turned off they are shown.
    let off = Setup {
        defaults_off: true,
        words: &[],
    };
    assert!(!is_hidden(off, "privateKey"));
    // A word that is added is folded the same way.
    let setup = Setup {
        defaults_off: true,
        words: &["card_number"],
    };
    for key in ["cardNumber", "card-number", "CARD NUMBER", "cardnumber"] {
        assert!(is_hidden(setup, key), "{key:?}");
    }
    // A word made only of separators hides nothing.
    let setup = Setup {
        defaults_off: true,
        words: &["_", "-", ". _", ""],
    };
    for key in ["_", "a_b", "", "user"] {
        assert!(!is_hidden(setup, key), "{key:?}");
    }
}

#[test]
fn what_the_default_words_do_not_hide_is_pinned() {
    // G69 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // Missing test 9 of the wave 1 review. These keys are shown; the
    // documents of the sinks list them, so that nobody takes the word
    // list for more than it is. A change here is a change there.
    for key in [
        "pwd",
        "pass",
        "auth",
        "bearer",
        "key",
        "access_key",
        "accessKey",
        "jwt",
        "signature",
        "otp",
        "pin",
        "cvv",
        "card_number",
        "dsn",
        "database_url",
        // Look-alikes: full-width letters, a Cyrillic letter in place
        // of a Latin one, digits in place of letters.
        "ｐａｓｓｗｏｒｄ",
        "p\u{430}ssword",
        "pa55word",
    ] {
        assert!(!is_hidden(DEFAULT, key), "{key:?}");
    }
}

#[test]
fn a_key_that_prints_as_a_hidden_word_is_hidden() {
    // G78 (a new item; see docs/plan/catalogue-additions.md)
    // Defect D5 of the edge-case audit: the text sink printed the keys
    // `pass\tword`, `pass/word` and `pass:word` as `pass_word`, with
    // the value in the open. Redaction now looks at the key with
    // everything but letters and digits taken out, in both sinks.
    let keys = [
        "pass\tword",
        "pass/word",
        "pass:word",
        "pass word",
        "pass\nword",
        "pass\u{200b}word",
        "pa\u{ad}ssword",
        "pass\u{a0}word",
        "pass\u{e9}word",
        "p\0a\0s\0s\0w\0o\0r\0d",
        "to=ken",
        "api/key",
        "Private Key!",
        "se\"cret",
    ];
    for key in keys {
        assert!(is_hidden(DEFAULT, key), "{key:?}");
        // The exact lines: the marker is nowhere in them.
        let shown = text(DEFAULT, &[Field::new(key, MARKER.to_value())]);
        assert!(shown.ends_with("=[redacted]"), "{key:?}: {shown}");
        assert!(!shown.contains(MARKER));
    }
    assert_eq!(
        text(
            DEFAULT,
            &[
                Field::new("pass\tword", MARKER.to_value()),
                Field::new("pass/word", MARKER.to_value()),
                Field::new("pass:word", MARKER.to_value()),
            ]
        ),
        "pass_word=[redacted] pass_word_2=[redacted] pass_word_3=[redacted]"
    );
    // With the list turned off they are shown, like every key.
    let off = Setup {
        defaults_off: true,
        words: &[],
    };
    assert!(!is_hidden(off, "pass\tword"));
    // An added word is matched the same way.
    let setup = Setup {
        defaults_off: true,
        words: &["Card Number"],
    };
    for key in [
        "card\tnumber",
        "card/number",
        "CARD\u{200b}NUMBER",
        "cardNumber",
    ] {
        assert!(is_hidden(setup, key), "{key:?}");
    }
    assert!(!is_hidden(setup, "card"));
}

#[test]
fn harmless_keys_are_shown() {
    for key in [
        "user", "id", "name", "pass", "word", "tok", "key", "api", "auth", "cook", "sess", "", "_",
        "note", "secre", "ecret",
    ] {
        assert!(!is_hidden(DEFAULT, key), "{key:?}");
    }
}

#[test]
fn only_keys_decide_not_the_target_and_not_other_fields() {
    let out = Shared::default();
    let sink = TextSink::new(out.clone()).timestamps(false);
    Logger::new(sink).log(
        Level::Info,
        "password",
        &"m",
        &[
            Field::new("user", "alice".to_value()),
            Field::new("password", "x".to_value()),
            Field::new("after", "password".to_value()),
        ],
    );
    assert_eq!(
        out.text(),
        "INFO  password \"m\" user=alice password=[redacted] after=password\n"
    );
}

#[test]
fn the_whole_key_decides_also_past_the_part_that_is_shown() {
    // The key is cut at 64 bytes; the word comes after that.
    let key = format!("{}password", "x".repeat(70));
    assert!(is_hidden(DEFAULT, &key));
    assert_eq!(
        text(DEFAULT, &[Field::new(&key, MARKER.to_value())]),
        format!("{}=[redacted]", "x".repeat(64))
    );
    // The word is split by the cut.
    let key = format!("{}password", "x".repeat(60));
    assert!(is_hidden(DEFAULT, &key));
    // A long harmless key is still shown, up to 1 024 bytes, and a
    // word at the very end of such a key is found.
    assert!(!is_hidden(DEFAULT, &"x".repeat(1_024)));
    assert!(is_hidden(DEFAULT, &format!("{}token", "x".repeat(1_019))));
    // A key longer than 1 024 bytes is hidden without being read
    // (finding S2 of the security review): hiding is the safe side.
    assert!(is_hidden(DEFAULT, &"x".repeat(1_025)));
    assert!(is_hidden(DEFAULT, &"x".repeat(5_000)));
    assert!(is_hidden(DEFAULT, &format!("{}token", "x".repeat(5_000))));
    let off = Setup {
        defaults_off: true,
        words: &[],
    };
    assert!(!is_hidden(off, &"x".repeat(1_024)));
    assert!(is_hidden(off, &"x".repeat(1_025)));
}

#[test]
fn a_key_of_eight_megabytes_costs_no_time() {
    // G82 (a new item; see docs/plan/catalogue-additions.md)
    // Finding S2 of the security review: the redaction check walked the
    // whole key once for each word, at about 2 MB a second. One field
    // with an 8 MB key took four seconds, 64 of them four minutes. The
    // work runs on a thread of its own, so that the old cost fails the
    // test and does not hold the run.
    let (sender, receiver) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let keys = [
            "A".repeat(8 << 20),
            "passwor".repeat((8 << 20) / 7),
            "_".repeat(8 << 20),
            "\u{130}".repeat(4 << 20),
        ];
        let mut lines = Vec::new();
        for json in [false, true] {
            let sink = if json {
                MemorySink::json()
            } else {
                MemorySink::text()
            };
            let logger = Logger::new(sink.clone());
            for _ in 0..20 {
                for key in &keys {
                    let fields: Vec<Field<'_>> = (0..64)
                        .map(|_| Field::new(key, MARKER.to_value()))
                        .collect();
                    logger.log(Level::Info, "t", &"m", &fields);
                }
            }
            lines.extend(sink.lines());
        }
        let _ = sender.send(lines);
    });
    let lines = receiver
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("logging fields with very long keys took more than a minute");
    worker.join().unwrap();
    assert_eq!(lines.len(), 2 * 20 * 4);
    for line in lines {
        // Each of the 64 values is hidden, and the key is cut to 64 bytes.
        assert!(!line.contains(MARKER));
        assert_eq!(line.matches("[redacted]").count(), 64);
        assert!(line.len() < 64 * 200, "{}", line.len());
    }
}

#[test]
fn a_renamed_key_is_judged_by_its_own_name() {
    let fields = [
        Field::new("password", "a".to_value()),
        Field::new("password", "b".to_value()),
        Field::new("level", "c".to_value()),
        Field::new("msg", MARKER.to_value()),
    ];
    assert_eq!(
        text(DEFAULT, &fields),
        format!("password=[redacted] password_2=[redacted] level_2=c msg_2={MARKER}")
    );
    let parsed = json(DEFAULT, &fields);
    assert_eq!(parsed.get("password"), Some(&redacted()));
    assert_eq!(parsed.get("password_2"), Some(&redacted()));
    assert_eq!(parsed.get("level_2"), Some(&Json::String("c".to_string())));
}

#[test]
fn the_default_list_can_be_turned_off() {
    // G28
    let off = Setup {
        defaults_off: true,
        words: &[],
    };
    for key in [
        "password",
        "Password",
        "user_password",
        "API_KEY",
        "x-authorization",
        "session_id",
        "refresh_token",
        "token_count",
    ] {
        assert!(!is_hidden(off, key), "{key:?}");
    }
    // A `Secret` is redacted all the same, and so is `redacted()`.
    let secret = Secret::new(String::from(MARKER));
    let fields = [
        Field::new("password", "shown".to_value()),
        Field::new("key", secret.to_value()),
        Field::new("other", xbase::log::redacted()),
    ];
    assert_eq!(
        text(off, &fields),
        "password=shown key=[redacted] other=[redacted]"
    );
    let parsed = json(off, &fields);
    assert_eq!(
        parsed.get("password"),
        Some(&Json::String("shown".to_string()))
    );
    assert_eq!(parsed.get("key"), Some(&redacted()));
    assert_eq!(parsed.get("other"), Some(&redacted()));
}

#[test]
fn words_can_be_added_to_the_list() {
    // G29
    let setup = Setup {
        defaults_off: false,
        words: &["ssn"],
    };
    assert!(is_hidden(setup, "ssn"));
    assert!(is_hidden(setup, "user_ssn"));
    assert!(is_hidden(setup, "USER-SSN"));
    assert!(is_hidden(setup, "ssns"));
    // The default list is still on.
    assert!(is_hidden(setup, "password"));
    assert!(is_hidden(setup, "session_id"));
    // Other keys are shown.
    assert!(!is_hidden(setup, "s_n"));
    assert!(!is_hidden(setup, "user"));
    // The separators are taken out before the compare, so this is the
    // word too (finding B11 of the wave 1 review).
    assert!(is_hidden(setup, "ss_n"));
    assert!(is_hidden(setup, "userSsn"));
    // Without the word, `ssn` is shown.
    assert!(!is_hidden(DEFAULT, "ssn"));
}

#[test]
fn added_words_stay_when_the_default_list_is_off() {
    let setup = Setup {
        defaults_off: true,
        words: &["ssn", "Card-Number"],
    };
    assert!(is_hidden(setup, "ssn"));
    assert!(is_hidden(setup, "card_number"));
    assert!(is_hidden(setup, "CARD NUMBER"));
    assert!(is_hidden(setup, "x.card.number.y"));
    assert!(!is_hidden(setup, "password"));
    assert!(!is_hidden(setup, "card"));
    // The order of the two options does not matter.
    let out = Shared::default();
    let sink = TextSink::new(out.clone())
        .timestamps(false)
        .redact_keys(&["ssn"])
        .default_redaction(false)
        .redact_keys(&["pin"]);
    Logger::new(sink).log(
        Level::Info,
        "t",
        &"m",
        &[
            Field::new("ssn", 1.to_value()),
            Field::new("pin", 2.to_value()),
            Field::new("token", 3.to_value()),
        ],
    );
    assert_eq!(
        out.text(),
        "INFO  t \"m\" ssn=[redacted] pin=[redacted] token=3\n"
    );
}

#[test]
fn added_words_are_compared_in_lower_case() {
    let setup = Setup {
        defaults_off: true,
        words: &["SSN", "Geheim", "STRASSE", "Straße"],
    };
    assert!(is_hidden(setup, "ssn"));
    assert!(is_hidden(setup, "Ssn"));
    assert!(is_hidden(setup, "GEHEIMNIS"));
    assert!(is_hidden(setup, "strasse"));
    assert!(is_hidden(setup, "straße"));
    assert!(!is_hidden(setup, "geh"));
}

#[test]
fn an_empty_added_word_hides_nothing() {
    let setup = Setup {
        defaults_off: true,
        words: &["", ""],
    };
    assert!(!is_hidden(setup, "user"));
    assert!(!is_hidden(setup, ""));
    assert!(!is_hidden(setup, "password"));
    // With no words at all, the same.
    let setup = Setup {
        defaults_off: true,
        words: &[],
    };
    assert!(!is_hidden(setup, "user"));
}

#[test]
fn the_message_is_not_scanned() {
    // G30
    let message = "login with password=hunter2 token=abc123 failed";
    assert_eq!(
        text_line(DEFAULT, &message, &[]),
        format!("INFO  t \"{message}\"\n")
    );
    let parsed = json::parse_line(&json_line(DEFAULT, &message, &[])).unwrap();
    assert_eq!(parsed.get("msg"), Some(&Json::String(message.to_string())));
    // Nor is a value under a harmless key.
    assert_eq!(
        text(
            DEFAULT,
            &[Field::new("note", "password=hunter2".to_value())]
        ),
        "note=\"password=hunter2\""
    );
}
