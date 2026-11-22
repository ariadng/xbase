# xbase security notes

This file says what xbase protects against, how, where the protection stops, and how to report a problem.

Version described: xbase 2026.11.0.

## Contents

1. What is protected
2. Who the attacker is
3. What xbase promises
4. Threats and what the code does
5. Limits that are accepted
6. Rules the build enforces
7. What was reviewed, and how
8. How to test this yourself
9. Reporting a vulnerability

---

## 1. What is protected

- **Secrets.** Keys, tokens and passwords that pass through xbase must not end up in an error text, in a log line or in `Debug` output, and random numbers must be fit to make such secrets from.
- **The process.** No input should make xbase panic, hang, read or write out of range, or use memory without limit.
- **Correct results.** A decoder must not accept two texts for the same bytes unless asked to. An ID must not repeat inside one running program.
- **What a reader sees.** No data should be able to forge a log record, start a new line, or drive a terminal.

## 2. Who the attacker is

The attacker is assumed to control any of these:

- every string and byte slice that a program passes to a parser or a decoder of xbase;
- every value that a program logs: the message, the target, field values, the text of errors;
- lengths that reach `random::bytes`, `random::token` and the encoders (see the over-commit limit in section 5);
- the files in `/dev`, to the extent that someone without root can change them (a wrong file, a link or a pipe in the place of a random device).

Code that the program hands to xbase is "semi-trusted": a `Display` impl of a logged value or of the cause of an error, a log sink, a writer, a clock given to a sink. xbase never holds a lock while such code runs, catches its panics inside a log call, and never turns an `Err` it returns into a panic. It cannot stop such code from blocking, and outside a log call it cannot catch its panics.

Not in scope: an attacker with root, an attacker who can read the memory of the process, and other code in the same process that closes file descriptors it does not own (see section 5, L6).

## 3. What xbase promises

1. Random bytes come from the kernel, or the call fails. There is no weaker fallback anywhere in the code.
2. A random device that was replaced, or a file handle that was closed and reused, is caught on the next call: the open handle is checked before and after every read.
3. No decoder accepts two different texts for the same bytes, unless its name says it is lenient.
4. No parser can be made to panic, read out of bounds, or allocate more than the size of its input.
5. No error made by xbase contains input bytes.
6. A `Secret` never appears in `Debug` output, in an error, or in a log line.
7. One log record is exactly one line. No control code, terminal escape or direction override passes from data into a log line or an error text.
8. A logging call never panics, never deadlocks and never returns an error to the caller.
9. xbase has no dependencies, no build script and no `unsafe`.

Each promise has limits. They are in section 5, and they are part of the promise.

## 4. Threats and what the code does

"Tested by" names a test file, and a test in it where one test carries the point. Unit tests are named by their source file.

