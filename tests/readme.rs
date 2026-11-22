// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The Rust examples of `README.md`, as tests.
//!
//! Each function below holds one example between the two marker comments,
//! character for character (only indented). `the_examples_are_the_readme`
//! reads `README.md` and this file and compares them, so the README cannot
//! change without this file, and this file cannot change without the
//! README; the other tests run the examples.
//!
//! The functions are not reformatted (`rustfmt::skip`): the README keeps
//! its own line breaks.

type R = Result<(), xbase::Error>;

const BEGIN: &str = "    // >>> README";
const END: &str = "    // <<< README";

/// The bodies of the fenced `rust` blocks of a Markdown text.
fn rust_blocks(markdown: &str) -> Vec<Vec<String>> {
    let mut blocks = Vec::new();
    let mut current: Option<Vec<String>> = None;
    for line in markdown.lines() {
        match &mut current {
            None if line.trim_end() == "```rust" => current = Some(Vec::new()),
            None => {}
            Some(_) if line.trim_end() == "```" => blocks.extend(current.take()),
            Some(block) => block.push(line.to_string()),
        }
    }
    assert!(
        current.is_none(),
        "a rust block of the README is not closed"
    );
    blocks
}

/// The regions between the marker comments of this file, without their
/// indentation of four spaces.
fn mirrored(source: &str) -> Vec<Vec<String>> {
    let mut regions = Vec::new();
    let mut current: Option<Vec<String>> = None;
    for line in source.lines() {
        match &mut current {
            None if line == BEGIN => current = Some(Vec::new()),
            None => assert_ne!(line, END, "an end marker without a begin marker"),
            Some(_) if line == END => regions.extend(current.take()),
            Some(region) => {
                assert_ne!(line, BEGIN, "a begin marker inside a region");
                let text = if line.is_empty() {
                    line
                } else {
                    line.strip_prefix("    ")
                        .unwrap_or_else(|| panic!("not indented by four spaces: {line:?}"))
                };
                region.push(text.to_string());
            }
        }
    }
    assert!(current.is_none(), "a region of this file is not closed");
    regions
}

#[test]
fn the_examples_are_the_readme() {
    let readme = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/README.md"));
    let this_file = include_str!("readme.rs");
    let blocks = rust_blocks(readme);
    let regions = mirrored(this_file);
    assert_eq!(blocks.len(), EXAMPLES.len(), "rust blocks in README.md");
    assert_eq!(regions.len(), EXAMPLES.len(), "marked regions in this file");
    for ((block, region), name) in blocks.iter().zip(&regions).zip(EXAMPLES) {
        assert!(!block.is_empty(), "{name}");
        for (i, (readme_line, test_line)) in block.iter().zip(region).enumerate() {
            assert_eq!(
                readme_line,
                test_line,
                "README example `{name}`, line {} of the block: README.md and tests/readme.rs differ",
                i + 1
            );
        }
        assert_eq!(
            block.len(),
            region.len(),
            "README example `{name}`: number of lines"
        );
    }
    // The README says where its examples are tested.
    assert!(readme.contains("`tests/readme.rs`"));
}

#[test]
fn the_extractors_find_what_is_there() {
    let text = "a\n```rust\nlet x = 1;\n\nlet y = 2;\n```\n```toml\n[x]\n```\n```rust\nz();\n```\n";
    assert_eq!(
        rust_blocks(text),
        [vec!["let x = 1;", "", "let y = 2;"], vec!["z();"]]
    );
    let source = format!("fn f() {{\n{BEGIN}\n    let x = 1;\n\n        y();\n{END}\n}}\n");
    assert_eq!(mirrored(&source), [vec!["let x = 1;", "", "    y();"]]);
}

