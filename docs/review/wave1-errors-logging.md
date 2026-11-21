# Wave 1 review: errors, shared helpers, logging, check script

Reviewer: independent agent, built none of this code. Tree: branch `claude/busy-lovelace-we9qee` at `fa0e74f`.
All probes were run in a scratch copy, in release mode, on Linux x86-64. Probe files: `tests/pz_*.rs` in the scratch copy (not in the repository).

Status: complete. 14 findings (1 critical, 4 major, 9 minor) and 15 check-script evasions.

## Findings

### B1 — critical — a panic gets out of a log call when a sink returns an error whose drop panics
`src/log/guard.rs` lines 44–61.

`catch_unwind` covers the work. Its result, `Ok(Err(error))`, is matched with `Ok(Err(_))`, which does not move the error. The error is dropped at the end of `run`, outside any `catch_unwind` and after the busy flag is cleared. An `xbase::Error` holds a cause of a foreign type (`with_source`), so its drop runs foreign code.

Ran: a sink whose `write` returns `Err(Error::new(..).with_source(DropBomb))`, where `DropBomb`'s `Drop` panics; then `logger.log(..)` inside `catch_unwind`. Result: the panic escaped `Logger::log`. The same with `Sink::flush` and `Logger::flush`: the panic escaped. (The panic payload case is handled; this one was missed.)

Fix: take the error out inside the guard. For example make the closure given to `catch_unwind` map the result to a plain outcome and drop the error there (`work().is_err()`), so the drop is inside the caught region.

### B2 — major — `Error::from(std::io::Error)` panics when the wrapped error's `Display` fails
`src/error/convert.rs` line 39 (`error.to_string()`).

`ToString` panics when a `Display` impl returns `Err`. An `io::Error` can carry any payload (`io::Error::other(x)`).

Ran: `let e: xbase::Error = std::io::Error::other(BadDisplay).into();` where `BadDisplay`'s `fmt` returns `Err(fmt::Error)`. Result: panic ("a Display implementation returned an error unexpectedly"). This breaks "no public function panics". The same line also lets such a payload write a message of any size.

Fix: format with `write!(&mut String, "{error}")`, ignore the result (or add a `[format error]` mark), and consider a cap on the message taken from a foreign error.

### B3 — major — `Debug` and `Report` of an error fail (and `format!` then panics) when a cause's `Display` fails
`src/error/report.rs` line 119.

Ran: `Error::new(..).with_source(BadDisplay)`, then `format!("{e:?}")` and `e.report().to_string()`. Both panicked. `Display` of the same error is fine (it does not print the cause). The log sinks already handle this case with `[format error]`; the report does not.

Fix: in `write_report`, write a foreign cause through a small adapter that remembers whether the inner writer failed; when only the cause's `fmt` failed, write `[format error]` and go on.

### B4 — major — a long cause chain ends the program with a stack overflow when it is dropped
`src/error/mod.rs` (`with_source`, no cap; the drop of `Box<Inner>` → `Arc<dyn Error>` → `Error` is recursive).

Ran: `for _ in 0..N { e = Error::new(..).with_source(e); }` then `drop(e)` on a test thread (2 MiB stack). N = 10 000: fine. N = 50 000, 200 000, 2 000 000: `thread has overflowed its stack`, SIGABRT. Walking is capped at 32 (`chain`, `report`: checked), but building and dropping are not. The plan's threat T27 ("error values that grow without bound") names caps on frames, attributes and the chain walk; nesting depth is not covered. A retry loop that wraps the last error as the cause of the next reaches this.

Fix: an iterative `Drop` for `Inner` (take the cause, and while it is a uniquely owned `xbase::Error`, unlink its cause before dropping), or a depth counter kept in `Inner` with a cap (drop the tail past, say, 1 024 and count it).

### B5 — minor — a writer that always answers `Interrupted` hangs the log call for ever, with the sink lock held
`src/log/line.rs` line 795 (`write_all`).

