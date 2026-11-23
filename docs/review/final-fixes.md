# Final fixes: the security review and the edge-case audit

Fix agent for the findings of [`../security-review.md`](../security-review.md) (S1 to S6) and [`edge-case-audit.md`](edge-case-audit.md) (D1 to D7, the weak tests, the changes no test saw, the missing tests), with the rulings of the orchestrator. Dates: 2026-11-22 and 23. Branch `wp/ff`.

Each change is closed by a test that fails on the old code and passes on the new. For most of them this was shown by a run: the fix was taken out again (or the audit's own change was put in), the named test was run and seen to fail, and the file was restored. Section 8 lists those runs.

## Contents

1. Security review, S1 to S6
2. Edge-case audit, D1 to D7
3. The two rulings from the ID fix round
4. The 12 weak tests
5. The 4 changes that no test saw
6. The 22 missing tests
7. The catalogue and the check script
8. The proof runs
9. What can be seen from outside
10. Numbers
11. Not done, and uncertain

---

## 1. Security review, S1 to S6

### S1 (minor): a long cause chain behind `Box`, `Arc` or `io::Error`

**Done.**

- `Error::with_source` looks at what it is given (`into_cause` in `src/error/mod.rs`). An `Error` that comes as `Box<Error>`, as `Arc<Error>`, as `Arc<dyn std::error::Error + Send + Sync>` or as the payload of a `std::io::Error` is taken out of the wrapper and stored as a direct cause. The cap of 1 024 causes and the drop without recursion then hold for it. An `Arc<Error>` that someone else still holds cannot be taken apart; a clone of the error becomes the cause (a clone shares the causes below it).
- `From<std::io::Error>` (`src/error/convert.rs`): when the payload is an `Error`, it is taken out with `io::Error::downcast` and kept as the direct cause. Code (`std.io`), kind and message are as before, and reports and log lines print as before: the text once. What changed for code that walks the chain: `find_source::<Error>()` finds the inner error, with its code and attributes; `find_source::<io::Error>()` finds nothing in that place.
- How a generic value is looked at by type in safe Rust: the value is put into an `Option`, the `Option` is seen as `dyn Any`, and asked whether it is an `Option<Box<Error>>` and so on (`take_as`). No `unsafe`, no specialisation, four lines.
- `io::Error::downcast` is stable since Rust 1.79; the suite passes on 1.85.0.

**The limit that remains, documented exactly** (docs of `xbase::error`, "Long chains"; `docs/security.md` L12; README): any other type that holds an error inside itself is dropped by its own code, one stack level per level of nesting. That is a wrapper type of the caller's own, and a wrapper around a wrapper: `Box<Box<Error>>`, `Box<Arc<Error>>`, an `Arc<dyn Error>` that holds a `Box<Error>`. A generic parameter can be asked for a fixed list of types and no more.

**Tests** (`tests/error.rs`, item E36), each on a thread with a 128 KiB stack, each a chain of 1 000 000 wraps:

| Test | Route |
|---|---|
| `a_chain_of_a_million_through_a_box` | `with_source(Box::new(error))` |
| `a_chain_of_a_million_through_an_arc` | `with_source(Arc::new(error))`, and `Arc<dyn Error + Send + Sync>` |
| `a_chain_of_a_million_through_io_errors` | `Error::from(io::Error::other(error))`, and `with_source(io::Error::other(error))` |
| `an_error_taken_out_of_a_wrapper_is_the_direct_cause` | what `source()` gives for each wrapper; a shared `Arc`; an `io::Error` without such a payload and other foreign types are stored as given |

Each walks the chain by hand and asks that every cause is an `Error` held directly, that at most 1 024 are kept, and that the report says how many were dropped. **Fail before the fix:** with the old `src/error/` the test program ends with `has overflowed its stack` (SIGABRT).

### S2 (minor): the redaction check read a key of any length

**Done.** `Redact::hides` (`src/log/redact.rs`) reads at most 1 024 bytes of a key (`LOG_REDACT_KEY_BYTES` in `src/limits.rs`). The key is folded once into a buffer on the stack and the words are searched in that. **A key longer than 1 024 bytes is hidden without being read.**

The ruling said "a key longer than the cap is treated on its capped form". Hiding such a key outright hides at least as much, reads less, and is what the security review proposed; no honest key is that long. This is the one place where the fix goes past the wording of the ruling.

**Tests.** `a_key_of_eight_megabytes_costs_no_time` (`tests/log_redact.rs`, G82): four keys of 8 MB, 64 fields each, 20 records, both sinks, on a thread with a limit of one minute; it takes about a second. The reviewer measured about 4 seconds for one field. `the_whole_key_decides_also_past_the_part_that_is_shown` pins the border (1 024 shown and searched, 1 025 hidden). Unit tests in `src/log/redact.rs`: `a_key_past_the_cap_is_hidden_without_being_read`, `an_eight_megabyte_key_costs_no_time`.

### S3 (major): a half-written line swallowed the next record

**Done.** The writer of a sink is now `SharedWriter` (`src/log/line.rs`): the writer and a note, under the same lock, that says "the last write may have ended inside a line". `write_line_to`:

1. When the note is set, a line break is written first. If even that is refused, nothing of the record is written and the note stays.
2. The note is set while the writer has the line.
3. It is cleared when the writer has returned with the whole line taken, or with nothing of it taken. It stays set when some bytes were taken and then an error came, and when the writer panicked: nobody can say how much a writer wrote before it panicked.

So a half line stands alone, as one broken line, and every later record starts at the start of a line. The price of step 3 for a panic: when the writer had written nothing, the next record is preceded by one empty line. That is documented, and `a_writer_that_panics_is_caught_and_the_next_record_is_written` (G37) pins it.

`MemorySink` keeps whole lines in a list and hands nothing to a writer, so the finding does not apply to it.

**Tests.**

- `a_record_never_shares_a_line_with_the_half_of_another` (`tests/log_caps.rs`, G83): a writer that takes N bytes and then fails once, for every N from 0 to the length of the line, for four kinds of error (`WouldBlock`, `Other`, `BrokenPipe`, `WriteZero`), for both sinks. The output must be: the first N bytes of the first record on a line of their own (no line at all for N = 0), then the second and the third record, each whole, each on its own line. In the JSON form every line but the broken one must parse.
- `a_half_line_is_ended_once_and_only_when_there_is_one`: a writer that fails on every second call never gets two records onto one line; a writer that never fails gets no line break of the sink's own.
- Unit tests in `src/log/line.rs`: `a_half_written_line_is_ended_before_the_next_record`, `a_line_break_that_is_refused_keeps_the_next_record_out`, `a_writer_that_panics_leaves_the_note_set`.

**Fails before the fix:** with the line break taken out, G83 fails at the first N above 0.

Promise 7 now reads: "One log record is one line, and no record shares a line with another, also when a writer fails part of the way through a line."

### S4 (minor): one wrong reading of the clock decided every later ID

**Done, by the ruling.** Each generator keeps one more number, the largest clock reading it was given (`clock_high`). In the state step of both (`advance` in `src/uuid/v7.rs`, `step` in `src/ulid/monotonic.rs`):

- A reading up to 10 seconds below it (`ID_CLOCK_BACK_MILLIS`, 10 000, in `src/limits.rs`) is a clock that stepped back: today's behaviour, the time is kept and the generator counts up.
- A reading **more than 10 seconds** below it is a corrected clock: the generator starts again from that reading. UUID v7 takes a fresh counter seed, ULID the 80 random bits of the call.

The same rule un-sticks UUID v7 after `exhausted` at 2^48 - 1.

**`next_from_parts` follows the same rule** (the ruling): it is the same state step with the caller's clock. Its docs say so, and that this is the one case in which the order does not hold.

**Why the largest reading is kept apart from the time of the last ID.** The ruling says "behind the stored time". The time of the last UUID runs ahead of the clock when a counter is full, 1 millisecond for each 2 049 to 4 096 UUIDs. With `next_from_parts` and a clock that stands still, some 20 to 40 million calls would move it 10 seconds ahead, and the rule would then start the generator again and break the order with no clock correction at all. Measured against the largest reading, a time that ran ahead never starts a generator again. For the real clock the two are the same rule. (The step that a `fork` child takes moves the time 1 millisecond, which is the only other way the two can differ.)

**Tests.** `a_clock_that_was_wrong_and_is_set_right_starts_the_generator_again` in `tests/uuid_v7.rs` (U53) and in `tests/ulid.rs` (L32): the reviewer's two runs (a year ahead once; the last millisecond once, which gave 2 049 UUIDs and then `exhausted` for ever); the border to the millisecond (10 000 behind keeps the time, 10 001 starts again); a time that ran ahead through full counters. The model tests of both generators carry the rule in the model (`random_steps_agree_with_a_model_bit_for_bit`, `generator_with_random_clocks_only_goes_up`) and ask for more than 1 000 corrections each. **Fail before the fix:** with the bound set to "never", both named tests fail.

The system clock itself was not changed. The rule is tested through the state step with a given clock, which is what the real calls run.

### S5 (minor): the documents said more about memory than the code can do

**Done (wording).** The sentences "memory that is refused is an error, never a crash" (`hex.rs`, `base64.rs`, `base32.rs`) and "the call does not stop the program" (`random::bytes`; `random::token` had been softened by the ID fix round and now has the same wording) are gone. What stands in their place, in those docs, in `util/alloc.rs`, in the crate docs, the README and `docs/security.md` (L5): a size that overflows and a reservation that is refused come back as errors; the error value itself and a few other small pieces of fixed size are allocated in the normal way; with no memory left at all, or under over-commit, the program can still be stopped by the system.

**Test** for the part that can be tested: `more_bytes_than_a_vector_can_hold` (`tests/random.rs`, R31).

### S6 (minor): three gaps in the check script

**Done** (`tools/check.sh`, section "ways around the rules (final security review, S6)"):

1. `backtrace` and `Backtrace` are refused in library code (a backtrace reads `RUST_BACKTRACE`).
2. `available_parallelism` is refused (it opens files under `/sys` and `/proc`).
3. `thread` and `spawn` are refused: the library needs `thread_local!` and nothing else of that module.
4. **Doc examples.** `doc_example_code` prints every line of code inside a code fence of a `///` or `//!` comment, the lines hidden by a leading `#` included; a fence marked as something that is not Rust (`text`) is left out. On that code a word list is refused: `unsafe`; `process`, `Command`, `exit`, `abort`; `net` and the socket types; `env`, `option_env`; `fs`, `File`, `OpenOptions`, `Path`, `PathBuf`, `read_dir`, `include`; `stdin`, `sleep`, `thread`, `spawn`, backtraces, `available_parallelism`. **One exact form is let through:** `std::net::Ipv4Addr`, which four examples print as "any value with a `Display`". No example of the library needed `std::fs` or `eprintln!`, so no exemption for them was made (one example used the target name `"net"`; it is `"wire"` now). The script fails when it finds fewer than 100 lines of example code (it finds 2 520), so that a reader that went blind is seen.
5. **Tests.** No socket (`std::net` only for the address and parse-error types); a child program only in `tests/random.rs`; no write to the file system; no `unsafe`.

**Self-test:** 39 new cases (265 in all, 226 before): each of the reviewer's four hidden lines, a visible line, a module comment, fences with attributes and with tildes, a `text` fence (must pass), the address type (must pass), a reader that finds nothing, six cases for tests, and the cases for the second catalogue file (section 7).

---

## 2. Edge-case audit, D1 to D7

### D1: `shuffle` on a slice of items that take no memory did not return

**Done.** `shuffle_from` (`src/random/seq.rs`) returns after the check of the random source when `size_of::<T>() == 0`. `choose` was checked: it makes one draw whatever the item is, and returned at once before. No other call takes time that is not bounded by memory the caller holds.

**Tests.** `a_slice_of_items_without_size_costs_no_time` (`tests/random.rs`, R28): `[(); usize::MAX]`, a vector of `usize::MAX` units and an array of 2^40 named empty structs, on a thread with a limit of 20 seconds. Unit test `items_without_size_are_returned_at_once`.

### D2: a value at the largest value cap vanished with its key

**Done, with one more step than the ruling names.** The ruling: a value that is too long for what is left of the line is cut to fit, with the cut mark, whenever at least the key and the mark fit.

Cutting the field where it stands would have undone finding B9 of the wave 1 review: a long early field would again take the room of later fields (the audit fields `user` and `ip` behind a hostile header). So the fields are written in **two rounds** (`write_line` in `src/log/line.rs`):

1. As before: every field that fits is written, whole or cut at its value cap. A field that the line has no room for is set aside, and the fields after it are still tried.
2. New: the fields that were set aside are written after the others, in their order, each cut to the room that is left.

A field is lost only when not even its key, two quotes and a mark fit, or when its value is of a kind that is never cut (a number, a boolean, `null`, `[redacted]`). The writer that every text goes through (`Capped`) knows how much room the line has: a text that ends inside the room is whole to the byte, as before; a text that would pass it is taken back to the last place where a mark still fits. No escape is torn.

What a caller can see of it: a field that was too long now stands after the fields that fit, not in its place; and a `Display` or `Debug` value of such a field is asked for its text twice.

**Tests.** `a_value_at_the_largest_cap_is_cut_and_not_left_out` (`tests/log_caps.rs`, G76) with the audit's numbers; unit test `a_value_too_long_for_the_room_is_cut_to_fit` (to the byte, both formats, text that grows when escaped, bytes, `Display`, `Debug`, errors; the mark-only case; the case where not even the key fits). The unit test that pinned the old behaviour, `a_field_that_does_not_fit_gives_its_key_back`, was rewritten. Five tests of `tests/log_caps.rs` that pinned "left out whole" follow the new rule; `later_fields_survive_hostile_earlier_values` still holds as it was for the fields that matter.

### D3: a cause whose `Display` panics

**Not changed in code, by the ruling.** Catching the panic needs `catch_unwind`, which the plan allows in `src/log/guard.rs` only. The rule stays: xbase never turns an `Err` into a panic; a panic raised inside foreign code is the caller's.

**Done:** the docs of `xbase::error` ("Foreign code inside an error"), of `Error::report` and of the conversions say it plainly, with the list of calls the panic passes through. `a_cause_whose_display_panics` (`tests/error.rs`, E32) pins both sides: `to_string()` runs no foreign code and does not panic; `report()`, `{:?}` and `Error::from(io::Error::other(..))` let the panic pass; the same error as a log field is caught by the log call, in both sinks, counted in `sink_panics`, and the next record is written.

### D4: invisible characters outside the escape list

**Done.** The escape set (`is_unsafe_char` in `src/util/escape.rs`) is now every character that prints as nothing, or as a blank that is not the plain space, or that changes layout. In the terms of Unicode 16.0: the controls, the format characters, the line and paragraph separators, every space separator but U+0020, every default-ignorable code point (the variation selectors, the fillers and the reserved ranges U+2065, U+FFF0 to U+FFF8 and U+E0000 to U+E0FFF among them), the non-characters, and the blank Braille pattern U+2800.

That is everything the ruling lists, and three small groups more that the same rule covers: U+2065 and U+FFF0 to U+FFF8 (reserved, left out by a renderer), the reserved code points after the tag block, and U+2800 (the audit found it written raw).

The earlier ruling that kept the variation selectors for emoji is reversed. An emoji with a selector or a joiner shows an escape in a log line; a JSON reader gets the character back.

**The honest limit:** std has no tables of character categories, so the set is a fixed list of ranges. A character of that kind added by a later version of Unicode is not escaped until the list is updated. Private-use characters, unassigned code points, U+FFFC, combining marks and look-alike letters are not escaped.

**Kept in step.** The set is written out four times, each in another way: the function, the table of its unit test, `first_unsafe_char` in `tests/common`, and the tables of `tests/common_check.rs` and `tests/log_sweep.rs`. Each test compares two of them for every scalar value.

**Tests.** `the_copy_of_the_escape_set_is_the_documented_one`, `the_unsafe_set_is_found` (`tests/common_check.rs`); the sweep of `tests/log_sweep.rs` puts each character of the set, the characters of D4 by name (G77), through the message, the target, a key and every kind of value of both sinks and through every text of an error, and reads each line back.

### D5: a key that reads as a hidden word was shown

**Done.** Redaction folds a key by lower case and then takes out every byte that is not `a` to `z` or `0` to `9`, in both sinks. So `pass\tword`, `pass/word`, `pass:word`, `pass word` and `pass\u{200b}word` are hidden.

One addition to the ruling's rule: a word added with `redact_keys` that has a letter outside ASCII (`straße`) cannot be found after such folding, and a unit test of the first build pins that such words work. For those words only, the key is folded a second way that keeps letters outside ASCII and takes out ASCII separators and every character of the escape set.

**Tests.** `a_key_that_prints_as_a_hidden_word_is_hidden` (`tests/log_redact.rs`, G78) and the unit test of the same name. `what_the_default_words_do_not_hide_is_pinned` lost the zero-width case and keeps the look-alike letters, which are still shown and documented.

### D6: two limits of "1 024" that differed by one

**Done.** One constant, one meaning: 1 024 retries, and the 1 025th interrupted call in a row is the error. The random reader already counted so; the log writer was one short. `LOG_MAX_WRITE_INTERRUPTS` is `RANDOM_MAX_INTERRUPTS`.

**Tests.** `the_number_of_interrupted_writes_that_is_borne` (`tests/log_caps.rs`, G80): 1 023 and 1 024 interrupts and then a good write give the line, 1 025 give one write error, in both sinks. Unit tests `the_exact_number_of_interrupted_writes_that_is_borne` and `a_write_that_is_always_interrupted_ends` (1 025 calls). The pair for the random reader is `the_interrupt_count_is_for_reads_in_a_row` in `src/random/os_unix.rs`.

### D7: a Crockford codec could be made to read `=` padding

**Done.** `Base32::decode_padding` has no effect when the alphabet is Crockford's: the rule stays `Forbidden`, the codec stays equal to its preset, and `=` stays `invalid_char`. The method and both presets say so; the table of finding A5 at `decode_padding` has a row for the two presets.

**Tests.** `crockford_has_no_padding_whatever_rule_is_asked_for` (`tests/base32.rs`, C8 and C16) replaces the test that pinned the old behaviour. `a_padding_rule_set_against_the_encoder` (the A5 table) and the reference model of `tests/base32_props.rs` carry the new rule.

---

## 3. The two rulings from the ID fix round

**The first monotonic ULID of a `fork` child is above the IDs made before the `fork`. Done.** `step` in `src/ulid/monotonic.rs` takes the step UUID v7 takes: the copied time plus 1 millisecond, or the clock when that is later, and the random bits of the call. At the last millisecond a ULID can hold there is no later one; the time stays, the fresh bits are taken, and that ID can be below (documented). The seam tests were rewritten: `parent_and_child_of_a_fork_do_not_share_the_next_id`, `a_child_is_above_the_copied_id_whatever_the_clock_says`, `the_shared_state_of_a_child_moves_on`, `random_runs_with_forks_never_give_the_copied_next_id` (2 000 states: the child's ID is above the copied one and above the parent's). **Fails before:** with the step put back to "start from the clock", `a_child_is_above...` fails.

**`random::bytes` docs: the C5 wording. Done** (section 1, S5).

**The document wording for the fork limits** (process ID blind spots, `next_from_parts`, a `fork` with several threads) is in `docs/security.md` (T9, L4), the README, the crate docs and the docs of `Uuid::v7` and `Ulid::monotonic`.

---

## 4. The 12 weak tests

Each was made stronger as the audit says, and the audit's change to the code was then put in to see the test fail (section 8).

| Item | Test | What was added |
|---|---|---|
| S8 (and S7) | `a_wiped_buffer_holds_zeros_as_the_operating_system_sees_it` (new, S15) | The buffer is read through `/proc/self/mem` while the test owns it; see section 5. |
| S11 | `a_clone_is_an_independent_secret` | A type that counts its wipes: three clones, each wiped once when dropped, a living clone not wiped. |
| R1 | `no_free_file_descriptor` (new, R29) | A child process with no free descriptor: every call for no bytes is an error too. |
| R20 | `the_interrupt_count_is_for_reads_in_a_row` | Named R20: it is the test that fails when the count is not started again. |
| U23 | `text_that_is_not_ascii` | The code for the 36-byte wide text: `invalid_format`, through four entry points. The catalogue's wording (`invalid_char`) was wrong; recorded in `deviations.md`. |
| U25 | `parse_bytes_with_invalid_utf8` | Calls `parse_bytes_refuses_the_lenient_forms` (U52): the simple, URN and brace forms are `invalid_length`. |
| C11 | `white_space_is_skipped_by_name` | `invalid_char` with the exact position, for six characters at every place of a text, alone and with real white space around. |
| G1 | `a_fresh_process_logs_nothing` (new, G72) | A test program of its own; see section 5. |
| G13 | `keys_are_cleaned_and_cut`, `keys_are_kept_escaped_and_cut` | The exact length for keys of 63, 64, 65 and 100 bytes, also when the key is renamed (`…_2` inside 64 bytes). |
| G19 | `the_common_value_types_are_accepted` | The exact lines of both built-in sinks for `None`: `null`. |
| G27 | `every_word_of_the_list_hides_in_any_case_and_any_place` | Named G27: it holds every word of the list. |
| G35 | `a_writer_that_takes_nothing_does_not_hold_the_log_call` (new, G73) | A writer that returns `Ok(0)`, on a thread with a time limit. |

---

## 5. The 4 changes that no test saw

**`String::wipe` only clears.** Safe Rust cannot read the room behind the length of a vector, and the old test read the buffer back through `resize`, which writes zeros itself. The new test (`tests/secret.rs`, S15) reads the memory of its own process through `/proc/self/mem`, at the address and for the capacity of a buffer it still owns: an ordinary file read, no `unsafe`. A control comes first: a vector that is only cleared must still show its bytes, or the test fails with "reading the memory of this program does not show what is in it".

What it can show: after `wipe` returned, every byte of the full capacity is zero in memory, for `String`, `Vec<u8>`, `Box<[u8]>` and an array, in debug and in release builds. What it cannot show: that no copy was made before the wipe; that a buffer which is freed right after the wipe (the drop of a `Secret`) was zeroed, since the compiler may in theory drop the stores and the freed memory may be used again before a test can look. Linux only. Where `/proc/self/mem` cannot be opened the test prints a line and checks nothing.

**`bytes(0)` and `array::<0>()` skip the source.** `no_free_file_descriptor` (`tests/random.rs`, R29) runs the test program again as a child. The child opens `/dev/null` until the system says no, before anything of xbase has run, and then makes 23 calls: each must be `Err(xbase.random.unavailable)` with "Too many open files" as its cause. With the descriptors free again each must work. The child ends with a status of its own (42), so a child that ran no test fails the parent. The ruling named the injected-source seam; the child process tests the public calls themselves, which the seam cannot.

**The fast level of a fresh process.** `tests/log_fresh.rs` is a test program with one test and nothing else: `enabled` is false for the five levels, the macros evaluate nothing, the level is `Off`, the counters are 0.

---

## 6. The 22 missing tests

| Audit ID | Is | Test | File |
|---|---|---|---|
| E32 | E32 | `a_cause_whose_display_panics` | `tests/error.rs` |
| E33 | E33 | `width_and_precision_are_ignored` | `tests/error.rs` |
| E34 | E34 | `a_message_of_a_megabyte_is_kept_whole` | `tests/error.rs` |
| E35 | E35 | `echo_counts_characters_before_escaping` | `tests/error.rs` |
| S15 | S15 | `a_wiped_buffer_holds_zeros_as_the_operating_system_sees_it` | `tests/secret.rs` |
| C16 | C16 | `crockford_has_no_padding_whatever_rule_is_asked_for` | `tests/base32.rs` |
| R28 | R28 | `a_slice_of_items_without_size_costs_no_time` | `tests/random.rs` |
| R29 | R29 | `no_free_file_descriptor` | `tests/random.rs` |
| R30 | R30 | `standard_streams_closed_at_the_start` | `tests/random.rs` |
| R31 | R31 | `more_bytes_than_a_vector_can_hold` | `tests/random.rs` |
| U46 | **U52** | `parse_bytes_refuses_the_lenient_forms` | `tests/uuid.rs` |
| L26 | **L33** | `a_generator_at_the_largest_time_and_random_value` | `tests/ulid.rs` |
| G72 | G72 | `a_fresh_process_logs_nothing` | `tests/log_fresh.rs` |
| G73 | G73 | `a_writer_that_takes_nothing_does_not_hold_the_log_call` | `tests/log_caps.rs` |
| G74 | G74 | `a_writer_that_claims_too_much_or_would_block` | `tests/log_caps.rs` |
| G75 | G75 | `a_sink_that_forwards_records` | `tests/log_caps.rs` |
| G76 | G76 | `a_value_at_the_largest_cap_is_cut_and_not_left_out` | `tests/log_caps.rs` |
| G77 | G77 | `the_sweep_holds_what_it_says` and the three sweeps | `tests/log_sweep.rs` |
| G78 | G78 | `a_key_that_prints_as_a_hidden_word_is_hidden` | `tests/log_redact.rs` |
| G79 | G79 | `level_names` | `tests/log_core.rs` |
| G80 | G80 | `the_number_of_interrupted_writes_that_is_borne` | `tests/log_caps.rs` |
| G81 | G81 | `the_clock_values_at_the_borders` | `tests/log_text.rs` |

**Two numbers changed.** The audit named two items "U46" and "L26" when the wave 2 fix round had already used U46 to U51 and L26 to L31. They are U52 and L33.

**One rule changed on the way.** The audit ran L26 as "`exhausted` for ever, for any later time". S4 changed that: for times up to 10 seconds below; a time further below starts the generator again. L33 tests the rule as it is now.

**R30** needs the shell: `sh -c 'exec "$0" "$@" <&- >&- 2>&-'` closes the three streams and becomes the test program. Safe Rust cannot start a child with a closed descriptor.

Five more items came from the fixes themselves: E36 (S1), G82 (S2), G83 (S3), U53 and L32 (S4).

---

## 7. The catalogue and the check script

`proposal.md` may not be edited, so the added items have a file of their own: [`../plan/catalogue-additions.md`](../plan/catalogue-additions.md). It lists every item added after the proposal, with its input and its required result: **72 items** (E25 to E36, S15, C16, R28 to R31, U39 to U53, L23 to L33, G56 to G83).

`tools/check.sh` reads the IDs from both files: section 7 of the proposal (231) and every table row of the additions file whose first cell is an ID (72). All 303 must be named in a test. The script fails when the additions file is missing, when it holds no ID, and when one of its IDs is already an item of the proposal. Self-test cases: the file missing; its rows without IDs; an added item whose test lost its comment (reported day to day, a failure at release, and named); a new row with no test; a new row with a test; an ID of the proposal added again.

---

## 8. The proof runs

Each line is one run: the change was made in the working tree, the named test was run, and the file was restored with `git checkout`. "Caught" means the test failed (or its program ended abnormally).

| Change put into the code | Test that was run | Result |
|---|---|---|
| `String::wipe` only clears (audit, survives the old suite) | `a_wiped_buffer_holds_zeros_as_the_operating_system_sees_it` | caught |
| `Vec` wipe zeroes the used bytes only | the same | caught |
| `Drop` of a `Secret` does not wipe | `a_clone_is_an_independent_secret` | caught |
| `bytes(0)` skips the source (audit, survives the old suite) | `no_free_file_descriptor` | caught |
| `array::<0>()` skips the source (audit, survives the old suite) | `no_free_file_descriptor` | caught |
| the interrupt count is not started again after a good read | `the_interrupt_count_is_for_reads_in_a_row` | caught |
| `parse_bytes` reads the lenient forms | `parse_bytes_with_invalid_utf8` | caught |
| digits are checked before hyphens | `text_that_is_not_ascii` | caught |
| the vertical tab is skipped as white space | `white_space_is_skipped_by_name` | caught |
| the fast level starts at `Trace` (audit, survives the old suite) | `a_fresh_process_logs_nothing` | caught |
| a renamed key may be 65 bytes | `keys_are_kept_escaped_and_cut` | caught |
| `None` is written as `nil` | `the_common_value_types_are_accepted` | caught |
| the word `credential` is not in the list | `every_word_of_the_list_hides_in_any_case_and_any_place` | caught |
| a writer that takes nothing is asked again | `a_writer_that_takes_nothing_does_not_hold_the_log_call` | caught |
| S3: no line break after a half line | `a_record_never_shares_a_line_with_the_half_of_another` | caught |
| S2: the redaction check reads a key of any length | `a_key_of_eight_megabytes_costs_no_time` | caught |
| S4: no restart after a corrected clock, UUID v7 | `a_clock_that_was_wrong_and_is_set_right_starts_the_generator_again` | caught |
| S4: the same, ULID | the test of the same name in `tests/ulid.rs` | caught |
| S1: an error in a `Box` is stored as it is | `a_chain_of_a_million_through_a_box` | caught (stack overflow) |
| S1: an `io::Error` keeps the error inside it | `a_chain_of_a_million_through_io_errors` | caught (stack overflow) |
| fork: the child's first ULID starts from the clock | `a_child_is_above_the_copied_id_whatever_the_clock_says` | caught |
| D1: `shuffle` draws for items without size | `a_slice_of_items_without_size_costs_no_time` | caught |
| D2: no second round for a value that does not fit | `a_value_at_the_largest_cap_is_cut_and_not_left_out` | caught |
| D4: U+00A0 is written raw | `the_copy_of_the_escape_set_is_the_documented_one` | caught |
| D5: the key is folded without taking out other bytes | `a_key_that_prints_as_a_hidden_word_is_hidden` | caught |
| D6: the log line bears 1 023 interrupted writes | `the_number_of_interrupted_writes_that_is_borne` | caught |
| D7: `decode_padding` changes a Crockford codec | `crockford_has_no_padding_whatever_rule_is_asked_for` | caught |

One of these was not caught at first: the S2 change against `the_whole_key_decides_also_past_the_part_that_is_shown`. A key of 1 025 bytes also overflows the 1 024-byte buffer of the folding, and a buffer that is full hides the field, so that test sees no difference in what is hidden. The difference is in the time, and the test with the 8 MB keys sees it.

The audit's two other changes in its table for these items (`G27`: `credential` replaced; `R20`: limits 1 023 and 1 025) were caught by named tests before this round and still are.

---

## 9. What can be seen from outside

No public signature changed and none was added. `tests/api_surface.rs` needed one change: the count of `impl` blocks in two files of `src/log/`.

Behaviour that changed:

| Where | Before | Now |
|---|---|---|
| `Error::with_source` | stores what it is given | takes an `Error` out of `Box`, `Arc`, `Arc<dyn Error + Send + Sync>` and `io::Error` |
| `Error::from(io::Error)` with an xbase payload | the `io::Error` is the cause | the inner `Error` is the cause; prints as before |
| `random::shuffle` | one draw per item | returns at once for items without size |
| `Base32::decode_padding` on a Crockford preset | changes the rule | no effect |
| the escape set | proposal 5.7 and 23 more | every control, format and invisible character, every space but U+0020, the non-characters |
| key redaction | `_ - .` and space taken out | everything but `a-z0-9` taken out; a key over 1 024 bytes is hidden |
| a field that does not fit its line | left out | written last, cut to the room |
| a sink after a half-written line | writes the next record after it | writes a line break first |
| a sink after a writer that panicked | writes the next record | writes a line break first |
| interrupted log writes | the 1 024th in a row is the error | the 1 025th |
| `Uuid::v7`, `Ulid::monotonic`, both generators | keep the largest time for ever | start again when the clock reads more than 10 seconds behind the largest reading |
| the first monotonic ULID of a `fork` child | the clock and fresh bits | the copied time plus 1 ms and fresh bits |
| `{:?}` of the generators | | one more field, `clock_high` |

---

## 10. Numbers

Measured on this branch, Linux x86-64, rustc 1.97.0 and 1.85.0.

| What | Number |
|---|---|
| Tests run by `cargo test` | 1 127 (229 unit, 620 integration in 31 files, 278 doc examples) |
| Tests before this round | 1 089 |
| Slow tests (`--ignored`), run in a release build | 10, all passed |
| Catalogue items named in a test | 303 (231 of the proposal, 72 added) |
| Self-test cases | 265 (226 before) |
| Lines of doc-example code the check script reads | 2 520 |
| Runs of the whole suite in a row | 20, all passed |

---

## 11. Not done, and uncertain

1. **D3** is a documented rule, not a code change (section 2).
2. **S1 has a limit that remains:** wrapper types that are not one of the four (section 1).
3. **S2 goes past the ruling's wording:** a key over 1 024 bytes is hidden outright, not judged on its first 1 024 bytes.
4. **D2 changes where a long field stands:** after the fields that fit. This was chosen so that finding B9 stays fixed. A reader of log lines that depends on the order of fields will see it.
5. **S3: one empty line after a writer that panicked without having written.** The other choice, no line break, would glue records whenever a writer panics after a partial write.
6. **The final ULID step after `fork` was not run with a real `fork`.** The first form of the fix was (300 rounds, in the ID fix round). The step is one line and is tested on states copied by hand.
7. **The system clock was not changed** to test S4.
8. **The wipe test needs `/proc/self/mem`.** Where it cannot be read, the test checks nothing and says so on standard error.
9. **R30 needs `sh`.**
10. **The escape set was written from the Unicode 16.0 lists from memory;** the network was not used to compare it with the data files. The ranges named in the ruling are all in it, and the three tests compare the four copies with each other, not with Unicode.
11. **A file `/Cargo.toml` at the root of the file system** (dated the day before this round) is from an earlier agent's mishap. It was not touched.
12. Nothing was run on any platform but Linux x86-64.
