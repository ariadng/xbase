# Foundation notes

Notes from package F0 for the agents that build on it. Read this after `PLAN.md` and the proposal. Where this file and the proposal differ, the code is as this file says; the orchestrator decides whether that stays.

This file was written when the foundation landed and was brought up to date after each fix round. Section 8 says what the final fix round changed in the things described here. The full record of differences from the plan is [`deviations.md`](deviations.md).

## 1. What is real and what is a stub

**Real, with tests:** all of `error`; `limits`; `util` (`escape`, `civil`, `clock`, `alphabet`, `alloc`, `stub()`); `ct`; `secret`; `padding`; the crate attributes; the check script and its self-test; `tests/common`.

**Real, because it was small or because others need it to compile** (the owner still reviews and tests it):

| Where | What |
|---|---|
| `log/level.rs` | `Level`, `LevelFilter`, `as_str`, `Display`, `FromStr`, `From<Level>` |
| `log/value.rs` | `Value`, `ToValue` and every impl in the list of proposal 3.7, `Field`, `display`, `debug`, `redacted` |
| `log/record.rs` | `Record` and its `pub(crate)` constructor |
| `log/logger.rs` | `Sink`, `Logger` (all methods) |
| `log/guard.rs` | the re-entry flag and the one `catch_unwind` |
| `log/global.rs` | only `Stats`, `stats()` and the three counters |
| `log/macros.rs` | all six macros in a first form; they call `log::enabled`, which is a stub that says `false` |
| `log/text.rs`, `json.rs`, `memory.rs` | the constructors and the option methods; `write` is a stub |
| `base64.rs`, `base32.rs` | the presets, `decode_padding`, `ignore_whitespace`, `ignore_case` |
| `uuid/mod.rs`, `ulid/mod.rs` | `NIL`, `MAX`, `MIN`, `MAX_UNIX_MILLIS`, `from_bytes`, `from_u128`, `as_bytes`, `to_bytes`, `to_u128`, `is_nil`, `is_max`, and every `From`/`TryFrom`/`FromStr`/`AsRef`/`Default` impl (the fallible ones call the stubbed `parse` and `from_slice`) |
| `random/os_unsupported.rs` | zeroes the buffer and returns `xbase.random.unsupported` (marked `// STUB`: R1 decides what an empty buffer gives) |

**Stubs:** everything else. A fallible stub returns `util::stub()`. An infallible stub has a `// STUB` line and returns a fixed value (`0`, `None`, an empty string, `text_len`). `tools/check.sh` reports 94 of them (55 calls, 39 marks).

Private fields of `Hex`, `Base64`, `Base32`, `UuidV7Generator`, `UlidGenerator`, `TextSink`, `JsonSink`, `MemorySink`, `LineOptions` and `Redact` are placeholders. Their owners may change them. Public names, signatures, derives and trait impls are frozen.

(Historical: every stub is written and every `SKELETON` line is gone; `util::stub()` was removed with the last one.) Stub files carried `#![allow(dead_code, unused_variables)] // SKELETON` at the top. **Remove that line when you write the file.** `limits.rs` and `util/mod.rs` carry one too (`dead_code` only), because nothing uses most of their items yet; the orchestrator removes those two when every package has landed. A `SKELETON` line left over is a failure with `--release`.

Stubbed items have a doc comment but no example. The owner adds a tested example to each public item (definition of done, item 6).

## 2. How to run the checks

```
bash tools/check.sh              # everything; about 25 seconds
bash tools/check.sh --no-cargo   # the rule checks only; about 1 second
bash tools/check.sh --verbose    # also lists stubs per file and every catalogue ID without a test
bash tools/check.sh --release    # stubs, SKELETON lines and unnamed catalogue IDs fail; runs the self-test
bash tools/check-selftest.sh -v  # 265 cases after the final fix round; about five minutes
```

Day to day the last line must be `check.sh: all checks passed`. Stubs, `SKELETON` lines and catalogue items of other packages are `info` lines, not failures.