Ran: `TextSink::new(W)` where `W::write` always returns `ErrorKind::Interrupted`; `logger.log(..)` did not return within 3 s (thread still spinning). std's `write_all` retries `Interrupted` without a limit. The random source has a cap for this (1 024); the log writer has none. A writer that blocks or loops inside `write` cannot be helped by any library; this case can.

Fix: an own write loop with a cap on `Interrupted` in a row, then a write error.

### B6 — minor — the error report line can be forged from the message and from attribute keys
`src/error/report.rs` lines 126–151.

Ran: `Error::new(Other, "a.b", "m [x.y, internal] position=1").with_attr("a=1 b", 2u8)` prints `m [x.y, internal] position=1 [a.b, other] a=1 b=2`. The message is not quoted, so text in it can look like a code and attributes; a key with a space or `=` looks like two attributes. No new line can be forged (checked for every character). Keys are `&'static str`, so this needs a careless caller, but messages are often built from data.

Fix: clean attribute keys as the text log line does; say in the docs that the real code is the last `[..]` group, or put the code first.

### B7 — minor — `f32` field values print with false digits
`src/log/value.rs` line 156. `0.1f32` as a field prints `0.10000000149011612` in both formats (ran it). Fix: keep the `f32` as an `f32` until it is printed (a variant of its own, or a private wrapper), so that it prints as `0.1`.

### B8 — minor — `display(&x).to_value()` cannot be used inside `Field::new(..)` in one expression
`src/log/value.rs` lines 260–270. `DisplayValue<'a>::to_value(&self)` returns `Value<'_>` tied to the wrapper, not to `'a`. `Field::new("k", display(&s).to_value())` in an array literal fails with E0716 (ran it). The macros are not affected. Fix: inherent `fn into_value(self) -> Value<'a>` or `impl From<DisplayValue<'a>> for Value<'a>`.

### B9 — major (by design, but exploitable) — data in early fields can push later fields out of a line
`src/log/line.rs` lines 735–744 (rule 5 of the file header: the first field that does not fit is dropped "whole, and so is every field after it").

Caps count bytes before escaping, and one control byte becomes six. So a 2 048-byte value can take 12 288 bytes of the 65 472 a line has for fields.

Ran: `warn!(target: "audit", "login failed", ua=.., referer=.., path=.., query=.., lang=.., host=.., user="mallory", ip="203.0.113.9")` with the first N values set to 2 048 × U+0001 (default caps). JSON sink: with N = 6 the line ends `"fields_dropped":3` and holds neither `user` nor `ip`. Text sink: the same at N = 7. With a hostile message as well (8 192 control bytes) two such values are enough. The count `fields_dropped` is there, so the loss is visible, but the person who sends the request decides that the audit fields are the ones lost.

Fix (any of): (a) when a field does not fit, leave out that field only and go on trying the later, smaller ones; (b) when a field does not fit, write it again with its value cut hard (for example to 64 bytes plus the mark) instead of dropping it; (c) count the value cap after escaping. And say in the sink docs: put the fields that matter first.

### B10 — minor — the macros name `str` without a path
`src/log/macros.rs` line 58: `::core::convert::AsRef::<str>::as_ref(&$target)`. A caller module with its own type named `str` breaks every macro call.

Ran: `pub struct str;` in a module that calls `::xbase::info!("m")`: error E0277 "the trait bound `str: AsRef<std_shadow::str>` is not satisfied". (All other shadowed names passed: modules `core`, `std`, `xbase`, `log`; types `Result`, `Some`, `None`, `Option`, `Level`, `Field`, `ToValue`, `AsRef`; local macros `format_args`, `stringify`, `module_path`, `log`.)

Fix: `::core::primitive::str`.