| # | Threat | What the code does | Tested by |
|---|---|---|---|
| T1 | Weak random numbers at early boot on Linux | Before first use, one byte is read from `/dev/random` (checked as character device 1:8), which waits until the kernel generator is seeded. If that cannot be done, every random function fails with `xbase.random.unavailable`, also when `/dev/urandom` is there. | `src/random/os_unix.rs`: `the_seeding_gate_fails_closed`, `a_failed_gate_is_tried_again_and_a_passed_gate_is_not` |
| T2 | `/dev/urandom` replaced by a regular file, a pipe or a link | `fstat` on the open handle: a character device, and on Linux and Android major 1, minor 9. On other Unix systems, the same device number as the first handle that passed. A named pipe does not make the call hang where the no-wait flag is known (L7). | `src/random/os_unix.rs`: `the_check_function_on_real_files`, `wrong_files_in_place_of_the_device_are_refused`, `a_named_pipe_in_place_of_a_device_does_not_hang`, `without_numbers_real_devices_are_told_apart` |
| T3 | The descriptor is closed elsewhere and its number reused | The check of T2 runs on **every** call, before the read and again after it. A handle that passed once and then fails is abandoned, never closed: its number may belong to another file by now. | `src/random/os_unix.rs`: `a_kept_handle_that_fails_its_check_is_replaced`, `a_handle_that_changes_during_the_read_is_caught`, `a_handle_that_is_not_the_kept_one_is_abandoned_too`, `failed_opens_and_failed_gates_leave_no_descriptor_open` |
| T4 | Silent fallback to weak randomness (Windows, a missing `/dev`, a read error) | There is no fallback in the code. Unsupported and failed paths return `Err`, and the caller's buffer is all zero. The check script refuses `RandomState`, `DefaultHasher`, `HashMap`, `Instant` and clock reads in `src/random/`. | `tests/random.rs`: `every_function_that_needs_the_source_is_unsupported`; `src/random/os_unix.rs`: `a_failure_after_half_the_buffer_zeroes_all_of_it`; `tools/check-selftest.sh` |
| T5 | Random state copied by `fork`, or found in memory | No random byte is kept between calls. The stack buffer of one call is wiped on every path. | `src/random/uniform.rs`: `the_buffer_is_wiped_after_the_work`, `the_buffer_is_wiped_on_every_error` |
| T6 | Modulo bias | Bit-mask rejection sampling, no modulo. | `src/random/uniform.rs`: `the_accept_rule_is_exactly_uniform_up_to_2000`, `ranges_at_the_ends_of_the_type_are_exactly_uniform`; `tests/random_stats.rs` |
| T7 | Running out of file descriptors | One handle is opened on first use and kept. `random::ready()` opens it at start-up. | `src/random/os_unix.rs`: `ready_twice_runs_the_gate_once`, `many_threads_share_one_source` |
| T8 | Guessable IDs | UUID v4: 122 random bits. UUID v7: 62 fresh random bits in every ID. `Ulid::new`: 80 fresh bits. The monotonic ULID is documented as predictable (the next ID is the last plus 1). The docs of both modules say: an ID is not a secret; use `random::token`. | `tests/uuid.rs`, `tests/ulid.rs`, `tests/uuid_props.rs`: `generated_ids_are_unique` |
| T9 | ID collisions across threads, or after `fork` | Threads: one locked state per process; every ID is above the one before. `fork`: the state notes the ID of the running program that used it last. In a child, `Ulid::monotonic` and `UlidGenerator::next` start again from the clock and 80 fresh random bits; `Uuid::v7` and `UuidV7Generator::next` do not count on from the copied counter, and their 62 random bits differ in any case. **The proposal's row said "fork children differ in the random bits"; for the monotonic ULID that was false until the wave 2 fix** (parent and child gave the same ULID). Limits: L4. | `tests/uuid_v7.rs`: `eight_threads`, `calls_in_a_known_order_give_ids_in_that_order`; `src/ulid/monotonic.rs` and `src/uuid/v7.rs`: the `fork` tests of the wave 2 fix record |
| T10 | Panic or wrap on extreme clocks | Checked conversion of the clock; `xbase.clock.before_epoch` and `xbase.clock.too_far`; a clock that steps back keeps the last time. A failed call leaves the generator as it was. | `tests/uuid_v7.rs`: `the_clock_steps_back`, `clock_past_the_limit`, `a_failed_call_changes_nothing`, `random_clocks_never_break_the_order`; `tests/ulid_props.rs`: `generator_with_random_clocks_only_goes_up` |
| T11 | Decoder malleability (trailing bits, padding, white space, case, mixed alphabets) | Canonical by default. Lenient behaviour only through a named option or a preset whose name says so. | `tests/encoding_props.rs`: `base64_canonical_only`, `every_base64_option_set_agrees_with_the_reference_on_short_texts`; `tests/base32_props.rs`: `canonical_only_over_all_short_texts`, `every_option_set_agrees_with_the_reference_on_short_texts` |
| T12 | Integer overflow in length arithmetic; huge allocations | Checked arithmetic; one `try_reserve_exact` per call; the decoded size is never larger than the input. | `tests/encoding_props.rs`: `length_functions_at_the_top_of_usize`; `tests/base32_props.rs`: `length_functions_at_the_limits`; `tests/never_panic.rs` |
| T13 | Out-of-bounds access or a panic on hostile input | No indexing or slicing in library code (clippy `indexing_slicing`, `string_slice`, on four targets); parsers work on bytes. A never-panic test drives every public entry point with random, mutated, empty, oversized and non-UTF-8 input. | `tests/never_panic.rs`: `no_entry_point_panics`, `the_table_covers_every_entry_point` |
| T14 | Timing leaks when decoding or comparing secrets | Codecs with no table lookup and no branch on data; `ct::eq`. Best effort: L1. | `src/ct.rs`: `all_byte_pairs`; `tests/encoding_props.rs`: `base64_mapping_equals_the_table_for_all_256_bytes`; the machine code was read by hand (section 7) |
| T15 | A half-decoded secret left in a caller's buffer | `decode_into` sets the whole buffer to zero on every error. | `tests/encoding_props.rs`: `a_failed_decode_leaves_a_zeroed_buffer`; `tests/base32_props.rs`: `output_buffer_is_zeroed_on_error`; `tests/no_leak.rs` |
| T16 | Secrets in error messages | Errors made by xbase carry positions and lengths, never input. The bytes of a `FromUtf8Error` are dropped. | `tests/no_leak.rs`: marker bytes at every position of the input of every parser and decoder, every option set |
| T17 | Secrets in logs | A `Secret` is always `[redacted]`; `Secret` has no `Display`; key-based redaction is on by default; xbase itself never logs. Limits: L10. | `tests/no_leak.rs`: `a_secret_is_never_in_a_log_line_by_any_field_route`; `tests/log_redact.rs`; `tests/send_sync.rs` |
| T18 | Log injection: new lines, forged records | One escaper for every string; the message is always quoted; one record is one line. | `tests/log_sweep.rs`; `tests/log_text.rs`, `tests/log_json.rs` (each line is read back by a strict reader) |
| T19 | Terminal attacks through logs or error text | The same escaper, also used by `Display`, `Debug` and the report of `Error`. The set is wider than the proposal's (see `docs/plan/deviations.md`). | `tests/log_sweep.rs`: `every_swept_character_is_safe_in_an_error_text`; `tests/common_check.rs`: `the_copy_of_the_escape_set_is_the_documented_one` |
| T20 | JSON structure injection, key clashes | Correct string escaping; a key that clashes with a reserved name or an earlier key is renamed. | `tests/log_json.rs` (a strict JSON checker that refuses duplicate keys reads every line) |
| T21 | Log flooding and memory use through huge values or a hostile `Display` | Caps on message, target, key, value, field count and line, counted after escaping; a capped writer stops a `Display` that writes without end. | `tests/log_caps.rs`: `a_display_value_of_a_gibibyte_is_stopped_at_the_cap`, `the_worst_record_still_gives_a_line_inside_the_limit` |
| T22 | Deadlock or recursion: logging inside a sink | A per-thread re-entry flag; no lock is held while code of the caller runs. | `tests/log_core.rs`: `a_sink_that_logs_is_stopped`; `tests/log_global.rs`: `a_sink_may_call_every_function_of_the_module_from_inside_write` |
| T23 | A sink or a `Display` that panics takes the program down | One `catch_unwind` around the dispatch; poisoned locks are recovered. Limits: L3. | `tests/log_core.rs`: `a_sink_that_panics_is_caught_and_the_next_record_arrives`; `tests/log_global.rs`: `a_display_that_panics_is_counted_once` |
| T24 | Hidden inputs change behaviour | xbase reads no environment variable and no standard input. | check script: `env`, `option_env`, `stdin` are refused in library code; `tools/check-selftest.sh` |
| T25 | Supply chain | No dependencies, no build script, no proc macros; `Cargo.lock` has one package. | check script: `Cargo.toml` is read against a list of allowed lines |
| T26 | Memory unsafety | `#![forbid(unsafe_code)]`. | compiler; check script |
| T27 | Error values that grow without bound | Caps: 32 context frames, 16 attributes, 1 024 causes kept, 32 causes walked; 8 192 bytes of text taken from a foreign error. | `tests/error.rs`: `context_frames_are_capped_at_32`, `attributes_are_capped_at_16`, `a_chain_at_the_depth_cap_is_whole`, `the_text_taken_from_a_std_error_is_capped` |
| T28 | A downstream library's bad error code breaks log parsers | Codes are checked in `Error::new`; a malformed one is replaced by `xbase.error.bad_code`. | `tests/error.rs`: `valid_and_invalid_codes`; `tests/no_leak.rs`: `a_bad_code_is_the_one_text_that_is_repeated_and_only_in_its_attribute` |
| T29 | Stale secret bytes in memory | `Secret` wipes on drop (best effort: L2); no thread-local log buffers; the random stack buffer is wiped. | `src/secret.rs`: `the_whole_capacity_is_zeroed_in_place`, `drop_wipes_through_a_shared_view` |
| T30 | Confusing a UUID or a ULID with look-alike text | Strict parsers by default: fixed length, fixed hyphen places, no white space, no prefixes. Lenient forms only by name. | `tests/uuid_props.rs`: `mutated_text_never_panics_and_ok_means_well_formed`; `tests/ulid_props.rs`: `parsers_on_mutated_text_never_panic_and_accept_only_well_formed_text` |

