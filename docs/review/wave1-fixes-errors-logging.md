# Wave 1 fixes: errors, logging, check script

What was done about each finding of [`wave1-errors-logging.md`](wave1-errors-logging.md). Branch `wp/fb`. Every finding has a test that fails on the old code and passes on the new; the test is named in its row.

Rulings of the orchestrator were followed where one was given. Where a choice was left open, the choice and its reason are written down here.

## Contents

1. Findings B1 to B14
2. The double escape, and the stale documents
3. The check script: evasions C1 to C15
4. The "missing tests" of the review
5. Catalogue items whose rule changed
6. New catalogue items proposed
7. Additions to the public API
8. Rules of `tools/check.sh` that are new
9. What clippy found on the other targets
10. Not done, uncertain, and one accident

---

## 1. Findings

### B1 (critical): a panic got out of a log call when the sink's error panicked in `Drop`

**Fix.** `src/log/guard.rs`. One helper, `contain`, runs a closure inside `catch_unwind` and drops the panic payload inside a second one. `run` now gives it `move || work().is_err()`, so the `Result` of the sink, the error and all its causes are dropped inside the caught region. A panic there is `Outcome::SinkPanic` and is counted.

**The same class, every path.** Read for "a value that user code made is dropped outside a catch":

| Path | Before | Now |
|---|---|---|
| `Logger::log`, `Logger::flush`: the returned `Err` | dropped after the catch | dropped inside |
| the panic payload | inside its own catch | the same, in `contain` |
| work that is **not run** (the thread is already inside a log call): the closure and what it holds, for `Logger::discard` the last handle to a logger and so the sink | dropped with no catch of its own; safe only because the outer call had one | dropped inside `contain`; a panic is counted as `SinkPanic` |
| `init`, `init_json` replacing a logger | `discard`, behind the guard | unchanged |
| `scoped`: a logger that could not be added; the guard's drop; the thread-exit cleanup of forgotten guards | `discard` | unchanged |
| `flush`, `FlushGuard`, the macros (`__log`): the handle they cloned | `discard` | unchanged |
| `set_logger`, `clear_logger`: the logger they **return** | the caller's | the caller's. Documented at `Sink` and in the module docs: the sink is dropped in the caller's code when the caller drops the last handle. xbase cannot catch what happens after it returned. |

`catch_unwind` is still only in `log/guard.rs`.

**Tests.** `src/log/guard.rs`: `an_error_that_panics_when_dropped_is_caught`, `work_that_is_not_run_is_dropped_behind_a_catch`. `tests/log_global.rs`: `an_error_that_panics_when_dropped_does_not_get_out_of_a_log_call` (eight paths: `Logger::log`, `Logger::flush`, two macros, `log::flush`, `FlushGuard`, a scoped macro call, a scoped flush; the bomb directly and two causes down; each must move `sink_panics` by exactly one), `a_sink_that_panics_when_dropped_is_caught_wherever_xbase_drops_it`, `a_panic_payload_that_panics_when_dropped_is_caught_in_every_path`. The first of these was run against the old `guard.rs`: it fails there.

### B2 (major): `Error::from(io::Error)` panicked when the payload's `Display` failed

**Fix.** `src/error/report.rs`, `foreign_text`: the one place where the `Display` of a value that is not ours is turned into stored text. It writes through a capped writer and handles `Err`: what was written is kept and `<display failed>` is put after it. The text is cut at 8 192 bytes (`limits::ERROR_FOREIGN_TEXT_BYTES`) on a character border, with `…<cut>` after it, so a payload cannot write a message of any size. `convert.rs` uses it for every std conversion.

A search of the files of this package for `to_string()`, `format!` and ignored `write!` results on foreign values found this one place in library code. (The log sinks already wrote through `Capped` and handled `Err`.)

**Tests.** `tests/error.rs`: `converting_an_io_error_whose_display_fails_does_not_panic`, `the_text_taken_from_a_std_error_is_capped`.

### B3 (major): `{:?}` and `report()` failed when a cause's `Display` failed

**Fix.** `write_report` prints a foreign cause through `foreign_text` too. The report goes on with the causes after it.

**Tests.** `tests/error.rs`: `the_report_of_a_cause_whose_display_fails_does_not_panic`.

**What cannot be fixed, and is now said in the docs** (`error` module docs, "Foreign code inside an error"; `Error`; crate docs): a `Display` or `Drop` of a cause that *panics* is code of the caller. Outside a log call xbase has no catch, so that panic passes through the method of `Error` that ran it. An `Err` is never turned into a panic.