### B11 — minor — `privateKey` is not hidden by the default list
`src/log/redact.rs` lines 25–37. The list has `api_key` and `apikey`, but only `private_key`. Ran the default sinks over a list of keys: hidden were `apiKey`, `ApiKey`, `private-key`; shown was `privateKey`. Also shown, for the record (design, "contains" list): `pwd`, `pass`, `auth`, `bearer`, `key`, `access_key`, `jwt`, `signature`, `otp`, `pin`, `cvv`, `card_number`, `dsn`, `database_url`, and look-alikes (`pass\u{200b}word`, full-width letters, Cyrillic `а`).

Fix: add `privatekey` (and consider `access_key`/`accesskey`, `auth`, `pwd`, `signature`). List the words in the crate docs so users know what is not covered (the sink docs do list them).

### B12 — minor — docs of `debug()` and `display()` do not say that redaction does not look inside the value
`src/log/value.rs` lines 272–306. Ran: a struct with `#[derive(Debug)]` holding a `Secret<String>` and a `password: String`, logged as `holder = debug(&h)`: the line shows `key: Secret([redacted]), password: "PLAINPW"`. That is the expected behaviour (only the key of the field and the `Secret` type protect), and `log/mod.rs` says the message is not searched, but nothing says that the text of a `Debug` or `Display` value is not searched either. One sentence on `debug`, `display` and in "What is kept out of a line" is enough.

### B13 — minor — a converted std error prints its text twice
`src/error/convert.rs` line 39. The message is the std error's `Display` and the same error is kept as the cause. Ran: `Err::<(), _>(io::Error::other("x")).context("ctx")` prints `ctx: x [std.io, io]` / `caused by: x`; as a log field in text form it is `x: x`. This follows proposal 4.5 as written; it reads badly. Fix: a fixed message per conversion ("I/O error", "invalid UTF-8"), or skip a cause whose text equals the message when printing.

### B14 — minor — `util/escape.rs` says more than it does about invisible characters
`src/util/escape.rs` lines 8–11 ("no character that could ... hide from a reader"). The set was widened past the proposal (U+00AD, U+034F, U+115F, U+1160, U+17B4–5, U+180B–F, U+2061–4, U+206A–F, U+3164, U+FFA0), which is good; it is a deviation from proposal 5.7 that is not written down anywhere (there is no `docs/plan/deviations.md` yet), and `tests/common::first_unsafe_char` is said to hold "its own copy of the set" so it must be kept in step by hand. Still passed raw (ran `echo` on one sample of each group): variation selectors U+FE00–FE0F and U+E0100–E01EF, U+1D173–1D17A, U+2800, U+FFFC, the Arabic and other format characters (U+0600–0605, U+06DD, U+070F, U+110BD), non-characters, private-use characters, and every kind of space (U+00A0, U+2000–200A, U+202F, U+3000; in a text line these are inside quotes). None of them can break a line or change direction. Fix: either add the remaining `Cf`/variation-selector ranges, or reword the sentence to "control, direction and the listed invisible characters".

## More on the points the orchestrator already knows

- **Double escaping of an `xbase::Error` field.** It is not only the text form. In JSON the `message` string holds the already escaped text, so a parser reads back `a\nb` (backslash, n), not the line break: the JSON value does not round-trip the message, unlike every other value type (checked for all 1 112 064 scalar values: `msg`, `target`, key, `Str`, `Display` and a plain `io::Error` round-trip; an `xbase::Error` does not). The same holds for each cause that is itself an `xbase::Error`. Fix in one place: in `line.rs`, when `downcast_ref::<Error>()` hits, write the frames and `message()` raw through the capped writer instead of `{error}`.
- **Hidden exports / `__xbase_log_level`.** Nothing more, apart from B10 (`str`).

## Checked and found sound

How: probe tests written for this review, run with `cargo test --release` in the scratch copy.