### Threats found by the reviews

The three independent reviews (section 7) found problems that the list above did not name. Each is closed, with a test that fails on the old code, or is a stated limit.

| # | Threat | What the code does now | Tested by |
|---|---|---|---|
| T31 | **What a sink hands back is dropped outside the guard.** A sink returns an error whose cause panics in `Drop`; the panic got out of the log call. (Critical.) | Everything code of the caller made is dropped inside the caught region: the error a sink returns and all its causes, a panic payload, and the sink itself when xbase drops the last handle to a replaced or scoped logger. | `tests/log_global.rs`: `an_error_that_panics_when_dropped_does_not_get_out_of_a_log_call`, `a_sink_that_panics_when_dropped_is_caught_wherever_xbase_drops_it`, `a_panic_payload_that_panics_when_dropped_is_caught_in_every_path` |
| T32 | **Error chains of any depth.** A retry loop that wraps the last error as the cause of the next built a chain whose drop overflowed the stack. | `Drop` of an error is a loop, not a recursion. At most 1 024 causes are kept below one error; deeper ones are dropped and counted, and the report says `(N causes dropped)`. | `tests/error.rs`: `a_chain_of_a_million_does_not_overflow_the_stack`; `src/error/mod.rs`: `a_chain_of_a_million_is_dropped_without_recursion` |
| T33 | **A `Display` of a foreign error that returns `Err`** made `Error::from(io::Error)`, `{:?}` and `report()` panic. | The text of a foreign error is taken through a capped writer; when its `Display` fails, what was written is kept and `<display failed>` is put after it. | `tests/error.rs`: `converting_an_io_error_whose_display_fails_does_not_panic`, `the_report_of_a_cause_whose_display_fails_does_not_panic` |
| T34 | **Field starvation in log lines.** Caps counted bytes before escaping, and the first field that did not fit took every later field with it. Whoever sends a request could push the audit fields (`user`, `ip`) out of the line with a few large header values. | Caps count bytes after escaping. A field that does not fit is left out alone; later fields are still tried. With the default value cap the first 20 fields of a record always fit. Limit: L11. | `tests/log_caps.rs`: `later_fields_survive_hostile_earlier_values`, `the_count_of_dropped_fields_always_fits`; `src/log/line.rs`: `the_first_twenty_fields_always_fit` |
| T35 | **A writer that always answers "interrupted"** held the log call for ever, with the lock of the sink. | 1 024 interrupted writes in a row are a write error. | `tests/log_caps.rs`: `a_writer_that_is_interrupted_for_ever_does_not_hold_the_log_call` |
| T36 | **A forged error report.** A message such as `m [x.y, internal] position=1` looked like a code and an attribute. | A text that holds `[`, `]` or `=` or begins with `"` is put in quotes in the report; attribute keys are cleaned. | `tests/error.rs`: `the_report_cannot_be_forged_from_data`, `a_report_line_of_random_data_reads_back_as_what_it_is` |
| T37 | **Keys in camel case were not hidden** (`privateKey`). | Keys and words are compared in lower case with `_`, `-`, `.` and spaces taken out. | `tests/log_redact.rs`: `camel_case_and_joined_keys_are_hidden`, `what_the_default_words_do_not_hide_is_pinned` |
| T38 | **`hex::display(key)` printed the bytes in its `Debug` form.** | `Debug` prints the length only. | `tests/hex.rs`: `the_debug_form_of_display_holds_no_data` |
| T39 | **A handle that failed its check was closed** when it was not the kept one, which could close a file of other code. | One rule for every handle: failed after having passed, never closed. | `src/random/os_unix.rs`: `a_handle_that_is_not_the_kept_one_is_abandoned_too`, `a_second_handle_that_changes_under_its_read_is_abandoned` |
| T40 | **On Unix systems without fixed device numbers any character device passed** (a terminal, `/dev/zero`). | The device number of the first handle is remembered; every later handle must have it. | `src/random/os_unix.rs`: `without_numbers_a_kept_handle_that_becomes_another_device_is_caught` (run on Linux with the number check turned off) |
| T41 | **A named pipe at `/dev/urandom`** made the call hang. | The devices are opened without waiting where the flag is known; a pipe then fails the check at once. Limit: L7. | `src/random/os_unix.rs`: `a_named_pipe_in_place_of_a_device_does_not_hang` |
| T42 | **Ways around the check script.** Fifteen were found: a second source tree through `[lib] path`, `#[path]`, a string that looks like a test module, quoted keys in `Cargo.toml`, `option_env!`, `stdin`, `Path::exists`, `UNIX_EPOCH.elapsed()`, the hasher of a `HashMap`, `park_timeout`, an attribute built by a macro, code behind `#[cfg(windows)]` that no lint ever saw, logging code in `lib.rs`. | Each is closed by a rule (section 6), and each has cases in the self-test of the script. Clippy now runs for all four targets. | `tools/check-selftest.sh` |
| T43 | **The same monotonic ULID in parent and child after `fork`.** (Critical; see T9.) | The generator state notes the running program. | `src/ulid/monotonic.rs`, `src/uuid/v7.rs` (wave 2 fix record) |

