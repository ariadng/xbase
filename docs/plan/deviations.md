# Deviations from the plan and the proposal

Every place where xbase 2026.11.0 differs from [`PLAN.md`](PLAN.md) and [`proposal.md`](proposal.md), with the reason. Collected by package H1 from [`foundation-notes.md`](foundation-notes.md) (section 4), the review and fix records in [`../review/`](../review/), and the tests.

The proposal is not edited after the fact: it stays what was proposed. Where this file and the proposal differ, the code is as this file says.

## Contents

1. Public API added
2. Behaviour behind unchanged signatures
3. The random source
4. Logging rules
5. Error rules
6. Layers, files and the check script
7. Catalogue items whose rule changed
8. Catalogue items added
9. Caps
10. Documents and tests
11. The ID fix round

---

## 1. Public API added

Nothing of the API sketch (proposal section 3) was removed, and no signature of it changed.

| # | Item | Why |
|---|---|---|
| 1 | `xbase::error::codes`: a public module with one constant per error code of xbase (42), and `codes::ALL` | Section 3 says `pub mod error; // echo, is_valid_code, codes` without a shape. A constant per code lets tests and callers name a code without typing its text. |
| 2 | `xbase::error::Chain` is a public type | `Error::chain` is public and returns it. |
| 3 | `log::Value::F32(f32)`; `f32::to_value()` gives it (it gave `Value::F64` at first) | Review finding B7: `0.1f32` printed as `0.10000000149011612`. The enum is `#[non_exhaustive]`. |
| 4 | `log::DisplayValue::into_value`, `log::DebugValue::into_value`, `impl From<DisplayValue<'a>> for Value<'a>`, `impl From<DebugValue<'a>> for Value<'a>` | Review finding B8: `Field::new("k", display(&x).to_value())` does not compile in one expression, because `to_value(&self)` ties the value to the wrapper. `into_value` ties it to what was wrapped. `to_value` is unchanged. |
| 5 | `log::__enabled` and `log::__key`, next to `log::__log`: public, hidden from the documents | The macros call them. `__enabled` is the level test that also knows about scoped loggers; `__key` turns a raw name such as `r#type` into the key `type`. |
| 6 | Extra derives and impls. `Report`: `Clone`, `Copy`, `Debug`. `Chain`: `Clone`, `Debug`. `Value`, `Field`: `Clone`. `DisplayValue`, `DebugValue`: `Clone`, `Copy`. `hex::Display`: `Debug`, `Clone`, `Copy`. `UuidV7Generator`, `UlidGenerator`: `Debug`, `Default`. `FlushGuard`, `ScopeGuard`: `Debug`, `#[must_use]`. | `Default` on the generators avoids a clippy allowance. `Value: Clone` is needed for `impl ToValue for Value`. The rest is plain usefulness. |
| 7 | `ScopeGuard` is not `Send` | A scope belongs to the thread that opened it. |
| 8 | `hex::Display` has a hand-written `Debug` that prints `Display { len: N }` | Review finding A2: the derived one printed the bytes. |

## 2. Behaviour behind unchanged signatures

| # | Where | Proposal | Now | Why |
|---|---|---|---|---|
| 9 | Order of checks in the three decoders (3.3) | (1) length rules that need no scan, (2) the first bad character, (3) padding, (4) trailing bits | (1) the first bad character, (2) the length, (3) the padding, (4) the unused bits, (5) for `decode_into` only, and only for valid text, the room in the buffer | Orchestrator's ruling 1 after the wave 1 review. A bad text is always reported as a bad text, with a position. The success path still has no branch on data: the scan folds a flag over the whole text of any length. |
| 10 | `decode_into` with a bad text and a buffer that is too small | not stated; the first code gave `buffer_too_small` | the error of the text; `buffer_too_small` is given only for valid text, and its `needed` is the real size | Ruling 2. |
| 11 | A misplaced `=` | not stated for a text that also has a bad length | The `=` characters at the very end are the padding; any other `=` is a bad character at its position. With the Crockford alphabet and padding forbidden, `=` is a bad character wherever it stands. | Follows from row 9. |
| 12 | `decode_padding` against the encoder | "`decode` of `encode(x)` is `x` for every preset" | Still true for every preset. `Required` on a no-pad preset, or `Forbidden` on a padded one, makes a codec that refuses its own output; documented at both methods and at every preset. | Review finding A5. The decoder refuses; it never reads wrongly. |
| 13 | Messages of the shared encoding errors | one per codec | one wording for `xbase.encoding.too_long` and one for `xbase.encoding.buffer_too_small`, from `src/util/codec.rs` | Ruling 3, finding A7. |
| 14 | `random::fill(&mut [])`, `bytes(0)`, `array::<0>()`, `shuffle` of one item, `choose` from nothing | `Ok` on every platform, the source is not touched | The source is opened and checked for every length. `Ok` only where a call for real bytes would give `Ok`; on a platform without a source these are `xbase.random.unsupported`. | Ruling 4: `Ok` means the same for every length. |
| 15 | `Error`'s `Display` when frames were dropped | `... (N more)`, no place given | ` (N more)` at the end of the line | Was open. |
| 16 | `Error::new` with a bad code | "cut at 64" | `bad_code` holds the first 64 bytes of the given text (fewer when a character would be split), escaped | Was open. `bad_code` takes one of the 16 attribute places. |
| 17 | `Error::chain` | "at most 32 steps" | the error and then at most 32 causes: 33 items. `find_source` does not look at the error itself. | Was open; item E11 asks for a cause at depth 32 to be found. |