**Injection (`tests/pz_inject.rs`).** Every Unicode scalar value (1 112 064), as `a{c}b`, at once in: target, message, a field key, a `Str` value, a `Display` value, a `Debug` value, an `xbase::Error` (message, context frame, text attribute, `io::Error` cause), a plain `io::Error` value, `Bytes`, a `char` value, and as the last character of a value; through `TextSink` and `JsonSink` (real `Write`, so the line break is seen). For each line: exactly one `\n` and it is last; no character of the proposal's unsafe set (my own copy of the set, and the one in `tests/common`); the text line parses with a strict parser of my own into exactly 8 fields; the JSON line parses with a strict parser of my own (no duplicate keys, lone surrogates refused) into exactly 11 keys and `msg`, `target`, the key, and the values read back equal to the input. Also `Display`, `{:?}`, `{:#?}`, `report()` and `echo` of the error: no unsafe character, no line break but the one before `caused by:`, never ends a line. 0 problems. The JSON checker in `tests/common` gave the same verdict as mine on all lines and on 44 hand-made bad and good documents.

**Forging (`tests/pz_caps.rs`).** `done user=admin`, `a" b="c`, `x\`, `x\"`, `\`, `"`, `"}{"`, empty, space, `=`, `[redacted]`, `null`, the cut mark itself, as target, message, key and value: field count and the following field are always right in both forms. Keys `ts`, `level`, `target`, `msg`, `fields_dropped`; `a,a,a_2`; `a_2,a,a`; `a,a_2,a,a_3,a`; keys that collide after cleaning (`a b`, `a_b`, `a=b`); empty keys; 64 fields with the same 100-byte key; multi-byte characters across the 64-byte cut: always unique, never a reserved name, never over 64 bytes.

**Caps.** Values of 1-, 2-, 3-, 4-byte characters and of characters that need escaping, at cap −4 … cap +4 for caps 0, 1–5, 2 047, 2 048, 2 049, 65 535, 65 536, 65 537 and `usize::MAX` (clamped to 65 536): whole at or below the cap, otherwise cut on a character border within one character of the cap, with the mark; when a large value is dropped whole, `fields_dropped` is there. Message (8 192) and target (2 048) the same. 0, 1, 63, 64, 65 and 10 000 fields. Worst case of everything at once (control bytes in a 9 000-byte message, 3 000-byte target, 100-byte keys, 70 000-byte values, 100 fields): lines of 51–65 K bytes, valid, at most 65 536. A `Display` that writes for ever: with the default cap 2 048 bytes were accepted per value, with cap 65 536 about 65 500 (then the field is dropped), with cap 0 none; a `Display` that ignores the error was called 1 000 000 times and nothing more was stored. `Err` from `Display`: `[format error]` after what was written, the record still goes out. An error whose `source()` is itself: 32 causes. Floats and integers of catalogue G17/G18: valid JSON. Memory per record is bounded by reading the code (one line buffer that stops at about 72 K, three key buffers of at most 384 bytes, 64 spans).

**Redaction (`tests/pz_time.rs`, `tests/pz_robust.rs`).** A `Secret` as field, `&&Secret`, `Option<Secret>`, inside a derived `Debug` struct, formatted with `{:?}` into a message, a context frame and an attribute: the marker never appears. `Secret` has no `Display` (compile error confirmed for `display(&secret)` and for a `Secret` as message). A value under a hidden key is never formatted (a `Display` that panics under key `password`: no panic counted). Case, `-`, `.`, space, added words, a word past byte 64 of the key, `default_redaction(false)`, `redact_keys` with upper case, an empty word and `İ`: as documented.

**Robustness (`tests/pz_robust.rs`).** A sink that panics; a panic payload whose drop panics; a sink that logs, flushes, changes the level, swaps and clears the global logger, opens and closes a scope, calls `init` and makes a `FlushGuard` inside `write`; a sink that drops the last handle to itself inside `write` with a `Drop` that panics; `init` over a sink whose `Drop` panics; a scope guard dropped, and a thread ending with a forgotten guard, each with such a sink; a `Display` that panics or logs (as message and as value); writers that fail, take one byte per call, answer `Interrupted` two times out of three, return `Ok(0)`, panic in the middle of a line (the next record is written; the half line stays, as documented), or log and flush from inside `write`: no panic got out and no call hung, except B1 and B5. Scope guards dropped out of order, forgotten on a thread that ends, logging and opening a scope from thread-local destructors at thread exit: no panic, and the fast level is back to the global one afterwards. `ScopeGuard` is not `Send` (compile error confirmed). Stress: 300 rounds of 16 logging threads and 6 threads that swap, clear, set levels, open nested scopes out of order and flush; after each round `enabled()` matched the global level with no scope alive; every line in the shared sink parsed. No deadlock, no stuck fast level, no panic.

By reading: no lock is held while user code runs (`GLOBAL` is held only around `Option` swaps and atomic stores; a `Logger` is never dropped under it; the sink mutex is held only around `write_all`/`flush` of the writer, which is user code by nature).

**Macros (`tests/pz_macro.rs`, compile probes).** From another crate, in a module that shadows `core`, `std`, `xbase`, `log`, `Result`, `Some`, `None`, `Option`, `Level`, `Field`, `ToValue`, `AsRef`, and the macros `format_args`, `stringify`, `module_path`, `log`; locals named `level`, `target`, `message`, `fields`, `key`, `value`; keys `r#type`, `r#fn`, `r#match`; both `target:` forms, a variable named `target` as message; trailing commas; 20 fields; expression position, `if`/`match` arms, closures, `async` blocks; `String` message, target and values still usable after the call; each argument evaluated once when enabled and not at all when disabled (the level expression of `log!` is always evaluated, once). In a `const`: a clean compile error (E0015). `info!("x {}", 1)`: "no rules expected".