### Rules of the script that you will meet

This list was brought up to date after the fix rounds (review findings C1 to C15 of [`../review/wave1-errors-logging.md`](../review/wave1-errors-logging.md), and finding S6 of the final security review). The self-test has 265 cases.

- **Words are matched in strings too.** These words fail anywhere in library code (outside comments and test modules): `unsafe`, `unwrap`, `expect`, `panic`, `todo`, `unimplemented`, `unreachable`, `assert` (and `debug_assert`, `_eq`, `_ne`), `process`, `exit`, `abort`, `include`, `env`, `option_env`, `stdin`, `print`, `println`, `eprint`, `eprintln`, `dbg`, `sleep`, `park`, `park_timeout`, `wait_timeout`, `wait_timeout_while`, `yield_now`, `handle_alloc_error`, `static mut`, `RandomState`, `DefaultHasher`, `HashMap`, `HashSet`, `BuildHasher`, `BuildHasherDefault`, `hasher`, `build_hasher`, `net`, `Instant`, `backtrace`, `Backtrace`, `available_parallelism`, `thread`, `spawn`. So an error message cannot say "the process" or "not expected"; reword it. `unwrap_or`, `unwrap_or_default`, `expected`, `thread_local` and the like are fine (word borders). Doc comments are comments to these rules.
- **Doc examples are code.** `cargo test` runs them, hidden `# ` lines included, so the script reads every line inside a code fence of a doc comment and refuses there: `unsafe`; `process`, `Command`, `exit`, `abort`; `net` and the socket types (the address type `std::net::Ipv4Addr` is let through); `env`, `option_env`; `fs`, `File`, `OpenOptions`, `Path`, `PathBuf`, `read_dir`, `include`; `stdin`, `sleep`, `thread`, `spawn`, backtraces, `available_parallelism`. A fence marked `text` is not code.
- **Tests:** no socket, no write to the file system, no `unsafe`; a child program only in `tests/random.rs`.
- **Words allowed in one place:** `fs`, `Path`, `PathBuf`, `exists`, `try_exists`, `metadata`, `symlink_metadata`, `read_dir`, `read_link`, `canonicalize`, `is_file`, `is_dir`, `is_symlink` only in `random/os_unix.rs`; `SystemTime`, `UNIX_EPOCH` and `elapsed` only in `util/clock.rs`, `util/civil.rs` and `log/`; the word `now` only in `util/clock.rs` and `log/`; `catch_unwind` and `AssertUnwindSafe` only in `log/guard.rs`; `black_box` only in `ct.rs` and `secret.rs`; `stderr`, `stdout` only in `log/text.rs` and `log/json.rs` (in `log/global.rs` exactly `TextSink::stderr()`, `JsonSink::stderr()` and the two `stdout()` forms are let through). The ID fix round adds one more: the single line `std::process::id()` in `uuid/v7.rs`.
- **No block comments** (`/* */`) in library code, and no `#[path]` attribute or `path = "..."`.
- **Strings:** a string literal may run over a line end, but no line inside it may start like a `//` comment or like `#[cfg`, and no string may still be open where the library code of a file ends.
- **Attributes:** no `$` in or right after an attribute's `#`; no `#` at the end of a line; no macro variable on a line with `allow(`, `expect(`, `warn(`, `deny(`, `forbid(` or `cfg_attr(`.
- **`#[cfg(...)]`:** only `unix`, `not(unix)`, `any(not(unix), test)`, `all(target_family = "wasm", target_os = "unknown")` and its `not(...)`, each alone on its line. A new condition is added to the list in the script. `cfg!(...)` as an expression is not on the list: both of its branches are compiled on every target.
- **`src/lib.rs`** may hold only inner attributes, `mod`, `pub use` and the `VERSION` line (and its doc comments).
- **`Cargo.toml`:** `[package]` and `[lib]` only; bare keys from a list in the script (`exclude` is on it, `include` is not); values that are one plain string, a boolean or a list of plain strings; no backslash anywhere; `[lib] path` is `"src/lib.rs"`.
- **Files:** no `.rs` file outside `src/`, `tests/`, `tools/`; no `src/main.rs`, no `src/bin`; no cargo, clippy, rustfmt or toolchain configuration file.
- **Layering is a hard failure.** Layers as the script has them: `error`, `limits`, `util` 0; `ct`, `padding` 1; `secret` 2; `hex`, `base64`, `base32` 3; `random`, `log` 4; `uuid` 5; `ulid` 6. A file may name `crate::x` only when `x` is its own module or on a lower layer. Nothing outside `src/log/` may name `crate::log`.
- **Write crate paths so the script can read them:** `use crate::error::{Error, Result};` is fine. Refused: `use crate::{error, util};`, `crate::*`, `crate ::`, `use crate as x`, a path broken after `crate::`, `super::` in a file directly under `src/` or in a `mod.rs` (inside `src/uuid/parse.rs`, `super::Uuid` is fine), `super::super`, `extern crate`, `xbase::` as a path, and the word `crate` in a string.
- **Test modules:** `#[cfg(test)]` alone on a line at column 0, a blank line before it, `mod tests {` right after it, the closing `}` at column 0, nothing after it. No `rustfmt::skip`.
- **Clippy allowances:** every `#[allow(clippy::...)]` in library code must be in `tools/clippy-allow.txt` with path and count. The list has two entries (section 4). Use `checked_*`, `wrapping_*`, `saturating_*`, `get()`, `try_from`, `div_euclid`, `rem_euclid` and array patterns (`let [a, b] = x.to_le_bytes();`) and you will not need more.
- **Clippy runs for four targets:** the host with `--all-targets`, and the library alone for `x86_64-pc-windows-msvc`, `aarch64-apple-darwin` and `wasm32-unknown-unknown`, each with warnings denied. So code behind a `#[cfg]` is linted too.
- **The doc step** hands `RUSTDOCFLAGS="-D warnings"` to cargo with `env`.
- **Licence header:** the three lines and a blank fourth line, on every `.rs` file in `src/`, `tests/`, `tools/`.
- **Catalogue IDs** are read from two files: section 7 of `proposal.md` and the tables of [`catalogue-additions.md`](catalogue-additions.md) (a row whose first cell is an ID). A test names an item with a comment that **starts** with the ID: `// B8`, `// B8, B9`, `// B8 and B9`, `// B8: trailing bits`. An ID later in a comment (`// see B8`) does not count, and neither does one after a string on the same line. Put the comment on its own line inside the test.