## 3. The random source

| # | Proposal (5.1) | Now | Why |
|---|---|---|---|
| 18 | The handle is checked on every call, before the read | Checked before the read **and after it** | A descriptor closed and reused during the read is caught when it is still the other file afterwards. What this cannot catch is stated in the docs and in `docs/security.md` (L6). |
| 19 | "If the check fails, the handle is dropped" (also catalogue R23) | A handle that passed a check once and fails a later one is **abandoned, never closed**. A handle that fails its first check is closed. | Its descriptor number may belong to another file by now; closing it would close that file. One rule for every handle (finding A1). One descriptor stays open per such event. |
| 20 | Unix systems other than Linux and Android: "checked as a character device" | Also: the same device number (`st_rdev`) as the first handle that passed | Finding A4: any character device passed (a terminal, `/dev/zero`). `st_dev` and `st_ino` are not used: after a `chroot` a new node for the same device has other values. |
| 21 | The devices are opened in the normal way | On Linux and Android, on the architectures where the value of `O_NONBLOCK` is known, `/dev/urandom` is opened without waiting. `/dev/random` is first opened without waiting, checked and closed, then opened in the normal way for the read that must wait (two opens for one run of the gate; catalogue R25). | Ruling 5: a named pipe in the place of a device made the call hang. `OpenOptions::custom_flags` is safe and stable. The values: `0o4000` for x86, x86-64, ARM, AArch64, RISC-V, s390x, PowerPC and LoongArch64; `0o200` for MIPS; `0x4000` for SPARC; none for anything else. Only x86-64 was run. |
| 22 | A read error is returned | When a read fails **and** the handle then fails its check, the call is done once more on a new handle | A descriptor closed under a read shows up exactly like this. |
| 23 | "Rejection-sampling refills: 64" | 64 refills of a 256-byte buffer, 8 bytes per try: at most 2 048 tries for one number | The cap of the plan, said in tries. |
| 24 | `random/os.rs` picks the platform | `#[cfg(unix)] mod os_unix;` and `#[cfg(not(unix))] mod os_unsupported;` are declared in `random/mod.rs`; `os.rs` re-exports `fill` from the right one | One way to do what the file list describes. |

## 4. Logging rules