**Errors (`tests/pz_err.rs`).** 8 bytes, `Send + Sync + Clone + 'static`. 33 and 1 000 frames; 17 attributes; replacing a key at the cap; `bad_code` plus 16 attributes (the 16th is dropped, as foundation note 6.8 says). Every malformed code shape of E3 and more (`_a.b`, `a._b`, NUL, U+202E, CR LF + `caused by:`): replaced, `bad_code` escaped; a 64-byte code is valid, 65 is not; multi-byte characters across byte 64 of a bad code; a 10 MB bad code gives 64 bytes. Cause loop: `chain()` 33 items, report 33 lines, `find_source` ends. Chain of 1 000: walks stop at 32, `find_source` finds a cause at depth 32 and not at 33. `FromUtf8Error`: the marker bytes are in no `Display`, `Debug`, attribute or chain text. `io::Error` text with ESC and LF is escaped in `Display` and `Debug`. `echo` at 119/120/121 characters with 1- and 4-byte, combining, control and direction characters: at most 120 input characters, cut on a border.

**Timestamps (`tests/pz_time.rs`).** Through `TextSink::clock`, against a slow day-by-day calendar walk written for the probe: every day from year −5 to 10005, three instants per day (first second, last nanosecond, a random one), 10 969 329 instants: 0 mismatches, both clamps right. Before 1970: −1 ns → `1969-12-31T23:59:59.999Z`, −0.9995 s → `…59.000Z` (floor). `i64::MIN`/`i64::MAX` seconds: clamped, no panic.

**Documented limits.** `panic = "abort"` (crate docs, `log` docs), the panic hook still printing (`log` docs), lines over `PIPE_BUF` (both sinks), the message not scanned (both sinks and `log` docs): all stated, in plain words. Not stated: B12.

## check.sh evasions