## 3. Internal signatures you can rely on

```rust
// util
pub(crate) fn util::stub<T>() -> Result<T>;                      // Err(internal "xbase.internal", "not implemented")
pub(crate) fn util::internal(what: &'static str) -> Error;       // use where other code would panic
pub(crate) fn util::u64_from_usize(value: usize) -> u64;

// util::escape — the one escaper
pub(crate) fn is_unsafe_char(c: char) -> bool;                   // the escape set (wider than proposal 5.7, see section 8); NOT `\` and `"`
pub(crate) enum Form { Plain, Text, Json }
pub(crate) fn write_escaped(out: &mut impl fmt::Write, s: &str, form: Form) -> fmt::Result;
pub(crate) fn write_plain_escaped(out: &mut impl fmt::Write, s: &str) -> fmt::Result;  // errors: unsafe set and `\`
pub(crate) fn write_text_escaped(out: &mut impl fmt::Write, s: &str) -> fmt::Result;   // text lines: also `"`
pub(crate) fn write_json_escaped(out: &mut impl fmt::Write, s: &str) -> fmt::Result;   // inside of a JSON string; you write the quotes
pub(crate) fn escaped<W: fmt::Write>(out: &mut W, form: Form) -> Escaped<'_, W>;       // a fmt::Write that escapes: write!(escaped(out, Form::Text), "{value}")