| # | Proposal (5.7) | Now | Why |
|---|---|---|---|
| 25 | A cap on a message, a target or a value counts bytes before escaping | Counts the bytes the text takes in the line, **after escaping** | Finding B9: one control byte becomes six, so a few capped values could fill a line. For text that needs no escape nothing changes. |
| 26 | The first field that does not fit is left out, and every field after it | Only the field that does not fit is left out; later fields are still tried. The last 64 bytes of a line stay free for `fields_dropped=N`. With the default value cap the first 20 fields always fit. | Finding B9: the sender of a request decided which audit fields were lost. |
| 27 | Key redaction: the lower-cased key contains a word; `-`, `.` and space read as `_` | Key and word are lower-cased and `_`, `-`, `.` and spaces are **taken out**, then "contains" | Finding B11: `privateKey` was shown. Hides everything the old rule hid, and camel case and joined forms. |
| 28 | An `xbase::Error` in a line: its `Display` text | Its frames and message as stored, escaped once. In JSON the message reads back as it was given. | The `Display` text is already escaped; it was escaped twice. |
| 29 | A converted std error in a line | The cause line that only repeats the message is left out | Finding B13. |
| 30 | `write_all` completes the line | A loop of xbase's own; 1 024 interrupted writes in a row are a write error | Finding B5: a writer that always answers "interrupted" held the call for ever. |
| 31 | What a sink returns is dropped after the guard | The error a sink returns, a panic payload, work that is not run, and a sink whose last handle xbase drops are all dropped inside the caught region | Finding B1 (critical): an error whose cause panics in `Drop` got out of the log call. |
| 32 | The macros name `str` | `::core::primitive::str` | Finding B10: a caller with its own type named `str` broke every call. |
| 33 | `LineOptions::clock`, no type given | `Option<fn() -> SystemTime>`, `None` by default; a sink prints the time of the record unless a clock was set | With a plain `fn` a sink could not tell "no clock set" from "the system clock". |
| 34 | Cap on the target | 2 048 bytes (the default value cap), not in the table of the plan | A target is data too. |
| 35 | wasm | On `wasm32-unknown-unknown` a record carries 1970-01-01 as its time and the clock is not read | std would panic there. |
| 36 | The caught panic | Still printed by Rust's default panic hook | Catalogue items G24 and G37 pass as written; xbase must not replace the hook of the whole program. Stated in the documents. |

## 5. Error rules

| # | Proposal (4.5, 4.6, 4.8) | Now | Why |
|---|---|---|---|
| 37 | One escaped form for error text | A third form of the escaper, "plain": the unsafe set and `\`, but not `"`. `Display`, `Debug`, the report and `echo` use it. Inside a quoted attribute value the text form is used. | An error such as `no field "name"` would print as `no field \"name\"`. A quote cannot break a line. |
| 38 | The escape set of 5.7 | Wider: also U+00AD, U+034F, U+115F to U+1160, U+17B4 to U+17B5, U+180B to U+180F, U+2061 to U+2064, U+206A to U+206F, U+3164, U+FFA0 | Invisible characters the proposal missed (foundation note 6.6, finding B14). Deliberately not escaped: variation selectors, spaces, the other format characters, non-characters, private-use characters. |
| 39 | Report line: `text [code, kind] key=value`, the text never quoted, keys as given | The text is put in quotes, with `"` and `\` escaped, when it holds `[`, `]` or `=` or begins with `"`. Attribute keys are cleaned to `A-Z a-z 0-9 _ . -`. Text attributes print as `key="value"`. A cause that is an `xbase::Error` prints with its code, kind and attributes. | Finding B6: the line could be forged from a message. |
| 40 | A converted std error prints its text in the first line and again as `caused by:` | Printed once. The cause itself is unchanged (`source()`, `chain()`, `find_source`). A cause set by hand is always printed. | Finding B13. |
| 41 | `to_string()` of the std error | Taken through a capped writer: an `Err` from its `Display` gives `<display failed>` after what was written; the text is cut at 8 192 bytes with `…<cut>` | Findings B2 and B3: a panic. |
| 42 | No limit on how many causes are kept | At most 1 024 causes below one error; the deepest are dropped, down to the nearest 512, and counted; the report says `(N causes dropped)`. `Drop` of an error is a loop. | Finding B4: a stack overflow on drop. |
| 43 | Empty context frames | Printed as they are (`": : m"`) | Pinned, not skipped: hiding an empty frame would hide a bug of the caller. |

## 6. Layers, files and the check script