Each was applied to a fresh copy, then `tools/check.sh --no-cargo`, `cargo build`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` and `cargo check` for Windows and wasm were run. "Evaded" means all of them passed. None is covered by `tools/check-selftest.sh` (searched it for each).

| # | What was slipped in | Result | Suggested rule |
|---|---|---|---|
| C1 | `[lib] path = "lib2/lib.rs"` with a full copy of the sources in `lib2/` and `std::env::var` added there; `src/` left as a decoy | **Evaded.** Every source rule reads `src/` only. | Require the exact `[lib]` block; refuse `path`, `[[bin]]`, `[[example]]`, `[[test]]`, `[[bench]]`, and `.rs` files outside `src/`, `tests/`, `tools/`. Best: compare `Cargo.toml` byte for byte with an expected text plus the version line. |
| C2 | `#[path = "../../extra/zz.rs"] mod zz;` with `std::env::var` in `extra/zz.rs` | **Evaded.** Same effect as `include!`, which is banned. | Ban the word `path` in attributes (`#\[\s*path`). |
| C3 | A string constant inside an `impl` whose text holds a blank line, `#[cfg(test)]`, `mod x {`; real code with `std::env::var` follows and the `impl`'s own `}` closes the "module" | **Evaded.** Everything after the string is taken for test code. (The same trick with a block comment is caught, but only because rustfmt re-indents the comment.) | Refuse a `#[cfg(test)]` line when the code before it has an open string or block comment; simpler: require that the test module is the **last** `#[cfg(test)]`-shaped text and that brace depth is 0 on the line before it (count braces outside strings), or refuse multi-line string literals in library code. |
| C4 | Inside a `macro!{}` call (which rustfmt leaves alone), a string literal that spans lines so that the next source line starts with `// "` and then holds real code (`std::env::var("X")`) | **Evaded.** `library_code` drops the line as a comment. | Same fix as C3 (no multi-line string literals), or track string state across lines. |
| C5 | `"build" = "tools/zz.rs"` (quoted key), and `"bu\u0069ld" = …` | **Evaded** both: a build script runs. | Refuse quoted keys and `\u` in `Cargo.toml`, or the byte-for-byte manifest of C1. |
| C6 | `["features"]`, `["lints".clippy]` (quoted table names) | **Evaded** the manifest check. (Whether the lints table could weaken the in-source `deny` was not tested; the in-source level should win.) | As C5. |
| C7 | `option_env!("HOME")` | **Evaded.** `\benv\b` does not match inside `option_env`. | Add `option_env`. |
| C8 | `std::io::stdin().read_line(..)` | **Evaded.** A hidden input. | Add `stdin`. |
| C9 | `std::path::Path::new("/etc/xbase-weak").exists()` (also `metadata`, `read_dir`, `canonicalize`, `read_link`) | **Evaded.** File-system access without the word `fs`. | Ban `Path`, `PathBuf` outside `random/os_unix.rs`. |
| C10 | `std::time::UNIX_EPOCH.elapsed()` in `util/` (also passes in `random/`) | **Evaded.** Reads the clock without `SystemTime` or `now` (the self-test only has the `SystemTime::UNIX_EPOCH` spelling). | Add `elapsed` and `UNIX_EPOCH` to the one-place words. |
| C11 | `HashMap::<u8,u8>::new().hasher().build_hasher().finish()` | **Evaded.** Per-process random numbers without `RandomState`. | Add `HashMap`, `HashSet`, `BuildHasher`, `hasher` to the banned words (the crate needs none of them). |
| C12 | `std::thread::park_timeout(Duration::from_secs(1))`; `std::alloc::handle_alloc_error(..)` | **Evaded.** A sleep and an abort without the words. | Add `park`, `park_timeout`, `wait_timeout`, `handle_alloc_error`; consider banning `std::thread` outside tests. |
| C13 | A `macro_rules!` that builds the attribute from pieces: `#[allow(clippy::$l)]` called with `indexing_slicing`, and `#[$a($c::$l)]` called with `allow, clippy, indexing_slicing`; the item indexes a slice | **Evaded** both: clippy is silenced and the allowance is not counted. | Refuse `$` inside any attribute in library code, and refuse `#[$`. |
| C14 | `#[cfg(windows)]` (or `#[cfg(target_os = "haiku")]`) on a function that indexes, adds and casts | **Evaded.** Clippy runs for the host only; the other targets get `cargo check`. This is live today for `random/os_unsupported.rs` and the wasm `record_time`: the no-panic lints have never run on them. | Run `cargo clippy --target …` for the three targets; refuse `cfg(` on anything but the known list of conditions. |
| C15 | In `src/lib.rs`: `mod zz { pub(crate) fn zz() { crate::info!("xbase logs"); } }` | **Evaded.** `lib.rs` is skipped by the layer check, so code there may log. | Check `lib.rs` too: allow only `mod`/`pub mod`/`pub use`/`pub const VERSION` lines and attributes. |