## 5. Limits that are accepted

These are the places where a promise stops. They are stated in the README and in the crate documentation as well.

| # | Limit | Why it remains |
|---|---|---|
| L1 | **Constant time is written into the code, not proven on machine code.** For input of a given length, `ct::eq` and the codecs are written so that the same instructions run whatever the bytes are. Lengths, the padding count, the places of skipped white space, and whether the input was valid are not hidden. | Safe Rust has no way to forbid the compiler from adding a branch or a table, and `black_box` is only a hint. The machine code was read once (section 7); that is a look at one compiler, not a proof. |
| L2 | **Wiping a secret is best effort.** Copies made before the wipe are not reached: a `Vec` that grew and moved, an array that was moved, registers, the stack, swap, core dumps. `expose().clone()` is a plain copy. The compiler may drop the store. | No volatile write, no `mlock` and no guard page without `unsafe`. |
| L3 | **`panic = "abort"`.** A panic inside a sink or a `Display` of the caller ends the program. | A panic cannot be caught under that setting, by anyone. |
| L3a | **A caught panic still prints.** Rust runs the panic hook before the panic can be caught; the default hook writes `thread ... panicked at ...` to stderr. | The hook belongs to the whole program; xbase does not replace it. |
| L3b | **Outside a log call, a panic in code of the caller is not caught:** the `Display` or `Drop` of a cause held by an error; the expressions of a logging macro and the `to_value` of its values, which run before the log call begins. A logger that `set_logger` or `clear_logger` gives back is dropped in the caller's code. | `catch_unwind` is used in one place only, the dispatch of a log record. |
| L4 | **`fork`.** IDs are in order inside one running program only. The first ULID of a child can be below the IDs made before the `fork`. The check goes by the process ID: it cannot see a child that was given the very ID its parent had (a new ID space, an ID that came round again). `next_from_parts` makes no check. **Forking a program with several threads while another thread makes an ID or reads random numbers can leave a lock held in the child for ever;** the child's next call then waits. | The order needs a state, and a `fork` copies it. Locks copied while held are the general rule of `fork` with threads. |
| L5 | **Memory over-commit.** On Linux an allocation can succeed and the program be killed later, when the memory is written. xbase returns an error when memory is refused. | The kernel decides. Put a limit of your own on lengths from outside. |
| L6 | **A descriptor reused between the two checks.** Other code in the same program closes the descriptor of the random device, another file takes the number during a read, and the device is put back before the second check: both checks pass, and the bytes came from the other file. When the second check refuses a read, the read has still happened and may have taken bytes out of a pipe or socket of that other code. | Safe code cannot read "only if this is still the same file". Only a program that closes descriptors it does not own gets there. |
| L7 | **A named pipe in the place of a random device** makes the call hang on systems where the no-wait flag is not known: everything that is not Linux or Android, and Linux on Alpha and PA-RISC. On Linux there is also the short time between the two steps of the seeding gate. Bytes from a pipe are never returned. | The value of `O_NONBLOCK` differs by system and std does not export it. Only x86-64 was run; the values for MIPS and SPARC were written from memory. |
| L8 | **On systems other than Linux and Android the first handle is taken on trust** as "a character device". A device that root made with the right numbers passes everywhere. | There is no fixed number to compare with; root can do anything. |
| L9 | **Lines longer than `PIPE_BUF` can interleave** with the output of another process that writes to the same pipe or file. | One `write` call is atomic only up to that size. |
| L10 | **Redaction goes by key and by type, not by content.** The message is not searched. The text of a `display()` or `debug()` value is not searched: a struct shows every member, also one named `password`. Keys outside the word list are shown (`pwd`, `pass`, `auth`, `bearer`, `key`, `access_key`, `jwt`, `signature`, `otp`, `pin`, `cvv`, `card_number`, `dsn`, `database_url`), and so are look-alike keys (a zero-width character inside the word, full-width or Cyrillic letters). A sink of your own gets the record as it was given. | Searching text for secrets cannot be made reliable. Keep secrets in a `Secret`. |
| L11 | **More than 20 large fields can still fill a line,** and later fields are then lost unless they are small. The loss is counted in `fields_dropped`. | A line has a fixed size. Put the fields that matter first. |
| L12 | **A foreign error type that nests errors inside itself** (also `io::Error::other(error)`) is dropped by its own code, one stack level per level of nesting. xbase can neither count nor unroll it. | It is not xbase's type. |
| L13 | **Invisible characters that are not escaped:** variation selectors (emoji need them), spaces of every kind, private-use characters, non-characters and the remaining format characters. None can break a line or change the direction of text; some can hide from a reader. | Listed in the docs of `xbase::error`. |
| L14 | **`random::array::<N>()` puts `N` bytes on the stack.** A very large `N` overflows it, which ends the program. `N` is fixed at compile time. | An array result has to live somewhere. Use `bytes` or `fill`. |
| L15 | **Kernels before 5.6:** the read from `/dev/random` can also wait later, when the kernel thinks it is short of entropy. Slow, never weak. | Not tested on such kernels. |
| L16 | **A sandbox with `/dev/urandom` but without `/dev/random`** gets errors on Linux. | Fail closed. Call `random::ready()` before entering the sandbox. |
| L17 | **A writer that blocks or loops inside `write`** holds the log call and the lock of its sink. | No library can help there. |
| L18 | **Platforms.** Nothing was run on macOS, the BSDs, Android, Windows, wasm, a 32-bit target, or a Linux architecture other than x86-64. On Windows and wasm the random functions return an error. On `wasm32-unknown-unknown`, std may panic when the clock is read; xbase does not read it there for log records. | No machines. The code is type-checked and linted for one macOS, one Windows and one wasm target. |