// util::civil
pub(crate) fn civil_from_days(days: i64) -> (i64, u8, u8);       // right for every i64
pub(crate) fn rfc3339_millis(time: SystemTime) -> [u8; 24];      // always ASCII; clamped to years 0000..=9999
pub(crate) fn rfc3339_from_unix(seconds: i128, millis: u32) -> [u8; 24];

// util::clock
pub(crate) const MAX_UNIX_MILLIS: u64;                           // 2^48 - 1
pub(crate) fn unix_millis() -> Result<u64>;                      // xbase.clock.before_epoch / too_far
pub(crate) fn millis_of(time: SystemTime) -> Result<u64>;        // the same checks on a given time
pub(crate) fn check_millis(millis: u128) -> Result<u64>;         // only the upper limit

// util::alphabet
pub(crate) const CROCKFORD: &[u8; 32];  pub(crate) const HEX_LOWER: &[u8; 16];  pub(crate) const HEX_UPPER: &[u8; 16];
pub(crate) fn hex_value(byte: u8) -> Option<u8>;                         // plain, both cases; for IDs
pub(crate) fn crockford_value(byte: u8, lenient: bool) -> Option<u8>;    // plain, both cases; lenient adds I, L -> 1 and O -> 0
pub(crate) fn mask_in_range(byte: u8, low: u8, high: u8) -> u8;          // 0xFF or 0x00, no branch on data; for the codecs
pub(crate) fn mask_eq(a: u8, b: u8) -> u8;                               // 0xFF or 0x00
pub(crate) fn select(mask: u8, a: u8, b: u8) -> u8;                      // a when mask is 0xFF, b when 0x00

// util::alloc
pub(crate) fn vec_with_capacity(n: usize) -> Result<Vec<u8>>;    // xbase.alloc.failed, attribute `bytes`
pub(crate) fn string_with_capacity(n: usize) -> Result<String>;

// error
pub mod error::codes;                                            // one `pub const` per code, and `ALL`