| # | Plan | Now | Why |
|---|---|---|---|
| 44 | Five layers (plan 5.1) | Seven in the script: `error`, `limits`, `util` 0; `ct`, `padding` 1; `secret` 2; `hex`, `base64`, `base32` 3; `random`, `log` 4; `uuid` 5; `ulid` 6 | "Strictly lower" cannot hold inside one layer: `Secret::eq_ct` calls `ct::eq`, and the two `From` impls between `Uuid` and `Ulid` live in `ulid`. |
| 45 | The file list of proposal 2.1 is fixed | One file added: `src/util/codec.rs`, the shared frame of the three codecs | Ruling 3. |
| 46 | `SystemTime` only in `util/clock.rs` and `log/` | Also in `util/civil.rs`; and the word `now`, `UNIX_EPOCH` and `elapsed` have rules of their own | `rfc3339_millis(time: SystemTime)` lives in that file. The extra rules keep "only the clock reads the time". |
| 47 | `net` nowhere | `std::net::AddrParseError` in `error/convert.rs`, and only that | Section 3.1 lists the conversion. |
| 48 | `stderr`, `stdout` only in the two sink files | The four calls `TextSink::stderr()` and relatives are let through in `log/global.rs` | `log::init` must name them. |
| 49 | Lint allowances: target an empty list | Two entries: `clippy::should_implement_trait` on `UuidV7Generator::next` and `UlidGenerator::next` | The name `next` is fixed by section 3; the lint wants an `Iterator`, which these are not. |
| 50 | The check script of proposal 8.6 | More rules, from the fifteen ways around it that the review found: the manifest read against a list; no `.rs` file outside `src/`, `tests/`, `tools/`; `#[path]`; a reader of string literals; `option_env`, `stdin`, the file-system words, the hasher words, `park` and its relatives, `handle_alloc_error`; no attribute built by a macro; only five `#[cfg]` conditions; `src/lib.rs` holds declarations only; clippy for the three other targets | Review findings C1 to C15. The rules are listed in `foundation-notes.md`, section 2. |
| 51 | "No module outside `log` names `crate::log`" | The same, and `src/lib.rs` is checked too | Finding C15. |
| 52 | Not done | A word list for panicking std calls that clippy does not see (`remove`, `truncate`, `split_at`, `swap`, `step_by`, `pow` and others) | A suggestion of the review, not a finding. It needs reviewed exemptions in the files of several packages. The library uses three calls of this family, each behind a check a reviewer read. |

## 7. Catalogue items whose rule changed

The catalogue (proposal section 7) is not edited. The tests keep their `// ID` comments and follow the new rule.

| Item | Old rule | New rule | Row |
|---|---|---|---|
| H4, H5, H8, H16 | A text of odd length is `odd_length`, also with a bad character in it | `invalid_char` with its position when a character is bad; `odd_length` only when every character is a digit of the preset | 9 |
| H11, B17, C15 | not stated: a bad text and a short buffer | the error of the text; the buffer is zero | 10 |
| B4, B10 | `"!"`, `"Zm9v!"`, `"Zm9v\n"`, `" Zm9v"`, `"Zm 9v"` were `invalid_length` in the first code | `invalid_char` with the position (B10 said so; the code now agrees) | 9 |
| B6 | "`invalid_padding` or `invalid_length` by the order rule" | The codes of the eight texts are as before; the test says why | 9 |
| B7 | a misplaced `=` is `invalid_char` | The same, and now also when the length is bad | 11 |
| C2, C3, C11 | Lengths mod 8 of 1, 3, 6 are `invalid_length` before every other check | `invalid_char` when a character is bad; the order is character, length, padding, bits | 9 |
| C8, C10 | `"CSQP-YRK1"`, `"U"`, `"CR="` with a Crockford preset were `invalid_length` | `invalid_char` at 4, at 0, at 2 | 9, 11 |
| R1 | `fill(&mut [])` is `Ok` on every platform and the source is not touched | The source is opened and checked for every length | 14 |
| R23 | A cached handle that fails its check is dropped and reopened | Abandoned, not closed; reopened as before | 19 |
| R25 | The seeding gate runs once | Once; one run is two opens of `/dev/random` | 21 |
| E9, E10, E11 | No limit on how many causes are kept | At most 1 024; the walk of 32 is unchanged | 42 |
| E12, E13 | The report line never quotes its text; keys as given | Quoted when it could be mistaken; keys cleaned; `(N causes dropped)` may end the line | 39 |
| E13, E17, E19 | A converted std error prints its text twice | Once; the text is taken through a writer that cannot panic and stops at 8 192 bytes | 40, 41 |
| G8, G21 | An error of xbase in a line is escaped twice | Once; JSON reads back the stored message | 28 |
| G19 | `f32` is written as an `f64` | `Value::F32`, in its own shortest form | 3 |
| G23, G31, G34 | A cap counts bytes before escaping | After escaping | 25 |
| G27 | Separators in a key read as `_` | Taken out | 27 |
| G33 | The first field that does not fit takes every later field with it | Only that field is left out | 26 |
| G36 | `write_all` completes the line | A loop with a cap on interrupted writes | 30 |