## 6. Rules the build enforces

`tools/check.sh` fails when any of these does not hold. `tools/check-selftest.sh` applies each known way around a rule to a copy of the sources and requires a failure.

- **Cargo:** build, tests, docs with warnings denied, clippy with warnings denied, `cargo fmt --check`; build and tests on Rust 1.85.0; type check and clippy for `x86_64-pc-windows-msvc`, `aarch64-apple-darwin` and `wasm32-unknown-unknown`.
- **Dependencies:** `Cargo.lock` lists one package. `Cargo.toml` holds `[package]` and `[lib]` only, bare keys from a list, no backslash, and `[lib] path` is `src/lib.rs`. No `build.rs`. No cargo, clippy, rustfmt or toolchain configuration file. No Rust file outside `src/`, `tests/` and `tools/`, and no binary target.
- **Licence header:** on every `.rs` file, byte for byte.
- **Words refused in library code** (in strings too): `unsafe`, `unwrap`, `expect`, `panic`, `todo`, `unimplemented`, `unreachable`, `assert` and its forms, `process`, `exit`, `abort`, `include` and its forms, `env`, `option_env`, `stdin`, `print` and its forms, `dbg`, `sleep`, `park` and its forms, `wait_timeout` and its forms, `yield_now`, `handle_alloc_error`, `static mut`, `RandomState`, `DefaultHasher`, `HashMap`, `HashSet`, `BuildHasher`, `hasher`, `net`, `Instant`, block comments, `#[path]`.
- **Words allowed in one place:** `fs`, `Path`, `PathBuf`, `exists`, `metadata`, `read_dir`, `read_link`, `canonicalize`, `is_file`, `is_dir`, `is_symlink` only in `src/random/os_unix.rs`. `SystemTime`, `UNIX_EPOCH`, `elapsed` only in `src/util/clock.rs`, `src/util/civil.rs` and `src/log/`; `now` only in `src/util/clock.rs` and `src/log/`. `catch_unwind` only in `src/log/guard.rs`. `black_box` only in `src/ct.rs` and `src/secret.rs`. `stderr`, `stdout` only in `src/log/text.rs` and `src/log/json.rs`.
- **Crate attributes:** `#![forbid(unsafe_code)]`, `#![deny(missing_docs, rust_2018_idioms, unused_must_use)]`, and the clippy `deny` block (`unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `unreachable`, `indexing_slicing`, `string_slice`, `cast_possible_truncation`, `cast_sign_loss`, `cast_possible_wrap`, `arithmetic_side_effects`), word for word.
- **Lint allowances:** every `allow` or `expect` of a clippy lint in library code is listed, with path and count, in `tools/clippy-allow.txt`. The list has two entries, both for the method name `next` on the two generators. No attribute may be built by a macro.
- **`#[cfg]`:** only five known conditions, each true on a target that clippy checks.
- **`src/lib.rs`:** inner attributes, `mod`, `pub use` and the `VERSION` line. Nothing else, so the crate root cannot hold code that no layer rule reads.
- **Layers:** a module may name only modules on a lower layer; nothing outside `src/log/` may name the log module, so xbase cannot log.
- **Test modules:** one per file, at the end, in a fixed shape, so that library code cannot hide behind `#[cfg(test)]`. A string literal may not hold a line that looks like a comment or like `#[cfg`.
- **With `--release`:** no stubs, every numbered item of the edge-case catalogue named in a test, and the self-test.

What no text search can find (indexing, slicing, casts, arithmetic) is found by clippy, and the script makes sure clippy is really asked. Panicking calls of std that clippy does not see (`String::truncate`, `Vec::remove`, `split_at` and their family) are not covered by a rule; the library uses three of them, each behind a check that a reviewer read.

## 7. What was reviewed, and how

Three reviews were made by agents that had built none of the code they read. Each read every line of its scope against the plan and tried to break it with probes of its own. The records, with what was run and what was not, are in [`review/`](review/):

| Record | Scope | Findings | What was done |
|---|---|---|---|
| [`wave1-errors-logging.md`](review/wave1-errors-logging.md) | errors, shared helpers, logging, the check script | 1 critical, 4 major, 9 minor; 15 ways around the check script | [`wave1-fixes-errors-logging.md`](review/wave1-fixes-errors-logging.md) |
| [`wave1-encodings-random.md`](review/wave1-encodings-random.md) | hex, base64, base32, the random source, `ct`, `Secret` | no critical, no major, 7 minor | [`wave1-fixes-encodings-random.md`](review/wave1-fixes-encodings-random.md) |
| [`wave2-ids.md`](review/wave2-ids.md) | UUID, ULID, tokens | 1 critical, 4 minor, 2 questions | the fix record of that wave, in the same directory |

**The machine code.** `ct::eq`, `Hex::decode_text`, `Base64::decode_text`, `Base32::decode_text` and the three encoders were built with `cargo rustc --release --lib -- --emit asm` (rustc 1.97.0, x86-64, default target features) and read by hand, once in the review and once more after the decoders were changed. Result: no conditional branch on a data byte and no table indexed by data in any of them. The branches found depend on lengths, on settings, on the end of the output buffer, and, with `ignore_whitespace` on, on whether a byte is white space (public by the documents). The "bad character" flag is tested once, after the loop; only behind that test comes the plain second pass that finds the position. This says what one compiler did with one version of the source. It is not a proof, and it says nothing about another compiler, target or optimisation level.

**Compared with other implementations by the reviewers** (outside the test suite): the codecs with Python's `base64` module; 49 414 UUIDs and 200 395 ULIDs with Python's `uuid` module and a slow Crockford codec; both generators with a model of their state step over 24 000 000 random steps each.

**Not done:** a statistical timing test (it would be flaky and say nothing about another machine); a run with `panic = "abort"`; a run on any platform but Linux x86-64; a real descriptor-reuse test through the public API inside the suite (it needs `unsafe` in a test and was done once by hand in the review); a real `fork` inside the suite (the same reason; done by hand in the review and in the fix).

## 8. How to test this yourself

```sh
bash tools/check.sh --release        # everything, as the release was checked
bash tools/check-selftest.sh -v      # the script against every known way around its rules
cargo test --test never_panic        # every public entry point with hostile input
cargo test --test no_leak            # marker bytes through every parser; secrets through every log route
cargo test -- --ignored              # the slow sweeps (all two-byte texts for every option set, and others)
```

The tests use a fixed seed, so a failure repeats on every run.

## 9. Reporting a vulnerability

Please do not open a public issue for a security problem.

1. Open a **private security advisory** on the repository: <https://github.com/ariadng/xbase/security/advisories/new>.
2. Include the xbase version, the platform, a minimal input that shows the problem, and what you saw (a panic message, a hang, a wrong value, a text that should not have been printed).
3. You can expect an acknowledgement, a fix or a mitigation in a patch release, and credit in the release notes if you want it.

Any of these counts as a vulnerability: a panic, a hang or unbounded memory use on any input; a random function that returns `Ok` with bytes that did not come from the kernel; a decoder that accepts a second spelling without being asked; input bytes in an error made by xbase; a `Secret` in any output; a log line that data could break in two or forge. The limits of section 5 do not, and neither does the behaviour of your own sinks, writers and `Display` impls.