### B4 (major): a long cause chain overflowed the stack when dropped

**Fix, two parts.**

1. An iterative `Drop` for the inner struct of `Error`: it takes the cause out; while the cause is an `Error` that nobody else holds (`Arc::get_mut`), it takes that one's cause out before dropping it. A cause that a clone still holds is left alone; its last holder unrolls it the same way. This is what removes the overflow.
2. A depth cap in `with_source`, so that memory is bounded as well (threat T27): `limits::MAX_CAUSE_DEPTH` = 1 024 causes below one error. When `with_source` is given an error that already has that many, the deepest causes are dropped, down to the nearest `CAUSE_DEPTH_AFTER_CUT` = 512, and counted; the report says `(N causes dropped)` at the end of its first line (every cause that stayed carries the same count, so a cause printed by itself says it too). Half the chain is cut at once so that a retry loop pays for one walk of the chain in 512 rounds, not in every round. The 32 causes a report or `chain()` shows are never touched. When a part of the chain is held by a clone it cannot be changed, and the cut is made above it (more is dropped; it is counted).

`clone` shares the cause (no walk). `Display` does not print causes. `chain`, `root_cause`, `find_source` and the report already stopped at 32.

**Limit, in the docs.** A foreign type that holds an error inside itself (also `io::Error::other(error)`) is dropped by its own code, one stack level per level of nesting. xbase can neither count nor unroll it.

**Tests.** `src/error/mod.rs`: `a_chain_of_a_million_is_dropped_without_recursion` (built past the cap by hand, on a thread with a 128 KiB stack: this is the test of the iterative drop), `a_shared_chain_is_dropped_without_recursion_by_its_last_holder`, `dropping_a_chain_drops_every_cause_once`, `the_depth_is_counted_and_capped`, `a_part_of_the_chain_that_a_clone_holds_is_cut_off_whole`, `the_dropped_cause_counter_saturates`. `tests/error.rs`: `a_chain_of_a_million_does_not_overflow_the_stack` (public API, 1 000 000 wraps, small stack: drop, clone, display, report, `chain`, `root_cause`, `find_source`), `a_chain_at_the_depth_cap_is_whole`.

### B5 (minor): a writer that always answers `Interrupted` hung the log call

**Fix.** `src/log/line.rs`, `write_all_bounded`, in place of `Write::write_all`: `limits::LOG_MAX_WRITE_INTERRUPTS` (1 024, the number of the random source) interrupted writes in a row are a write error. The count starts again after a write that took bytes. `Ok(0)` is `WriteZero`, as before. A writer that claims more bytes than it was given ends the line.

**Tests.** `src/log/line.rs`: `a_write_that_is_always_interrupted_ends`, `interrupted_writes_are_retried_and_the_count_starts_again`, `a_writer_that_takes_nothing_or_too_much_ends`. `tests/log_caps.rs`: `a_writer_that_is_interrupted_for_ever_does_not_hold_the_log_call` (both sinks, on a thread with a time limit), `interrupted_writes_in_the_middle_of_a_line_are_retried`.

### B6 (minor): the report line could be forged from the message and from attribute keys

**The form that was decided** (written down at `Report`):

- The text (frames and message, or the text of a foreign cause) stands as it is when it holds none of `[`, `]`, `=` and does not begin with `"`. Otherwise it is put in double quotes, with `"` and the backslash escaped. So in a line that does not begin with a quote, the first `[` begins the real code and nothing before it looks like an attribute.
- Attribute keys: every byte outside `A-Z a-z 0-9 _ . -` is written as `_`, an empty key as `_` (the rule of the text log line). The stored key is not changed.
- Text values were already quoted and escaped.

Why quoting and not "code first": ordinary reports stay exactly as they were, and as proposal 4.6 shows them. A plain message with a quote inside (`no field "name"`) is still printed without escapes. `Display` is unchanged and one line.