Details left open by the catalogue and decided by the tests: E3, E5, E10 (rows 15 to 17). E12 names "a lone `"`" as input; it is not escaped in error text (row 37), and the required result of E12 speaks of control and direction characters only. S7 asks to read a wiped buffer back "through `resize`", which writes zeros itself; a unit test in `src/secret.rs` reads the whole buffer before anything is written again. G45 to G48 (the civil date) are unit tests in `src/util/civil.rs`, because that module is not public.

## 8. Catalogue items added

Found while the library was built or reviewed. Each has a test that names it. None is in the proposal; the check script counts only the 231 items that are.

| Item | Rule | Test |
|---|---|---|
| E25 | A std error whose `Display` returns an error converts without a panic: what was written, then `<display failed>`. The text is cut at 8 192 bytes with `…<cut>`. | `tests/error.rs` |
| E26 | The report of an error whose cause's `Display` returns an error does not fail; the causes after it are printed. | `tests/error.rs` |
| E27 | A chain built by 1 000 000 wraps: drop, clone, `Display`, report, `chain`, `root_cause`, `find_source` on a small stack. At most 1 024 causes are kept. | `tests/error.rs`, `src/error/mod.rs` |
| E28 | The report cannot be forged: a text with `[`, `]`, `=` or a leading `"` is quoted; attribute keys are cleaned. | `tests/error.rs` |
| E29 | A converted std error prints its text once; a cause set by hand is always printed. | `tests/error.rs` |
| E30 | Empty context frames are printed as they are. | `tests/error.rs` |
| E31 | The sweep of scalar values through `Display`, `Debug`, the report and `echo`. | `tests/log_sweep.rs` |
| G56 | A constant, a static or a unit struct of the caller with a name the macros could use does not change what a macro does. | `tests/log_macros.rs` |
| G57 | A raw field name gives the plain key: `r#type` is `type`. | `tests/log_macros.rs` |
| G58 | While a scope is alive, the macros still do not evaluate what the logger of the thread would not write; a thread with no logger evaluates nothing. | `tests/log_global.rs`, `tests/log_macros.rs` |
| G59 | A sink whose `Drop` fails does not reach the caller. | `tests/log_core.rs` |
| G60 | A scope guard that is leaked (`mem::forget`) does no harm, also when its thread ends. | `tests/log_core.rs` |
| G61 | A sink may call every function of the log module from inside `write`. | `tests/log_global.rs` |
| G62 | The level of the program is the level of its logger. | `tests/log_global.rs` |
| G63 | An error returned by a sink, a panic payload, and a sink itself, each with a `Drop` that panics: nothing gets out of any log path; `sink_panics` counts each once. | `tests/log_global.rs`, `src/log/guard.rs` |
| G64 | A writer that always answers "interrupted": the call returns after 1 024 tries, counted as a write error. | `tests/log_caps.rs` |
| G65 | Caps count escaped bytes; a field that does not fit is left out alone; with the default cap the first 20 fields always fit. | `tests/log_caps.rs`, `src/log/line.rs` |
| G66 | `0.1f32` prints as `0.1` in both sinks. | `tests/log_text.rs`, `tests/log_json.rs` |
| G67 | `Field::new("k", display(&x).into_value())` compiles in one expression. | `tests/log_text.rs`, `tests/log_json.rs` |
| G68 | The macros compile in a module with its own `str`, `String`, `Option`, `Result`, primitive names, `format_args!`, `core`, `std`. | `tests/log_macros.rs` |
| G69 | `privateKey`, `apiKey`, `sessionId` are hidden; the list of keys the default words do not hide is pinned. | `tests/log_redact.rs` |
| G70 | An error of xbase in a line is escaped once; JSON reads back the stored message. | `tests/log_text.rs`, `tests/log_json.rs` |
| G71 | The sweep of scalar values through every place of a text line and a JSON line. | `tests/log_sweep.rs` |
| U39 | A multi-byte character that covers a hyphen place: the hyphen rule decides (`invalid_format`). | `tests/uuid.rs` |
| U40 | The exact answers of `parse_lenient` for the combinations U24 does not name (braces around 32 digits, a wrong prefix, and others). | `tests/uuid.rs` |
| U41 | `Display` with a precision cuts like a `str`. | `tests/uuid.rs` |
| U42 | No error of the UUID module holds input. | `tests/uuid.rs` |
| U43 | A failed call (also a clock error) leaves the generator as it was, before the first UUID and after it. | `tests/uuid_v7.rs` |
| U44 | After a counter overflow the stored time is ahead of the clock; a clock at or below it counts up, only a clock above it starts a new millisecond. | `tests/uuid_v7.rs` |
| U45 | Across threads, a call that began after another call had returned gives the larger UUID. | `tests/uuid_v7.rs` |
| L23 | `Ulid::from_parts` with both parts too large: the time is checked first. | `tests/ulid.rs` |
| L24 | A random value of 2^80 or more given to the generator is refused also when it would not be used, before the "full" check, and leaves the state alone. | `tests/ulid.rs` |
| L25 | `Display` of a ULID honours width, fill and precision. | `tests/ulid.rs` |