#[test]
fn what_the_readme_says_next_to_its_examples() {
    let readme = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/README.md"));
    // The version of the install line is the version of the crate.
    let (year_month, _patch) = xbase::VERSION.rsplit_once('.').unwrap();
    assert!(readme.contains(&format!("xbase = \"{year_month}\"")));
    assert!(readme.contains(&format!("`{}`", xbase::VERSION)));
    // The redaction words in the README are the ones the sinks use: a
    // field under each is hidden, and one under a word the README says
    // is not on the list is shown.
    let listed = [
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
    let shown = ["pwd", "pass", "auth", "bearer", "key", "jwt", "signature"];
    for word in listed.iter().chain(&shown) {
        assert!(
            readme.contains(&format!("`{word}`")),
            "{word} is not in the README"
        );
    }
    for (words, hidden) in [(&listed[..], true), (&shown[..], false)] {
        for word in words {
            let sink = xbase::log::MemorySink::text();
            let logger = xbase::log::Logger::new(sink.clone());
            let field = xbase::log::Field::new(word, xbase::log::Value::Str("value-7"));
            logger.log(xbase::log::Level::Info, "t", &"m", &[field]);
            let line = sink.lines().remove(0);
            assert_eq!(line.contains("[redacted]"), hidden, "{word}: {line}");
            assert_eq!(line.contains("value-7"), !hidden, "{word}: {line}");
        }
    }
    // The caps the README names.
    for cap in [
        "8 192",
        "2 048",
        "65 536",
        "at most 64 fields",
        "32 context frames",
        "16 attributes",
        "1 024 causes",
    ] {
        assert!(readme.contains(cap), "{cap}");
    }
}

/// The examples, in the order of the README.
const EXAMPLES: [&str; 6] = [
    "errors",
    "encodings",
    "random_tokens_secrets",
    "uuid_and_ulid",
    "turning_logging_on",
    "logging_and_tests",
];

#[rustfmt::skip]
fn errors() -> R {
    // >>> README
    use xbase::{base64, Context, Error, ErrorKind, Result};

    fn key_from(text: &str) -> Result<Vec<u8>> {
        base64::decode(text.trim_end()).context("decoding the key")
    }

    assert_eq!(key_from("Zm9vYmFy\n")?, b"foobar");

    let error = key_from("Zm9v!mFy").unwrap_err();
    assert!(error.is(ErrorKind::InvalidInput));            // a kind to branch on
    assert!(error.has_code("xbase.base64.invalid_char"));  // a code for exact identity
    assert_eq!(error.position(), Some(4));                 // where, never what
    assert_eq!(
        error.to_string(),
        "decoding the key: a character that is not in the alphabet of this base64 codec"
    );
    // `{:?}` prints the report: the line, the code, the kind, the attributes, the causes.
    assert_eq!(
        format!("{error:?}"),
        "decoding the key: a character that is not in the alphabet of this base64 codec \
         [xbase.base64.invalid_char, invalid_input] position=4"
    );

    // Errors of the standard library convert with `?` and keep their kind.
    let missing = std::fs::read("/no/such/file").context("reading the key file").unwrap_err();
    assert!(missing.is(ErrorKind::NotFound));
    assert!(missing.find_source::<std::io::Error>().is_some());

    // Another library declares its own codes as plain constants. No macro, no new type.
    const DEPTH: &str = "xdata.json.depth";
    let too_deep = Error::new(ErrorKind::LimitExceeded, DEPTH, "the JSON value is nested too deep")
        .with_attr("depth", 900u32);
    assert_eq!(format!("{too_deep:?}"), "the JSON value is nested too deep [xdata.json.depth, limit_exceeded] depth=900");
    // <<< README
    Ok(())
}

#[rustfmt::skip]
fn encodings() -> R {
    // >>> README
    use xbase::{base32, base64, hex};

    assert_eq!(base64::encode("foobar")?, "Zm9vYmFy");
    assert_eq!(base64::URL_SAFE_NO_PAD.encode([0xfb, 0xff, 0xfe])?, "-__-");
    assert_eq!(hex::encode([0xde, 0xad])?, "dead");
    assert_eq!(base32::encode("foobar")?, "MZXW6YTBOI======");

    // Strict by default: exactly one text for each byte string.
    assert!(base64::decode("Zh==").is_err());          // unused bits that are not zero
    assert!(base64::decode("Zm9v\nYmFy\n").is_err());  // white space
    assert!(base64::decode("Zm9vYg").is_err());        // padding left out
    assert!(hex::LOWER.decode("DEAD").is_err());       // the other case

    // Lenient only by name.
    let pem_body = base64::STANDARD.ignore_whitespace(true).decode("Zm9v\nYmFy\n")?;
    assert_eq!(pem_body, b"foobar");
    let either = base64::STANDARD.decode_padding(base64::Padding::Optional);
    assert_eq!(either.decode("Zm9vYg")?, b"foob");
    assert_eq!(hex::decode("DEADbeef")?, [0xde, 0xad, 0xbe, 0xef]);  // `hex::decode` reads both cases
    assert_eq!(base32::CROCKFORD.decode("csqpyrk1e8")?, b"foobar");  // so does Crockford, by its rules

    // Into a buffer of your own, with no allocation.
    let mut buf = [0u8; 16];
    assert_eq!(base32::CROCKFORD.encode_into(b"foobar", &mut buf)?, "CSQPYRK1E8");
    assert_eq!(hex::display(&[1, 2, 255]).to_string(), "0102ff");
    // <<< README
    Ok(())
}

#[rustfmt::skip]
fn random_tokens_secrets() -> R {
    // >>> README
    use xbase::{ct, random, Secret};

    random::ready()?;                    // at start-up: fail early if there is no source
    let session = random::token(32)?;    // 32 random bytes as 43 URL-safe characters
    assert_eq!(session.len(), 43);
    let dice = random::between(1, 6)?;   // both ends included, no modulo bias
    assert!((1..=6).contains(&dice));
    let mut deck: Vec<u8> = (0..52).collect();
    random::shuffle(&mut deck)?;

    // A secret does not print, and is wiped when it is dropped (best effort).
    let key = Secret::new(random::bytes(32)?);
    assert_eq!(format!("{key:?}"), "Secret([redacted])");

    // Compare secrets with `ct::eq`, not with `==`.
    let presented = key.expose().clone();
    assert!(ct::eq(key.expose(), &presented));
    // <<< README
    Ok(())
}

#[rustfmt::skip]
fn uuid_and_ulid() -> R {
    // >>> README
    use xbase::uuid::Version;
    use xbase::{Ulid, Uuid};

    let a = Uuid::v7()?;
    let b = Uuid::v7()?;
    assert!(b > a);                            // in order inside one running program
    assert!(b.to_string() > a.to_string());    // and the text sorts the same way
    assert_eq!(Uuid::v4()?.version(), Some(Version::V4));

    let parsed: Uuid = "017f22e2-79b0-7cc3-98c4-dc0c0c07398f".parse()?;
    assert_eq!(parsed.version(), Some(Version::V7));
    assert_eq!(parsed.unix_millis(), Some(1_645_557_742_000));
    assert!(Uuid::parse("017f22e279b07cc398c4dc0c0c07398f").is_err());  // strict: one form
    assert_eq!(Uuid::parse_lenient("{017F22E2-79B0-7CC3-98C4-DC0C0C07398F}")?, parsed);

    let ulid = Ulid::new()?;                   // 48 bits of time, 80 fresh random bits
    assert_eq!(ulid.to_string().len(), 26);
    let first = Ulid::monotonic()?;            // each one above the one before
    assert!(Ulid::monotonic()? > first);
    let read: Ulid = "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse()?;
    assert_eq!(read.unix_millis(), 1_469_922_850_259);

    // Without a clock or a random source (tests, Windows): you give both.
    let fixed = Uuid::v7_from_parts(1_645_557_742_000, [0xAB; 10])?;
    assert_eq!(fixed.to_string(), "017f22e2-79b0-7bab-abab-abababababab");
    // <<< README
    Ok(())
}

#[rustfmt::skip]
fn turning_logging_on() -> R {
    // >>> README
    use xbase::log::{Level, LevelFilter};

    // In `main`:
    xbase::log::init(LevelFilter::Warn);        // text lines to stderr; `init_json` writes JSON lines
    let _flush = xbase::log::flush_guard();     // flushes the logger when `main` ends
    xbase::log::set_level(LevelFilter::Info);   // the level can change while the program runs
    assert!(xbase::log::enabled(Level::Info));
    assert!(!xbase::log::enabled(Level::Debug));
    // <<< README
    // Not part of the example: the test program gets its silence back.
    drop(_flush);
    xbase::log::clear_logger();
    Ok(())
}

#[rustfmt::skip]
fn logging_and_tests() -> R {
    // >>> README
    use xbase::log::{Logger, MemorySink};
    use xbase::{Error, ErrorKind, Secret};

    fn login_failed(user: &str, token: &Secret<String>) {
        xbase::warn!(target: "audit", "login failed", user = user, tries = 3, token = token);
    }

    // A logger for this thread only, and a sink that keeps the lines.
    let sink = MemorySink::text();
    let scope = xbase::log::scoped(Logger::new(sink.clone()));
    login_failed("alice", &Secret::new(String::from("hunter2")));
    xbase::info!(target: "app", "line\nbreak", password = "pw", note = "two words");
    xbase::debug!(target: "app", "not written: the level of a new logger is Info");
    assert_eq!(
        sink.lines(),
        [
            r#"WARN  audit "login failed" user=alice tries=3 token=[redacted]"#,
            r#"INFO  app "line\nbreak" password=[redacted] note="two words""#,
        ]
    );
    drop(scope);

    // The same records as JSON lines.
    let sink = MemorySink::json();
    let _scope = xbase::log::scoped(Logger::new(sink.clone()));
    let failure = Error::new(ErrorKind::Timeout, "app.db.timeout", "the database did not answer");
    xbase::error!(target: "app", "request failed", status = 500, error = failure);
    assert_eq!(
        sink.lines(),
        [concat!(
            r#"{"level":"error","target":"app","msg":"request failed","status":500,"#,
            r#""error":{"message":"the database did not answer","code":"app.db.timeout","kind":"timeout","causes":[]}}"#,
        )]
    );
    // <<< README
    Ok(())
}

/// On a platform without a random source (Windows, wasm) the examples
/// that need one end with the documented error, which is what the
/// README says they do there.
fn ran_or_has_no_source(result: R) {
    match result {
        Ok(()) => {}
        Err(error) if !cfg!(unix) && error.has_code("xbase.random.unsupported") => {}
        Err(error) => panic!("{error:?}"),
    }
}

#[test]
fn errors_example() -> R {
    errors()
}

#[test]
fn encodings_example() -> R {
    encodings()
}

#[test]
fn random_tokens_secrets_example() {
    ran_or_has_no_source(random_tokens_secrets());
}

#[test]
fn uuid_and_ulid_example() {
    ran_or_has_no_source(uuid_and_ulid());
}

#[test]
fn logging_examples() -> R {
    // One test for both: the first sets the logger of the whole test
    // program for a moment, and the second must not write through it.
    // (It would not: it opens a scope of its own. The order is kept
    // simple all the same.)
    turning_logging_on()?;
    logging_and_tests()
}