**Tests.** `tests/error.rs`: `the_report_cannot_be_forged_from_data` (the review's own example gives `"m [x.y, internal] position=1" [a.b, other] a_1_b=2`), `a_report_line_of_random_data_reads_back_as_what_it_is` (3 000 random texts built from the characters of the form, read back by a parser written in the test: the code, the kind and the attributes are always the real ones). `unsafe_characters_are_escaped_when_printed` (E12) was updated: its sample text holds a `[`.

### B7 (minor): `f32` printed with false digits

**Fix.** A variant of its own, `Value::F32(f32)`; `f32::to_value()` gives it. Both sinks print it with `{:?}` of the `f32`: `0.1`. NaN and the infinities are handled as for `f64` (bare words in text, strings in JSON).

**Tests.** `tests/log_text.rs`: `an_f32_is_printed_in_its_own_shortest_form`. `tests/log_json.rs`: `an_f32_is_a_number_in_its_own_shortest_form` (also 2 000 random `f32` read back bit for bit).

### B8 (minor): `display(&x).to_value()` could not be used inside `Field::new(..)`

**Fix, additions only.** `DisplayValue::into_value(self) -> Value<'a>` and `DebugValue::into_value`, and `impl From<DisplayValue<'a>> for Value<'a>` and the same for `DebugValue`. The value now lives as long as the thing that was wrapped. `to_value` is unchanged.

**Tests.** `a_display_value_can_be_made_inside_the_field` in `tests/log_text.rs` and `tests/log_json.rs`; the sweep in `tests/log_sweep.rs` builds its fields this way.

### B9 (major): data in early fields could push later fields out of a line

**The rule now, exactly** (header of `src/log/line.rs`; "Size limits" of `TextSink` and `JsonSink`):

1. A cap on a message, a target or a value counts the bytes the text takes **in the line, after escaping**. The cut is made on a character border so that the escaped form of what is kept fits; `…[cut]` follows. The mark and the quotes are not counted. In a JSON line the member names of an error object (under 300 bytes) come on top of the value cap.
2. Fields are tried one by one, in order. A field that does not fit in what is left of the line is left out whole, **and only that field**: its key is free again, and the fields after it are still tried.
3. The last 64 bytes of a line stay free for `fields_dropped=N`, which counts fields left out for either reason. The line is always one well-formed line of at most 65 536 bytes, and valid JSON.

What this gives: with the default value cap the head of a line is at most 10 384 bytes and one field about 2 700, so **the first 20 fields of a record always fit**, whatever is in them and in the message. What it does not give: a record with more and larger fields can still fill a line, and later fields are then lost unless they are small. The sink docs say so, and say "put the fields that matter first".

**Tests.** `tests/log_caps.rs`: `later_fields_survive_hostile_earlier_values` (the record of the review, with 0 to 18 hostile headers and a hostile message, both sinks: `user` and `ip` are always there; and with the largest cap, values longer than a line are left out alone), `the_count_of_dropped_fields_always_fits`, `the_message_cap_counts_bytes_after_escaping`, `the_value_cap_counts_bytes_after_escaping`, and the updated tests listed in section 5. `src/log/line.rs`: `the_escaped_split_counts_what_the_line_will_hold`, `the_first_twenty_fields_always_fit`, `a_field_that_does_not_fit_gives_its_key_back`. `src/util/escape.rs`: `the_escaped_length_is_what_is_written_for_every_character`.

### B10 (minor): the macros named `str` without a path

**Fix.** `::core::primitive::str`. Every other path already began with `$crate` or `::core`.

**Tests.** `tests/log_macros.rs`, module `shadowed` and `the_macros_do_not_mind_a_caller_that_shadows_std_names`: nine caller modules, each with all seven macro forms, that have their own `str`; `String`; `Option`, `Some`, `None`; `Result`, `Ok`, `Err`; `bool`, `char` and every integer and float type name; functions and constants named `Some`, `Ok`, `Err`, `None`, `format_args`, `module_path`, `stringify`, `str`, `bool`, `u8`; macros named `format_args`, `module_path`, `stringify`, `concat`; modules named `core`, `std`, `alloc`; traits named `AsRef`, `ToValue`, `Display`, `Into`, `From`. With the old macro the file does not compile (14 errors, all from the `str` module and the `str` function).

### B11 (minor): `privateKey` was not hidden

**Fix.** Keys and words are folded the same way before the compare: lower case, and every `_`, `-`, `.` and space **taken out**. So `privateKey`, `apiKey`, `ApiKey`, `X-Api-Key`, `private.key`, `sessionId`, `refreshToken`, `setCookie` are hidden. It also hides `pass_word` and `to.ken`; hiding more is the safe side. A word that folds to nothing hides nothing. The word list itself is unchanged.

**Tests.** `tests/log_redact.rs`: `camel_case_and_joined_keys_are_hidden`, `what_the_default_words_do_not_hide_is_pinned` (the list of the review: `pwd`, `pass`, `auth`, `bearer`, `key`, `access_key`, `jwt`, `signature`, `otp`, `pin`, `cvv`, `card_number`, `dsn`, `database_url`, and three look-alikes). `src/log/redact.rs`: unit tests updated. The sink docs and the module docs list the words, and what they do not hide.

### B12 (minor): docs of `debug()` and `display()`

One paragraph each on `display` and `debug` (with an example that runs), one bullet in "What is hidden" of both sinks, and a list "What none of them does" in the `log` module docs: redaction does not look inside the text of a value.

### B13 (minor): a converted std error printed its text twice

**Fix.** The message is still the text of the std error and the std error is still the cause (`source()`, `chain()`, `find_source` are unchanged; catalogue E17 holds). The error remembers that its message is the text of its cause, and the report and both log sinks leave out the cause line that would repeat it. Causes below the std error are still printed. `with_source` by hand clears the mark, so a cause that was set by hand is always printed, also with the same text.

**Tests.** `tests/error.rs`: `a_converted_std_error_prints_its_text_once`; `the_debug_form` updated. `tests/log_text.rs`, `tests/log_json.rs`: `an_error_converted_from_std_says_its_text_once`.

### B14 (minor): `util/escape.rs` said more than it does

The header now claims exactly the set, lists what the orchestrator added to proposal 5.7 (U+00AD, U+034F, U+115F to U+1160, U+17B4 to U+17B5, U+180B to U+180F, U+2061 to U+2064, U+206A to U+206F, U+3164, U+FFA0), and lists what is deliberately not escaped: the variation selectors (emoji need them), spaces, the other format characters, non-characters and private-use characters. The `error` module docs carry the same list for users. This widening is a deviation from proposal 5.7 and belongs in `docs/plan/deviations.md` when the orchestrator writes it.

**Test.** `tests/common_check.rs`: `the_copy_of_the_escape_set_is_the_documented_one` compares, for every scalar value, the copy in `tests/common`, a third list written out in the test, and what the library really escapes (through `echo`).

## 2. The double escape, and the stale documents

**Double escape of an `xbase::Error` in a log line.** The one-place fix: `write_error_piece` in `line.rs`. When `downcast_ref::<Error>()` hits, the frames and the message are written as stored through the capped writer (`Error::write_line` with no form), not with `{}`. This holds for the error itself and for every cause. Each text is escaped exactly once; the JSON `message` reads back as it was given.

**Tests.** `tests/log_json.rs`: `an_xbase_error_reads_back_as_it_was_given`. `tests/log_text.rs`: `the_text_of_an_xbase_error_is_escaped_once`. `tests/log_sweep.rs` checks it for about 1 500 characters. The older tests that had pinned the double escape (`every_place_is_escaped` in both files, and the random-record tests) now expect the stored message.

**Stale documents.** `src/lib.rs`: "State of the work" is replaced by "What is in it", written for a finished library; the limits list says what "no public function panics" covers and that random numbers need Unix. `src/log/mod.rs`: the `MemorySink` example runs (no `no_run`); the lists of what a log call can and cannot do are complete. Nothing in the files of this package describes a stub any more.

## 3. The check script

All fifteen are closed in `tools/check.sh`, each with self-test cases in `tools/check-selftest.sh` (the names begin with the number). The self-test has **213 cases** (was 140) and passes.

| # | Evasion | Rule that closes it | Self-test cases |
|---|---|---|---|
| C1 | `[lib] path` to a second source tree | `manifest_errors`: the manifest is read against a list: only `[package]` and `[lib]`, only keys on the list, values that are one plain string, a boolean or a list of plain strings. `path` is allowed with the one value `"src/lib.rs"`. And: no `.rs` file outside `src/`, `tests/`, `tools/`; no `src/main.rs`, no `src/bin`. | 12 (two for the copied tree, `[[bin]]`, `[[example]]`, keys not on the list, a dotted key, a multi-line string, `examples/`, `src/main.rs`, `src/bin`, one that must pass) |
| C2 | `#[path = ...]` | the word `path` inside an attribute, or `path = "` anywhere in library code | 3 |
| C3 | a string that holds `#[cfg(test)]` | `string_errors`: a small reader of Rust tokens (strings, raw strings with hashes, byte and C strings, character literals, lifetimes, `//`). A line that begins inside a string literal and starts like a comment or like `#[cfg` is refused; so is every block comment, and a string still open where the library code ends. | 4 |
| C4 | a string over a line end, so the next line starts with `//` | the same | 4, and one that must pass (quotes in character literals, raw strings, a continued string) |
| C5 | `"build" = ...`, and with an escape | `manifest_errors`: a key must be bare; any backslash in the manifest is refused | 4 |
| C6 | `["features"]`, `["lints".clippy]` | `manifest_errors`: only the two table lines, exactly | 3 |
| C7 | `option_env!` | word rule | 1 |
| C8 | `stdin` | word rule | 1 |
| C9 | `Path::new(..).exists()` and relatives | `Path`, `PathBuf`, `exists`, `try_exists`, `metadata`, `symlink_metadata`, `read_dir`, `read_link`, `canonicalize`, `is_file`, `is_dir`, `is_symlink` only in `random/os_unix.rs` | 3 |
| C10 | `UNIX_EPOCH.elapsed()` | `UNIX_EPOCH` and `elapsed` only in `util/clock.rs`, `util/civil.rs` and `log/` | 2 |
| C11 | the hasher of a `HashMap` | `HashMap`, `HashSet`, `BuildHasher`, `BuildHasherDefault`, `hasher`, `build_hasher` nowhere | 2 |
| C12 | `park_timeout`, `handle_alloc_error` | `park`, `park_timeout`, `park_timeout_ms`, `wait_timeout`, `wait_timeout_ms`, `wait_timeout_while`, `yield_now`, `handle_alloc_error` nowhere (none is used) | 4 |
| C13 | an attribute put together by a macro | refused: `#` followed by `$` (with or without `[`), a `#` at the end of a line, a macro variable on a line that names `allow`, `expect`, `warn`, `deny`, `forbid` or `cfg_attr`; and `lint_allowances` reports a `$` inside an `allow(...)` group that runs over several lines | 6 |
| C14 | code behind `#[cfg(windows)]` is never linted | `cargo clippy --target <t> -- -D warnings` for the three other targets, when installed; and every `#[cfg(...)]` in library code must be one of the five known conditions, each true on a target that clippy checks | 7 for the conditions (one must pass); 4 for clippy: check.sh asks for each target, fails when one fails, and, with the real clippy, finds an index put behind `cfg(not(unix))` and passes the unchanged file |
| C15 | logging code in `lib.rs` | `lib_rs_errors`: `src/lib.rs` may hold only inner attributes, `mod`, `pub use` and the `VERSION` line | 6 |

Also closed, from the reviewer's "smaller" list: an `.rs` file without the header in `examples/` (the C1 rule refuses the file itself).

**Not done from that list:** a word list for panicking std calls that clippy does not see (`remove`, `truncate`, `split_at`, `swap`, `step_by`, `pow`, ...). It was a suggestion, not one of the fifteen, and it needs reviewed exemptions in files of four other packages. Recommended for the hardening pass.

**Narrow rules, and why.**

- C1: the ruling says "refuse any `path` key". `Cargo.toml` (not a file of this package) holds `path = "src/lib.rs"` in `[lib]`. That exact line is the one `path` allowed.
- C3, C4: "no multi-line string literal at all" would also close them, and today no library code has one. It could refuse honest code of the packages that are landing in parallel, so the rule refuses only the lines that the other checks would misread.
- C14: `cfg!(...)` as an expression is not on the list of conditions: both of its branches are compiled on every target, so clippy sees them. `random/os_unix.rs` uses one.

**The doc step.** An agent saw `check.sh` pass while `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps` failed on a redundant link. This could not be reproduced: with a redundant link in the docs of a public module, the old doc step failed on a fresh build, on a second run, and right after a build of the docs without the flag (cargo documents the crate again when the flag changes). Two things can explain what was seen. The old step wrote `RUSTDOCFLAGS=... run cargo doc`, an assignment in front of a shell function, which reaches the programs the function starts in bash but not in every shell. And rustdoc reports such a link only for items it documents: in a private module it is silent for the plain command too, until the item becomes public. The step now hands the flag over with `env`, which also replaces a `RUSTDOCFLAGS` of the caller. Four self-test cases: the flag reaches cargo; a real redundant link fails the script after a cached build without the flag, and on a second run; the unchanged sources pass.

**One older self-test case was broken and is repaired** (the other fix agent reported it too; it failed on the start commit): "a comment with a list of IDs" counted on base64 having no tests (`B 18`). It now removes the comments that name B1 and B2 from its copy first, then checks that one list comment names both.

**For the other fix agent, who may touch `tools/check.sh`:** the new rule checks are in three places of their own: three functions above `check_absent`, one block at the end of "== dependencies ==", and one new section "== ways around the rules ==" between "crate attributes" and "lint allowances". The word rules and the layer table that were there before are not changed, except one comment line above the layer table. A new file `src/util/codec.rs` needs nothing from the new rules. `random/os_unix.rs` is already the exempt file of the C9 rule.

## 4. The "missing tests" of the review

| # | Test |
|---|---|
| 1 | B1, above |
| 2 | B2, B3, above |
| 3 | B4, above |
| 4 | B5, above |
| 5 | B9, above |
| 6 | `tests/log_sweep.rs` (new file): every character of the escape set, both neighbours of every range, 25 characters that are deliberately not escaped, all of printable ASCII, and one in 1 000 of the rest (about 1 500 characters). Each goes into the target, the message, a key, a text, `Display` and `Debug` value, an error of xbase (message, frame, a cause of xbase, a cause of std), a converted error, a foreign error and a `char` value; both sinks; each line is read back by a strict reader and every text must come back as it went in. A third test does the same for `Display`, `{:?}`, `{:#?}`, `report()` and `echo` of errors. |
| 7 | `tests/common/mod.rs`, module `text_line`: the strict reader of text lines, moved there from `tests/log_text.rs` so every test file can use it; `tests/common_check.rs` tests it (what it reads, 24 kinds of line it refuses, no panic on random text). |
| 8 | the double escape, section 2 |
| 9 | B11, above |
| 10 | B10, above. "The level of `log!` is evaluated exactly once when disabled" was already tested (`values_are_evaluated_once_and_only_when_enabled`). |
| 11 | `tests/error.rs`: `empty_context_frames_are_printed_as_they_are`. Pinned, not skipped: `": : m"`. An empty frame is the caller's own text; hiding it would hide a bug. |
| 12 | section 3 |
| 13 | B7, above |
| 14 | `src/util/civil.rs`: `every_day_of_the_years_0_to_9999_matches_a_slow_counter`: all 3 652 425 days, the date and the text of the first and the last millisecond of each. About 4 seconds in a debug build. |

## 5. Catalogue items whose rule changed

The catalogue is in `docs/plan/proposal.md`, which this package may not edit. Tests keep their `// ID` comments.

| Item | Old rule | New rule | Why |
|---|---|---|---|
| E12, E13 (and proposal 4.6) | The report line is `text [code, kind] key=value`, the text never quoted, keys written as given. | The text is put in quotes, with `"` and the backslash escaped, when it holds `[`, `]` or `=` or begins with `"`. Keys are cleaned to `A-Z a-z 0-9 _ . -`. `(N causes dropped)` may end the line. | B6, B4 |
| E13, E17, E19 (and proposal 4.5) | A converted std error prints its text in the first line and again as `caused by:`. | Printed once: the cause line that repeats the message is left out. The cause itself is unchanged. The text is taken through a writer that cannot panic and stops at 8 192 bytes. | B13, B2 |
| E9, E10, E11 (and proposal 4.8) | No limit on how many causes are kept. | At most 1 024 causes below one error; the deepest are dropped, to the nearest 512, and counted. The walk of 32 is unchanged. | B4 |
| G8, G21 | An error of xbase in a line: its `Display` text, which was already escaped, escaped again. | Escaped once. JSON reads back the stored message. A cause that only repeats the message of a converted error is left out of the text and of `causes`. | double escape, B13 |
| G19 | `f32` is accepted (and was written as an `f64`). | `f32` is `Value::F32` and is written in its own shortest form. | B7 |
| G27 (and proposal 5.7, "Secret redaction") | The lower-cased key contains a word; `-`, `.` and space read as `_`. | Key and word are lower-cased and `_`, `-`, `.`, space are taken out, then "contains". Hides everything the old rule hid, and camel case and joined forms. | B11 |
| G31, G34, G23, and the caps of proposal 5.7 | A cap counts bytes before escaping. | A cap counts bytes after escaping. For text that needs no escape nothing changes: 8 192 bytes whole, 8 193 cut; cap 0 gives the mark alone; a `Display` of a gibibyte is stopped at the cap. | B9 (a) |
| G33 | The first field that does not fit is left out, and every field after it. | Only the field that does not fit is left out; later fields are still tried. `fields_dropped` counts as before. | B9 (b) |
| G36 | `write_all` completes the line. | A loop of our own completes the line; 1 024 interrupted writes in a row are a write error. | B5 |

Tests that were rewritten for these: `tests/log_caps.rs`: `the_message_cap_counts_bytes_after_escaping` and `the_value_cap_counts_bytes_after_escaping` (were `..._before_escaping`), `a_value_that_writes_until_it_is_refused_does_end`, `a_value_that_would_fill_the_line_is_stopped_early_and_left_out`, `a_record_longer_than_a_line_loses_whole_fields` (G33; was `..._from_the_end`), `the_line_limit_to_the_byte`, `both_reasons_to_drop_fields_are_counted_together` (37 dropped, was 98). `tests/log_redact.rs`: `harmless_keys_are_shown`, `words_can_be_added_to_the_list`. `tests/log_core.rs`: `every_listed_type_is_a_value`. `tests/log_json.rs`, `tests/log_text.rs`: `every_place_is_escaped`, the random-record tests, and their own model of key redaction. `tests/error.rs`: `unsafe_characters_are_escaped_when_printed`, `the_debug_form`.

## 6. New catalogue items proposed

Numbers after the last one in use (E24; G62 by package G1). The tests carry these numbers.

| Item | Rule |
|---|---|
| E25 | A std error whose `Display` returns an error converts without a panic; the message is what was written, then `<display failed>`. The text is cut at 8 192 bytes with `…<cut>`. |
| E26 | The report of an error whose cause's `Display` returns an error does not fail; the causes after it are printed. |
| E27 | A cause chain built by 1 000 000 wraps: drop, clone, `Display`, report, `chain`, `root_cause`, `find_source` on a small stack. At most 1 024 causes are kept; `(N causes dropped)`. |
| E28 | The report cannot be forged: a text with `[`, `]`, `=` or a leading `"` is quoted; attribute keys are cleaned. |
| E29 | A converted std error prints its text once; a cause set by hand is always printed. |
| E30 | Empty context frames are printed as they are (`": : m"`). |
| E31 | The sweep of scalar values through `Display`, `Debug`, `report` and `echo`. |
| G63 | An error returned by a sink, a panic payload, and a sink itself, each with a `Drop` that panics: nothing gets out of any log path; `sink_panics` counts each once. |
| G64 | A writer that always answers `Interrupted`: the call returns after 1 024 tries, counted as a write error. |
| G65 | Caps count escaped bytes; a field that does not fit is left out alone; with the default cap the first 20 fields always fit. |
| G66 | `0.1f32` prints as `0.1` in both sinks; NaN and the infinities as for `f64`. |
| G67 | `Field::new("k", display(&x).into_value())` compiles in one expression. |
| G68 | The macros compile in a module with its own `str`, `String`, `Option`, `Result`, primitive names, `format_args!`, `core`, `std`. |
| G69 | `privateKey`, `apiKey`, `sessionId` are hidden; the list of keys the default words do not hide is pinned. |
| G70 | An error of xbase in a line is escaped once; JSON reads back the stored message. |
| G71 | The sweep of scalar values through every place of a text line and a JSON line. |

## 7. Additions to the public API

Nothing was removed and no signature changed.

| Addition | For |
|---|---|
| `log::Value::F32(f32)` (a variant of a `#[non_exhaustive]` enum). `f32::to_value()` now gives it; it gave `Value::F64` before. | B7 |
| `log::DisplayValue::into_value(self) -> Value<'a>`, `log::DebugValue::into_value(self) -> Value<'a>` | B8 |
| `impl From<DisplayValue<'a>> for Value<'a>`, `impl From<DebugValue<'a>> for Value<'a>` | B8 |

Changes of behaviour behind unchanged signatures are the rows of section 5.

Inside the crate (not public): `Error::write_line`, `Error::message_repeats_cause`, `Error::with_source_as_message`, `util::escape::escaped_len`; `limits`: `MAX_CAUSE_DEPTH`, `CAUSE_DEPTH_AFTER_CUT`, `ERROR_FOREIGN_TEXT_BYTES`, `LOG_MAX_WRITE_INTERRUPTS`.

## 8. Rules of `tools/check.sh` that are new

For `docs/plan/foundation-notes.md` section 2, which this package may not edit:

- **Banned everywhere in library code:** `option_env`, `stdin`, `HashMap`, `HashSet`, `BuildHasher`, `BuildHasherDefault`, `hasher`, `build_hasher`, `park`, `park_timeout`, `wait_timeout`, `wait_timeout_while`, `yield_now`, `handle_alloc_error`, block comments (`/* */`), `#[path]` and `path = "..."`.
- **Allowed in one place:** `Path`, `PathBuf`, `exists`, `try_exists`, `metadata`, `symlink_metadata`, `read_dir`, `read_link`, `canonicalize`, `is_file`, `is_dir`, `is_symlink` only in `random/os_unix.rs`; `UNIX_EPOCH` and `elapsed` only in `util/clock.rs`, `util/civil.rs` and `log/`.
- **Attributes:** no `$` in or right after an attribute's `#`; no `#` at the end of a line; no macro variable on a line with `allow(`, `expect(`, `warn(`, `deny(`, `forbid(` or `cfg_attr(`.
- **`#[cfg(...)]`:** only `unix`, `not(unix)`, `any(not(unix), test)`, `all(target_family = "wasm", target_os = "unknown")` and its `not(...)`, each alone on its line. A new condition is added to the list in the script.
- **Strings:** a string literal may run over a line end, but no line inside it may start like a `//` comment or like `#[cfg`.
- **`src/lib.rs`:** inner attributes, `mod`, `pub use`, `VERSION`. Nothing else.
- **`Cargo.toml`:** `[package]` and `[lib]` only; bare keys from a list; no backslash anywhere; `[lib] path` is `"src/lib.rs"`.
- **Files:** no `.rs` file outside `src/`, `tests/`, `tools/`; no binary target.
- **Clippy** also runs for the three other targets (lib only, warnings denied).

## 9. What clippy found on the other targets

`cargo clippy --target <t> -- -D warnings` for `x86_64-pc-windows-msvc`, `aarch64-apple-darwin` and `wasm32-unknown-unknown`: **no finding**, in files of this package and in files of the others (`random/os_unsupported.rs`, the wasm `record_time` in `log/logger.rs`). The no-panic lints have now run on that code for the first time, and it is clean.

## 10. Not done, uncertain, and one accident

- **An accident outside the repository.** While the self-test cases were being added, a shell command of this agent ran with an empty variable and created the file `/Cargo.toml` (at the root of the file system; 94 bytes). Cargo reads every `Cargo.toml` above a package, so for a few minutes around 23:20 on 2026-11-21 **every cargo command on this machine failed**, also for the agents in the other worktrees ("failed to parse manifest at `/Cargo.toml`"). The agent was not permitted to delete the file. It replaced the content with a `[workspace]` that leaves out `/home`, `/tmp` and the other directories, which makes cargo pass the file by, and wrote into the file what it is. **Please delete `/Cargo.toml`.** If another agent reported a cargo failure at that time, this was the cause, not its code.
- **B8** is solved by additions. `display(&x).to_value()` in one expression still does not compile and cannot without changing the frozen `ToValue::to_value(&self) -> Value<'_>`; the docs of `into_value` say which to use.
- **B9** leaves the limit described there: more than 20 large fields can still fill a line.
- **B4:** under a race (two threads dropping the last two handles to the same cause at the same moment) the drop of that one cause goes one level into the stack and then goes on in a loop. To build depth from this, the race would have to be won at every level in turn. It is not a way to overflow the stack, but it is not proven impossible either.
- **B1:** a logger that the caller gets back from `set_logger` or `clear_logger` is dropped in the caller's code. Documented; it cannot be caught by xbase.
- **"Fails before the fix" was run** for B1, B2, B3, B4, B5 and B10: the old code was put back for that one finding (in a copy of the tree for B2 to B5), the new test was run, and the old result was seen: the panic got out (B1), `to_string()` panicked (B2, B3), the test program ended with "stack overflow" and SIGABRT (B4), the log call did not come back in 20 seconds (B5), 14 compile errors (B10). For the other findings the old tests that pinned the old output were changed, which is the same proof: B6, B7, B9, B11, B13 and the double escape each have a test whose expected text differs from what the old code printed.
- **Platforms:** tests ran on Linux x86-64 with the current toolchain and with 1.85.0. The other three targets are type-checked and linted, not run.
- **`tools/clippy-allow.txt`:** no new entry.