Two gaps the foundation package named and that stay as they are: no item says what happens to `bad_code` when 16 attributes are then added (it takes one of the 16 places); and `Context` on a `Result` whose error already has 32 frames behaves as E5 (the same code path, no test of its own).

## 9. Caps

The table of plan 5.4 holds. Added to it, each a named constant in `src/limits.rs`:

| Cap | Value | Row |
|---|---|---|
| Causes kept below one error | 1 024 (cut down to 512 when passed) | 42 |
| Text taken from a foreign error | 8 192 bytes | 41 |
| Interrupted writes of one log line retried in a row | 1 024 | 30 |
| Random stack buffer of one call | 256 bytes | proposal 5.1, point 6 |

Not in `src/limits.rs`, but derived from its constants in `src/log/line.rs`: the target cap (row 34) and the 64 bytes kept free at the end of a line (row 26).

Every cap of the plan and every constant of `src/limits.rs` is used by the code that enforces it; none was found unused when the last lint allowances were removed.

## 10. Documents and tests

| # | Plan | Now | Why |
|---|---|---|---|
| 53 | `tests/util_civil.rs` | Not created; the civil-date tests are unit tests in `src/util/civil.rs` | The module is not public. |
| 54 | The test files of proposal 10.3 | Two more: `tests/common_check.rs` (tests of the shared helpers) and `tests/log_sweep.rs` (every character of the escape set through every place of a line) | The helpers are used by every package and need tests of their own; the review asked for the sweep. |
| 55 | "A list test that fails when a public function has no entry" (8.4, property 12) | `tests/api_surface.rs` holds the list `ENTRY_POINTS` and one compile-time use of every public item; `tests/never_panic.rs` reads that list and fails when a name has no row. A count of the declarations in `src/` fails when something public is added without the list. | No tool can list the public items of a crate without a dependency or an unstable compiler flag. The list was compared by hand with rustdoc's JSON output. |
| 56 | "A `compile_fail` doc test or a negative-impl trick" for what `Secret` must not implement | The trick, in `tests/send_sync.rs` (`assert_not_impl!`) | It needs no change to library files and checks many traits. |
| 57 | Every public item has its own doc example | The 42 code constants share one example on `codes` | One example per constant would say nothing new. |
| 58 | Unused helpers of the foundation | Removed: `util::stub`, `util::alphabet::select`, `util::escape::write_json_escaped`, `util::escape::escaped` and its type | Nothing called them once every package had landed; the compiler reported each as dead code. |
| 59 | The property tests run 10 000 cases each | The four sweeps over all 65 536 two-byte texts for every option set, and the largest round trips, are `#[ignore]` and run by hand | About a minute each in a debug build. The default run has every one-byte text and about 40 kinds of two-byte text for every option set. |
| 60 | A before-1970 and clock-limit test through real generation paths | Not in this package | The ID fix round owns the seam it needs. |

## 11. The ID fix round

The fixes for the wave 2 review ([`../review/wave2-ids.md`](../review/wave2-ids.md)) were made in parallel with this file, by another package. Its own record, in the same directory, is the reference. In short, as far as it differs from the plan:

| # | Plan | After the fix | Why |
|---|---|---|---|
| 61 | Threat T9: "fork children differ in the random bits" | True for UUID v7 only. Both generator states now note the ID of the running program. In a child, the monotonic ULID starts again from the clock and fresh random bits; UUID v7 takes the step of a full counter. `next_from_parts` makes no check. | Finding C1 (critical): parent and child gave the same monotonic ULID. |
| 62 | `process` nowhere in library code | One line, `std::process::id()`, in `src/uuid/v7.rs` | The check of row 61 needs it. |
| 63 | `xbase.uuid.invalid_length` has no attribute | It has `length`, as the ULID error has; the wording of the two modules is the same | Finding C2. |
| 64 | The docs of `token` said the call does not stop the program for any length | They say which error comes when, and that xbase cannot speak for a kernel that hands out more memory than it has | Finding C5. |
| 65 | Catalogue | More added items (U46 and up, L26 and up) and changed rules for U19, U22 to U24, U26, L7, L13, L14, L16 | See that record. |