Also evaded, smaller: an `.rs` file without the licence header in `examples/` (only `src`, `tests`, `tools` are searched); and panicking std calls that neither clippy's set nor a word rule sees — `String::truncate`, `str::split_at`, `Vec::remove`, `Vec::swap`, `step_by(0)`, `u32::pow(7, 99)`, `RefCell::borrow_mut`, `Vec::with_capacity(usize::MAX)` all passed in one function. The library uses three of this family today, each behind a check that I read and found right: `String::remove` and `String::truncate` in `log/line.rs` (lines 374, 740) and `Vec::remove` in `log/scope.rs` (line 59). A word list for these (`remove`, `truncate`, `split_at`, `swap`, `insert`, `drain`, `split_off`, `borrow_mut`, `copy_from_slice`, `step_by`, `chunks`, `windows`, `pow`, `abs`, `with_capacity`) with reviewed exemptions would turn "no panic" from a promise into a check.

Caught as intended (ran them): an `unsafe` block, `unwrap()`, `std::env::var`, `[dependencies]`, `build.rs`, a missing header in `src/`, a plain `#[allow(clippy::…)]`, `crate::log` from `hex`, `super::super::log`, `$crate` pasted with a token list, `crate::info!` from `hex`, indexing/arithmetic/casts in plain code and inside a local macro.

## Missing tests

1. B1: a sink (and a `flush`) that returns an `Error` whose cause panics when dropped.
2. B2, B3: a foreign error whose `Display` returns `Err`, through `From<io::Error>`, `{:?}` and `report()`.
3. B4: drop of a cause chain 1 000 000 deep (in a thread with a small stack).
4. B5: a writer that always returns `Interrupted`.
5. B9: later fields survive hostile earlier values (or the documented rule, with the count).
6. A sweep of **all** scalar values (the catalogue items G9/E12 name 16 characters; no test goes past a sample). It takes 40 s in release mode; a reduced form (every character of the escape set plus its neighbours, plus one in 1 000 of the rest) is enough for every run.
7. A strict text-line parser in `tests/common` (level, target, quoted message, `key=value` list), so that "a field cannot be forged" is tested by parsing and not by `contains`.
8. JSON round trip of an `xbase::Error` field with a control character (the known double escape has no failing test yet).
9. `privateKey`, and a pinned list of what the default words do **not** hide.
10. A caller type named `str` (B10); the level expression of `log!` evaluated exactly once when disabled.
11. `Display` of an error whose frames are empty strings (prints `: : : …`; pin it or skip empty frames).
12. The self-test cases for C1–C15.
13. `0.1f32` as a field (B7).
14. Timestamps for every day of years 0–9999 (the unit test covers 1969–2101 and the 400-year borders).

## Not checked

- `panic = "abort"` behaviour was not run; only the docs were read.
- Nothing was run on macOS, Windows, wasm or Rust 1.85.0; `tools/check.sh --release` and the self-test were not run by me as a whole (the rule part, build, clippy, fmt and the Windows/wasm type checks were, per case).
- Memory per record was bounded by reading and by counting accepted bytes, not by measuring the allocator. The "1 GiB `Display`" was stood in for by a writer of 16 MB that then stops.
- Lines over `PIPE_BUF` mixing between two processes was not reproduced.
- Whether a quoted `["lints"]` table can weaken the lints (C6).
- `tests/common` beyond the JSON checker and `first_unsafe_char`.