// log (inside src/log/)
pub(crate) fn Record::new(level, target: &'a str, message: &'a dyn fmt::Display, fields: &'a [Field<'a>], time: SystemTime) -> Record<'a>;
pub(crate) enum guard::Outcome { Done, WriteError, SinkPanic, Reentrant }
pub(crate) fn guard::run(work: impl FnOnce() -> crate::Result<()>) -> Outcome;
pub(crate) fn global::count(outcome: Outcome);                   // adds to the counters of stats()
pub(crate) const fn Level::number(self) -> u8;                   // 1..=5
pub(crate) const fn LevelFilter::{number, from_number, passes};
pub(crate) struct line::LineOptions { timestamps: bool, clock: Option<fn() -> SystemTime>, redact: Redact, max_value_bytes: usize }
pub(crate) fn LineOptions::{new, time_of, set_max_value_bytes, add_redacted_words};   // time_of(&record): the sink's clock, or else record.time()
pub(crate) enum line::LineFormat { Text, Json }
pub(crate) fn line::build_line(format: LineFormat, options: &LineOptions, record: &Record<'_>) -> Result<String>;  // stub
pub(crate) struct redact::Redact { use_defaults: bool, .. }   // new(), add_word(&mut self, word), hides(&self, key)
pub(crate) const redact::DEFAULT_REDACTED_WORDS: [&str; 11];
#[doc(hidden)] pub fn log::__log(level, target, message, fields);   // what the macros call; G1 writes its body
```

Every cap is a constant in `src/limits.rs`; a unit test there pins the values of plan 5.4. `RANDOM_DRAW_BUFFER_BYTES` (256) is there for R1.

On `wasm32-unknown-unknown` a record carries 1970-01-01 as its time and the clock is not read (std would panic there); that keeps the platform statement of proposal 9 true for logging with `timestamps(false)`. It is type-checked only.

How the dispatch works today, for G1 and G2: `Logger::log` checks the level, then calls `guard::run`. Inside the guard the record is made (the time is read there) and handed to `Sink::write`. An `Err` from the sink, a panic, and a call made while the thread is already inside the guard are counted. No lock is held. The counters are for the whole program, so a test must compare "before" and "after" and allow other tests to have added to them.

## 4. Where the result differs from the proposal

| # | Where | Difference | Why |
|---|---|---|---|
| 1 | `util::escape` | A third form, `Plain`, next to text and JSON. It escapes the unsafe set and `\`, but not `"`. `Error`'s `Display`, `Debug`, `Report` and `echo` use it. | With the text form an error such as `no field "name"` would print as `no field \"name\"`. A quote cannot break a line or drive a terminal. Inside an attribute value, which the report puts in quotes, the text form is used, so a value cannot close its own quotes. `is_unsafe_char` is exactly the set of 5.7 without `\` and `"`; the writers add those two as their form needs. |
| 2 | `Error` `Display` | Dropped context frames show as ` (N more)` at the **end** of the line: `c32: ... c1: message (3 more)`. | The proposal says `... (N more)` without a place. |
| 3 | `Error::new` | For a bad code, `bad_code` holds the first 64 **bytes** of the given text (fewer when a character would be split), then escaped in the plain form. | "cut at 64" was open. |
| 4 | `Error::chain` | Yields the error and then at most 32 causes: 33 items at most. `find_source` does not look at the error itself. | "at most 32 steps" was open; E11 asks for a cause at depth 32 to be found. |
| 5 | `Report` | Text attributes print as `key="value"`. A cause that is itself an `xbase::Error` prints with its code, kind and attributes, like the first line. | A bare text value could fake another attribute. |
| 6 | `error::codes` | A public module with one constant per code and `codes::ALL`. `Chain` is public as `xbase::error::Chain`. | Section 3 says `pub mod error; // echo, is_valid_code, codes` and returns `Chain<'_>` from a public method. |
| 7 | Extra derives and impls | `Report`: `Clone`, `Copy`, `Debug`. `Chain`: `Clone`, `Debug`. `Value`, `Field`: `Clone`. `DisplayValue`, `DebugValue`: `Clone`, `Copy`. `hex::Display`: `Debug`, `Clone`, `Copy`. `UuidV7Generator`, `UlidGenerator`: `Debug`, `Default`. `FlushGuard`, `ScopeGuard`: `Debug`, `#[must_use]`; `ScopeGuard` is not `Send`. | `Default` on the generators avoids a clippy allowance (`new_without_default`). `Value: Clone` is needed for `impl ToValue for Value`. The rest is plain usefulness. Nothing was left out. |
| 8 | `tools/clippy-allow.txt` | Not empty: two entries, `clippy::should_implement_trait` on `UuidV7Generator::next` and `UlidGenerator::next`. | The name `next` is frozen by section 3; the lint wants an `Iterator`, which these are not. |
| 9 | Layering | Finer than plan 5.1 in two places: `secret` is above `ct` (`Secret::eq_ct` calls `ct::eq`), and `ulid` is above `uuid` (the two `From` impls live in `ulid/mod.rs`). | "Strictly lower" cannot hold inside one layer, and the public API needs both uses. |
| 10 | `SystemTime` | Also allowed in `util/civil.rs`. The script adds a rule: the word `now` only in `util/clock.rs` and `log/`. | `rfc3339_millis(time: SystemTime)` is a frozen signature in that file. The extra rule keeps "only the clock reads the time". |
| 11 | `net` | `std::net::AddrParseError` in `error/convert.rs` is let through, and only that. | Section 3.1 lists the conversion. |
| 12 | `stderr`, `stdout` | The four calls `TextSink::stderr()` and so on are let through in `log/global.rs`. | `log::init` must name them. |
| 13 | `tests/util_civil.rs` | Not created. The civil-date tests (G45 to G48) are unit tests in `src/util/civil.rs`. | `util::civil` is `pub(crate)` and cannot be reached from an integration test until a sink prints a time. G2 can add line-level tests. |
| 14 | `tests/common_check.rs` | A test file that is not in the list of 10.3. It tests `tests/common` itself. | The generator and the JSON checker are used by every package; they need tests of their own. |
| 15 | Doc examples | The 42 code constants share one example on `codes`. Stubs have no examples yet. | See section 1. |
| 16 | `LineOptions::clock` | `Option<fn() -> SystemTime>`, `None` by default. `LineOptions::time_of(&record)` gives the sink's clock when one was set, or else the time the record carries. | The proposal names the field without a type. With a plain `fn` a sink could not tell "no clock set" from "the system clock", and `Record::time()` would never be printed. |
| 17 | `random/os.rs` | `#[cfg(unix)] mod os_unix;` and `#[cfg(not(unix))] mod os_unsupported;` are declared in `random/mod.rs`; `os.rs` re-exports `fill` from the right one. | One way to do what 2.1 describes. |

## 5. Using `tests/common`

```rust
mod common;
use common::{Rng, json, mutate, first_unsafe_char};
```

- `Rng::new(common::DEFAULT_SEED)`: SplitMix64, the same values on every run. `next_u64`, `next_u128`, `next_u8`, `bool`, `one_in(n)`, `below(end)`, `range(low, high)` (both ends), `pick(&items)`, `fill(&mut buf)`, `bytes(len)`, `len()` (weighted toward 0 to 64 and block borders), `byte_string()`, `ascii_from(alphabet, len)`, `char()` (often hostile), `string(max_chars)`.
- `common::DEFAULT_CASES` is 10 000, the count the plan gives for property tests.
- `mutate::{flip_bit, delete, insert, repeat, swap_case, add_padding, add_whitespace, cut_in_char, any}`: each takes `(&mut Rng, &[u8])` and returns a changed copy. `cut_in_char` gives invalid UTF-8.
- `json::parse(text)` and `json::parse_line(line)` return `Result<Json, String>`. Strict RFC 8259, and a duplicate key is an error. `parse_line` also wants one object, one `\n` at the end and no other line break. `Json` has `get(key)`, `keys()`, `as_str()`, `as_array()`, `as_bool()`, `as_number()`, `as_u64()`, `as_i64()`, `as_f64()`, `is_null()`.
- `first_unsafe_char(text)` gives the first raw character of the escape set, with its own copy of the set. `common::HOSTILE_CHARS` has samples from each group, plus `"` and `\`.
- The file has `#![allow(dead_code)]`, so a test file may use only part of it.
- It is test code. `Rng` must never be used for anything a program depends on.

## 6. Catalogue: what was found

Nothing was changed in the catalogue. These points are for the orchestrator.

1. **E3, E5, E10** leave details open; the choices are rows 2 to 4 of section 4 and the tests pin them.
2. **E12** names "a lone `"`" as input. It is not escaped in error text (row 1). The required result of E12 only speaks of control and direction characters, so the test passes as written.
3. **S7** asks to read the buffer back "through `resize`". `resize` writes zeros itself, so that step proves nothing alone. A unit test in `src/secret.rs` reads the whole buffer before anything is written again; the integration test does what S7 says and points there.
4. **S13** is covered at the level of the type (`Secret::to_value()` is `Value::Redacted`). The lines themselves are G26, in G2.
5. **G45 to G48** are unit tests (row 13).
6. **Possible gap in the escape set of 5.7** (closed: the set was widened after the wave 1 review and again after the edge-case audit, see section 8). Some invisible or layout characters are not in it: U+00AD (soft hyphen), U+034F, U+115F, U+1160, U+180E, U+2061 to U+2064, U+3164, U+FFA0, the variation selectors (U+FE00 to U+FE0F, U+E0100 to U+E01EF), and U+1D173 to U+1D17A. None of them can break a line or change direction, so they are not a way to inject a record; they can hide text from a reader. `is_unsafe_char` follows the proposal exactly. Adding them is a one-line change plus the unit test table in `util/escape.rs` and `first_unsafe_char` in `tests/common`.
7. **Possible gap in the logging promise.** When a sink or a message panics, the panic is caught and counted, but Rust's default panic hook has already written `thread ... panicked at ...` to stderr. xbase cannot stop that without replacing the hook of the whole program, which it must not do. G24 and G37 pass as written; the documents should say that the hook still prints.
8. **Missing item: frames past the cap and attributes.** No catalogue item says what happens to `bad_code` when 16 attributes are then added. Today `bad_code` takes one of the 16 places.
9. **Missing item: `Context` on a `Result` whose error is already an `Error` with 32 frames.** It behaves as E5 (covered by the same code path, not by its own test).

## 7. Not done, or uncertain

- No test was run on any platform but Linux x86-64. The three other targets are type-checked only.
- Clippy ran on the default toolchain (1.97) only; it reads `rust-version = "1.85"` from `Cargo.toml`. The 1.85.0 toolchain built and ran the tests.
- `ct::eq` was not looked at as machine code. That is the work of the security review (S1).
- The macros are a first form. G1 owns them and tests hygiene, temporaries and the grammar (G51 to G55).
- The self-test's release cases for stubs pass partly because the tree still has stubs of its own. When the stub count reaches zero they prove more; nothing needs changing.

## 8. After the final fix round

What changed in the things this file describes. The reasons are in [`deviations.md`](deviations.md), section 12, and the tests in [`../review/final-fixes.md`](../review/final-fixes.md).

- **The escape set** (`util::escape::is_unsafe_char`) is every control, format and invisible character, the variation selectors, every space but U+0020, the non-characters and U+2800, as of Unicode 16.0. The set is written out four times, each in another way, and the copies are compared for every scalar value: in `src/util/escape.rs` (the function and the table of its unit test), in `tests/common` (`first_unsafe_char`), in `tests/common_check.rs` and in `tests/log_sweep.rs`. Change all of them together.
- **`util::escape`** no longer has `write_json_escaped` and `escaped`; `escaped_len(c, form)` gives the bytes a character takes in a line. **`util::stub`** and **`util::alphabet::select`** are gone.
- **`limits.rs`** has three more constants: `LOG_REDACT_KEY_BYTES` (1 024), `ID_CLOCK_BACK_MILLIS` (10 000), and `LOG_MAX_WRITE_INTERRUPTS`, which is `RANDOM_MAX_INTERRUPTS` (1 024 retries; the 1 025th interrupted call in a row is the error).
- **`log/line.rs`:** the writer of a sink is `SharedWriter`, a lock around the writer and a note that says whether the last write may have ended inside a line. `write_record` writes a line break first when the note is set. `Capped`, the writer every untrusted text goes through, also knows how much room the line has, and cuts a text to it. `write_line` writes the fields in two rounds.
- **`log/redact.rs`:** `Redact::hides` reads at most 1 024 bytes of a key and folds it to `a-z0-9` in a buffer on the stack.
- **`error`:** `with_source` takes an `Error` out of `Box`, `Arc` and `io::Error` (`into_cause`); `with_plain_source` and `with_error_as_message` are the crate-internal forms.
- **The generators** keep one more number, the largest clock reading they were given.
- **Tests:** `tests/log_fresh.rs` is a test program with one test, on purpose; do not add a second test to it. `tests/random.rs` starts itself again as a child program for two tests (no free file descriptor; standard streams closed). `tests/secret.rs` reads `/proc/self/mem` to see a wiped buffer.
- **Counts after the round:** 1 127 tests (229 unit tests, 620 integration tests in 31 files, 278 doc examples) and 10 slow ones; 303 catalogue items (231 of the proposal, 72 added); 265 self-test cases.
