# Edge-case audit

Tree audited: commit `9746dba` of branch `claude/busy-lovelace-we9qee`, in two scratch copies. Linux x86-64, cargo 1.97.0. Everything below was run unless a line says "read in the code".

## 1. Summary

| What | Count |
|---|---|
| Catalogue items checked | 264 (the 231 of proposal section 7, plus E25–E31, G56–G71, U39–U45, L23–L25) |
| Strong, shown by a mutation that the named test catches | 209 |
| Strong, by reading only (assertions present, no mutation run) | 43 |
| Weak | 12 |
| Wrong | 0 |
| Only a comment | 0 |
| Mutations written | 340 |
| Mutations that did not apply or did not compile | 7 (4 of them were rewritten and are in the 340) |
| Mutations run | 333 |
| Void (no-op or equivalent to the original) | 5 |
| Caught by a test that names the item | 315 of 328 |
| Not caught by the named tests, caught by another test | 9 |
| Not caught by any test | 4 |
| Cases of mine that the catalogue does not have | 38 |
| — handled and tested | 9 |
| — handled but untested | 22 |
| — not handled | 7 (defects D1 to D7, all minor) |
| Panics found inside the library | 0 |
| Never-panic and canonical-form inputs | 120,400,000 (0 panics, 0 rule violations) |
| Round trips | 504,400 codec cases and 2,000,000 ID values (0 failures) |
| Ignored tests, run once in a release build | 10 passed |

The baseline `cargo test` was green before any change. No source file of the repository was edited.

## 2. Defects

All seven are minor. None gives a wrong decode, a weak random number or a duplicate ID.

### D1 (minor) — `random::shuffle` on a huge slice of zero-sized items does not return

- **Ran:** `shuffle(&mut [(); 1 << 20])` took 73 ms; `shuffle(&mut vec![(); 1 << 26])` took 5,502 ms. The time grows with the length. A slice `[(); usize::MAX]` is legal in Rust and costs no memory; it would need 2^64 draws. `choose(&[(); usize::MAX])` returned `Ok(Some(()))` at once.
- **Cause (read in the code):** `shuffle_from` does one draw and one swap per item, whatever the item size.
- **Fix:** return after the source check when `size_of::<T>() == 0`; all orders of such a slice are the same.

### D2 (minor) — a value close to the largest `max_value_bytes` is dropped whole, not cut

- **Ran:** `JsonSink::new(w).timestamps(false).max_value_bytes(65536)`, one field `k` with a string value. 65,400 bytes: the line has `k` (65,447 bytes). 65,450 bytes and 65,536 bytes: the line is `{"level":"info","target":"t","msg":"m","fields_dropped":1}` — the key and the value are both gone. With `max_value_bytes(60000)` a 70,000-byte value is cut to the cap and kept with the cut mark.
- **Cause:** the value cap (65,536) and the line cap (65,536) are the same number, so a value at the value cap can never fit a line, and a field that does not fit is left out. The unit test `a_field_that_does_not_fit_gives_its_key_back` pins this.
- **Fix:** cut a value to what is left of the line (as the value cap does) before giving the field up, or lower the largest accepted `max_value_bytes` to what a line can hold and say so in the docs.

### D3 (minor) — a cause whose `Display` panics makes `report()`, `{:?}` and `From<io::Error>` panic

- **Ran:** `Error::internal("a.b", "m").with_source(BadDisplay).report().to_string()` where `BadDisplay::fmt` panics: the panic came out of `xbase::error::report::foreign_text`. A `Display` that returns `Err` is handled (`<display failed>`, items E25 and E26); a `Display` that panics is not. The log path catches the same panic and counts it (G24).
- **Fix:** either catch the unwind in `foreign_text` and write `<display panicked>`, or state in the docs of `report`, `Debug` and the conversions that a panic in a foreign `Display` passes through. Add a test for whichever is chosen.

### D4 (minor) — invisible format characters outside the escape list pass into log lines and error texts

- **Ran:** `error::echo` and a text and a JSON log line, one character each. Passed raw: U+0600, U+06DD, U+070F, U+08E2 (Arabic and Syriac format marks), U+110BD, U+13430, U+1BCA0, U+1D173 (invisible format controls), U+FE0F and U+E0100 (variation selectors), U+FFFC, U+2800 (blank Braille), U+00A0, U+2000, U+202F, U+205F, U+3000 (spaces that are not U+0020), and the non-characters U+FDD0 and U+FFF0. Escaped as expected: all C0 and C1 controls, U+00AD, U+061C, U+200B–U+200F, U+2028–U+202E, U+2060–U+2064, U+2066–U+206F, U+FEFF, U+FFF9–U+FFFB, U+E0000–U+E007F.
- **Effect:** no line break and no direction override gets through, so promise 7 of the plan holds as written. Two different values can still look the same on screen.
- **Fix:** add the rest of Unicode category Cf (U+0600–U+0605, U+06DD, U+070F, U+0890–U+0891, U+08E2, U+110BD, U+110CD, U+13430–U+1343F, U+1BCA0–U+1BCA3, U+1D173–U+1D17A) and the variation selectors to `is_unsafe_char`, or list them in the docs as passed through.

### D5 (minor) — the text sink can print a visible secret under a key that reads `pass_word`

- **Ran:** fields with the keys `pass\tword`, `pass/word`, `pass:word` and string values, through `MemorySink::text()`: output `pass_word=S8 pass_word_2=S9 pass_word_3=S10`. The keys `pass word`, `pass_word`, `pass-word`, `p.a.s.s.w.o.r.d` are hidden. Also not hidden: `pass\u{200b}word`, `pa\u{ad}ssword`, `pаssword` with a Cyrillic `а`, `ｐassword` with a full-width `p`.
- **Cause:** redaction folds away only `_ - . space` from the raw key; the text sink then writes every other byte as `_`.
- **Fix:** decide redaction on the cleaned key as well (the key as the text sink prints it), so that what reads as a hidden word is hidden.

### D6 (minor) — the two "1,024 interrupts" limits differ by one

- **Ran (log):** a writer that answers `Interrupted` 1,023 times and then takes the line: the line is written. 1,024 times: the line is lost and `write_errors` goes up by 1.
- **Read in the code (random):** `read_full` tests `interrupts >= 1024` before it adds one, so 1,024 interrupts in a row are borne and the 1,025th is the error. `limits.rs` says the two are "the same number".
- **Fix:** make both loops count the same way and pin the exact count in both tests.

### D7 (minor) — `Crockford` presets with `decode_padding(Required)` or `(Optional)` read `=` padding

- **Ran:** `CROCKFORD.decode_padding(Padding::Optional).decode("M0======")` gives `Ok([160])`; `CROCKFORD.decode_padding(Padding::Required)` refuses its own output `CSQPYRK1E8` with `invalid_padding`. Crockford base32 has no padding.
- **Fix:** make `decode_padding` a no-op for the Crockford alphabet, or document the two cases beside the table that the fix record of wave 1 added.

Known from the wave 2 review and not repeated here: after `fork`, parent and child give the same monotonic ULID (C1 of `wave2-ids.md`). I could not run a fork from safe Rust.

## 3. Weak tests

| Item | Test | Why it is weak | Assertion to add |
|---|---|---|---|
| S8 | `wiping_a_string_zeroes_its_whole_buffer` | With `String::wipe` changed to only clear the string, the test passes, and so does the whole suite. The test reads the buffer back through `resize(capacity, 0)`, which writes the zeros itself. | Unit-test the private step that zeroes the taken bytes before they are cleared (assert on the full-length vector), or drop the claim from the test name. |
| S7 | `wiping_a_vector_zeroes_its_whole_buffer` | Same read-back through `resize`; the mutations of the vector wipe are caught only by the unit test in `src/secret.rs`. | As S8. |
| S11 | `a_clone_is_an_independent_secret` | "Drop does not wipe" passes it. Caught only by `a_type_of_your_own_can_be_a_secret` and a unit test. | Name those two tests S11, or assert the wipe count after dropping one clone. |
| R1 | `an_empty_buffer_still_checks_the_source`, `empty_requests_succeed_and_check_the_source` | With `bytes(0)` or `array::<0>()` changed to skip the source, the whole suite passes: the source always works on the test machine. | Run the public calls in a child process with no free descriptor (see R29 below) and assert `xbase.random.unavailable` for `fill(&mut [])`, `bytes(0)`, `array::<0>()`, `token(0)`, `shuffle(&mut [])`, `choose(&[])`. |
| R20 | `interrupted_forever_is_an_error`, `interrupted_reads_are_retried` | "The interrupt count is not reset after a good read" passes them. Caught by the unit test `the_interrupt_count_is_for_reads_in_a_row`. | Name that unit test R20. |
| U25 | `parse_bytes_with_invalid_utf8` | `parse_bytes` changed to take the 32-digit form passes it and `the_traits_parse_like_parse`. Caught by `lengths`, `lenient_forms` and the property tests. | `assert_length(parse_bytes(simple))`, and the same for the URN and brace forms. |
| U23 | `text_that_is_not_ascii` | For the 36-byte text of full-width digits only `is_err()` is asserted. The real code is `invalid_format`, not the `invalid_char` of the catalogue (U39 explains why). | Assert `invalid_format`; correct the wording of U23. |
| C11 | `white_space_is_skipped_by_name` | For vertical tab, form feed, U+00A0, U+2028, NUL and U+0085 in white-space mode only `is_err()` is asserted. | Assert `invalid_char` with the position. |
| G1 | `logging_is_off_until_it_is_turned_on` | With the start value of the fast level changed to `Trace`, `enabled(Error)` is true in a fresh process and the whole suite passes: other tests in the same program have already set and cleared a logger. | A test program of its own with this one test, or a child process, that asserts `!enabled(level)` before anything else is called. |
| G13 | `keys_are_kept_escaped_and_cut`, `keys_are_cleaned_and_cut` | A key cap of 65 passes them (63 fails). Caught by `a_renamed_key_stays_inside_64_bytes`. | Assert the exact key length 64 for a 65-byte and a 100-byte key in both sinks. |
| G19 | `the_common_value_types_are_accepted` | `None` written as `nil` passes it; caught by tests of other items. | Assert `null` in the text and the JSON line. |
| G35 | `a_writer_that_always_fails_is_counted_and_the_caller_goes_on` | A writer that returns `Ok(0)` is not tried; with the `Ok(0)` arm removed, the named tests pass and another test hangs. | See G73 below. |
| G27 | `telling_keys_are_redacted_for_every_kind_of_value` | The words `passwd` and `credential` are not in it; caught by `every_word_of_the_list_hides_in_any_case_and_any_place`. | Name that test G27. |

The 12 weak items of the summary are S8, S11, R1, R20, U23, U25, C11, G1, G13, G19, G27 and G35. S7 is counted strong, because a unit test that names it catches the mutations; its row is here for the read-back through `resize`.

## 4. Missing tests

Proposed IDs continue each list.

| ID | Input | Required result |
|---|---|---|
| E32 | `Error` with a cause whose `Display` panics; call `report()`, `{:?}`, `to_string()` | Whatever D3 decides: `<display panicked>` and no panic, or the documented pass-through. |
| E33 | `format!("{:>20}", error)`, `{:.2}`, the same for `ErrorKind` | Pinned. Today: width and precision are ignored (`[msg]`, `[not_found]`). |
| E34 | A 1,000,000-byte `String` as message | Pinned. Today: `Display` gives 1,000,000 bytes, no cap. |
| E35 | `echo` of 120 line feeds | Pinned. Today: 240 characters out (the cap counts input characters). |
| S15 | `Wipe` on `String` and `Vec<u8>` | The zeroing is observed by a test that would fail without it (see S8 above). |
| C16 | `CROCKFORD.decode_padding(Optional).decode("M0======")`, `CROCKFORD.decode_padding(Required).decode("CR")` | Whatever D7 decides. |
| R28 | `shuffle(&mut [(); usize::MAX])`, `choose(&[(); usize::MAX])` | Both return at once; `shuffle` is `Ok(())`. |
| R29 | Child process with a limit of 3 open files: `ready`, `u64`, `fill(&mut [])`, `bytes(0)`, `token(0)`, `shuffle(&mut [])`, `choose(&[])`, `Uuid::v4`, `Uuid::v7`, `Ulid::new`, `Ulid::monotonic` | Each `Err(xbase.random.unavailable)`, kind `Unavailable`, cause "Too many open files"; no panic. (Ran: exactly this result.) |
| R30 | Child process started with standard input, output and error closed | All calls `Ok`; a log line to standard error is not counted as a write error. (Ran: so.) |
| R31 | `bytes(isize::MAX as usize + 1)` | `Err(xbase.alloc.failed)`, attribute `bytes`. (Ran: so.) |
| U46 | `Uuid::parse_bytes` of the simple, URN and brace forms | `invalid_length`. |
| L26 | `UlidGenerator`: `next_from_parts(2^48 − 1, 2^80 − 1)`, then any later call with any time | `Err(xbase.ulid.exhausted)` every time; state unchanged. (Ran: so.) |
| G72 | Fresh process, nothing called: `enabled(level)` for the five levels | false. |
| G73 | Writer whose `write` returns `Ok(0)` | The call returns; `write_errors` +1; no loop. (Ran: so.) |
| G74 | Writer whose `write` returns `Ok(len + 10)`; writer that returns `WouldBlock` | No panic; the first is taken as written, the second counts one write error. (Ran: so.) |
| G75 | A `Sink` that forwards with `Logger::log` to a second logger | Pinned. Today: the inner record is dropped, `reentrant_dropped` +1. Forwarding with `Sink::write` works. |
| G76 | `max_value_bytes(65536)` with values of 65,400, 65,450 and 65,536 bytes | Whatever D2 decides. |
| G77 | The characters of D4 in message, value, key and target | Whatever D4 decides. |
| G78 | Keys `pass\tword`, `pass/word`, `pass\u{200b}word` in the text sink | Whatever D5 decides. |
| G79 | `Level` with `{:>7}` and `{:<7}` | `   WARN` and `WARN   `. (Ran: so.) |
| G80 | Writer that answers `Interrupted` 1,023 times, then 1,024 times | First: line written. Second: one write error. (Ran: so.) The same pair for the random reader, see D6. |
| G81 | Clock values: 1 ns before 1970, 2016-12-31T23:59:60 given as 1,483,228,800 s, 10,000-01-01, year −1 | `1969-12-31T23:59:59.999Z`, `2017-01-01T00:00:00.000Z`, `9999-12-31T23:59:59.999Z`, `0000-01-01T00:00:00.000Z`. (Ran: so.) |

## 5. Tables

### 5.1 Part 1: every catalogue item

"Strong (read, not mutated)" means: the named tests exist and hold assertions; no mutation was run for the item. A mutation line "caught" means a test that names the item failed (or the test process ended abnormally, or hung) with the change in place.

| Item | Tests that name it | Verdict | Mutations tried and result |
|---|---|---|---|
| E1 | `a_static_message_is_borrowed`, `a_static_message_is_kept_as_it_is`, `the_short_constructors_set_the_kind` | strong (read, not mutated) | none |
| E2 | `an_empty_message_is_allowed` | strong | error: empty message still prints separator → caught |
| E3 | `a_long_bad_code_is_cut_on_a_character_border`, `valid_and_invalid_codes` | strong | code: max 64 -> accepts 65 (>) → caught; code: one segment allowed → caught; code: digit may start a segment → caught; code: upper case allowed → caught (+1 more, all caught) |
| E4 | `a_code_of_64_bytes_is_valid` | strong | code: max 64 -> accepts 65 (>) → caught; code: 64-byte code refused (>=) → caught |
| E5 | `frames_past_the_cap_use_no_memory`, `context_frames_are_capped_at_32` | strong | error: context cap 32 -> 33 (<=) → caught; error: context cap 32 -> 31 → caught; error: dropped contexts not counted → caught |
| E6 | `attribute_values_convert_from_plain_types`, `attributes_are_capped_at_16` | strong | error: attr cap 16 -> 17 → caught; error: attr cap 16 -> 15 → caught; error: same key twice keeps the first → caught |
| E7 | `position_is_the_unsigned_attribute` | strong | error: position() also for I64 → caught |
| E8 | `a_second_source_replaces_the_first` | strong (read, not mutated) | none |
| E9 | `a_chain_of_five_causes` | strong | report: chain cap 32 -> 31 → caught; error: report cause prefix changed → caught |
| E10 | `a_cause_loop_stops_after_32_steps` | strong | report: chain cap 32 -> 33 → caught; report: chain cap 32 -> 31 → caught |
| E11 | `find_source_looks_32_causes_deep` | strong | report: chain cap 32 -> 33 → caught; report: chain cap 32 -> 31 → caught |
| E12 | `every_hostile_character_is_escaped`, `random_text_prints_as_one_safe_line`, `unsafe_characters_are_escaped_when_printed` (+2) | strong | echo: not escaped → caught; escape: U+202E not unsafe → caught; escape: U+2028 not unsafe → caught; escape: U+00AD soft hyphen not unsafe → caught (+3 more, all caught) |
| E13 | `a_failed_main_prints_the_report`, `the_debug_form` | strong | error: report cause prefix changed → caught |
| E14 | `a_clone_shares_the_cause`, `a_clone_is_equal_in_every_part` | strong (read, not mutated) | none |
| E15 | `the_types_are_send_and_sync` | strong (read, not mutated) | none |
| E16 | `error_is_one_pointer_wide`, `an_error_is_one_pointer_wide` | strong (read, not mutated) | none |
| E17 | `io_errors_map_by_their_kind` | strong | convert: io TimedOut -> Io → caught; convert: io InvalidData -> InvalidArgument → caught; convert: io Unsupported -> Io → caught; convert: io OutOfMemory -> Io → caught |
| E18 | `a_from_utf8_error_drops_the_bytes` | strong | convert: FromUtf8Error keeps the bytes (from_std direct) → caught |
| E19 | `the_question_mark_converts_std_errors` | strong | convert: ParseIntError kind Other → caught; convert: SystemTimeError kind InvalidInput → caught; convert: TryFromIntError code std.parse_int → caught; convert: fmt::Error kind Internal → caught (+5 more, all caught) |
| E20 | `context_on_a_result` | strong (read, not mutated) | none |
| E21 | `the_names_of_the_kinds_are_pinned` | strong | error: Timeout kind text changed → caught |
| E22 | `echo_cuts_and_escapes` | strong | echo: cap 120 -> 121 → caught; echo: cap 120 -> 119 → caught; echo: not escaped → caught |
| E23 | `every_code_has_its_pinned_text`, `every_code_is_valid_and_unique`, `the_codes_that_exist_today_carry_their_kind` (+1) | strong (read, not mutated) | none |
| E24 | `an_error_goes_into_a_boxed_std_error` | strong (read, not mutated) | none |
| E25 | `converting_an_io_error_whose_display_fails_does_not_panic`, `the_text_taken_from_a_std_error_is_capped` | strong | report: foreign text cap 8192 -> 8193 → caught; report: display-failed mark dropped → caught |
| E26 | `the_report_of_a_cause_whose_display_fails_does_not_panic` | strong | report: display-failed mark dropped → caught |
| E27 | `a_chain_at_the_depth_cap_is_whole`, `a_chain_of_a_million_does_not_overflow_the_stack` | strong | cause depth cut 1024 -> never → caught |
| E28 | `a_report_line_of_random_data_reads_back_as_what_it_is`, `the_report_cannot_be_forged_from_data` | strong | report: '=' no longer forces quotes → caught |
| E29 | `a_converted_std_error_prints_its_text_once` | strong (read, not mutated) | none |
| E30 | `empty_context_frames_are_printed_as_they_are` | strong | error: empty message still prints separator → caught |
| E31 | `every_swept_character_is_safe_in_an_error_text` | strong | escape: U+202E not unsafe → caught; escape: DEL not unsafe → caught; escape: U+00AD soft hyphen not unsafe → caught; escape: U+3164 hangul filler not unsafe → caught (+1 more, all caught) |
| S1 | `two_empty_slices_are_equal` | strong | ct: always true for equal length → caught |
| S2 | `different_lengths_are_not_equal` | strong | ct: length check removed → caught |
| S3 | `equal_slices_are_equal` | strong | ct: always true for equal length → caught |
| S4 | `ct_eq_agrees_with_plain_equality`, `one_different_bit_is_found` | strong | ct: compares all but last byte → caught; ct: skips first byte → caught; ct: acc uses AND-ish (only low 7 bits) → caught; ct: always true for equal length → caught |
| S5 | `debug_is_always_the_fixed_text` | strong | secret: Debug shows inner length → caught; secret: pretty Debug differs → caught |
| S6 | `a_struct_that_holds_a_secret_does_not_show_it` | strong | secret: Debug shows inner length → caught |
| S7 | `the_whole_capacity_is_zeroed_in_place`, `wiping_a_vector_zeroes_its_whole_buffer` | strong | secret: vec wipe zeroes len only (not capacity) → caught; secret: vec wipe leaves vec non-empty → caught; secret: Box<[u8]> wipe no-op → caught; secret: drop does not wipe → NOT caught by the named tests (caught by other tests) |
| S8 | `wiping_a_string_zeroes_its_whole_buffer` | weak | secret: string wipe only clears → NOT caught by the named tests (survives the whole suite) |
| S9 | `wiping_something_empty_does_nothing` | strong | secret: vec wipe leaves vec non-empty → caught |
| S10 | `wiping_arrays_and_integers_gives_zero` | strong | secret: array wipe no-op → caught; secret: u64 wipe no-op (4th int impl) → caught; secret: u128 wipe no-op → caught; secret: Box<[u8]> wipe no-op → caught |
| S11 | `a_clone_is_an_independent_secret` | weak | secret: drop does not wipe → NOT caught by the named tests (caught by other tests) |
| S12 | `secrets_compare_in_constant_time` | strong | secret: eq_ct compares lengths only → caught |
| S13 | `a_secret_as_a_log_value_is_redacted` | strong | log: redacted token text changed → caught |
| S14 | `wipe`, `a_secret_has_no_display_and_no_comparison` | strong (read, not mutated) | none |
| H1 | `empty_in_empty_out` | strong | hex: encode upper step for LOWER → caught |
| H2 | `rfc_4648_base16_vectors` | strong | hex: encode upper step for LOWER → caught |
| H3 | `all_256_byte_values_round_trip` | strong | hex: encode upper step for LOWER → caught |
| H4 | `odd_length_is_an_error` | strong | hex: odd length check removed in decode_text → caught; code swap: hex odd_length -> invalid_char code → caught |
| H5 | `bad_character_positions_and_the_character_rule_first`, `odd_length_is_an_error`, `two_rules_broken_at_once` | strong | hex: order swapped (length before char) → caught; hex: position off by one → caught; hex: value_of also accepts whitespace as zero → caught; code swap: hex invalid_char -> odd_length code → caught |
| H6 | `characters_next_to_the_ranges_are_invalid` | strong | hex: accepts 'g' (range a..g) → caught; hex: accepts '@' (range @..F) → caught; hex: accepts ':' (range 0..:) → caught; code swap: hex invalid_char -> odd_length code → caught |
| H7 | `no_prefix` | strong | hex: accepts ':' (range 0..:) → caught; hex: position off by one → caught; code swap: hex invalid_char -> odd_length code → caught |
| H8 | `non_ascii_input` | strong | hex: order swapped (length before char) → caught; code swap: hex invalid_char -> odd_length code → caught |
| H9 | `case_rules_of_the_presets` | strong | hex: LOWER reads upper → caught; hex: position off by one → caught; code swap: hex invalid_char -> odd_length code → caught |
| H10 | `encode_into_buffer_sizes` | strong | codec: encode buffer_too_small swaps needed/got → caught; code swap: buffer_too_small -> too_long → caught |
| H11 | `decode_into_buffer_sizes_and_zeroing` | strong | codec: decode_into does not zero on error → caught; codec: decode_into too-small check off by one (>=) → caught; code swap: buffer_too_small -> too_long → caught |
| H12 | `encoded_len_limits` | strong | hex: encoded_len wraps instead of error → caught; code swap: too_long -> buffer_too_small → caught; kind swap: too_long LimitExceeded -> InvalidArgument → caught |
| H13 | `decoded_len_rules` | strong | hex: decoded_len accepts odd → caught; code swap: hex odd_length -> invalid_char code → caught |
| H14 | `display_prints_lower_case_and_ignores_width` | strong | hex: display writes upper → caught; hex: display honours width via pad (rule says ignored) → caught |
| H15 | `one_mebibyte_round_trips` | strong (read, not mutated) | none |
| H16 | `control_characters_and_white_space_are_invalid` | strong | hex: order swapped (length before char) → caught; hex: decode ignores whitespace chars (treated as 0) → caught; hex: value_of also accepts whitespace as zero → caught; code swap: hex invalid_char -> odd_length code → caught |
| B1 | `rfc_4648_base64_vectors` | strong | b64: encode lower-case offset wrong → caught; b64: encode writes padding for NO_PAD 1-byte tail → caught |
| B2 | `the_two_alphabets_differ_in_the_last_two_symbols` | strong | b64: url-safe last symbols swapped → caught |
| B3 | `empty_text_is_empty_bytes` | strong | b64: encode lower-case offset wrong → caught |
| B4 | `one_more_than_a_multiple_of_four_is_an_invalid_length` | strong | b64: length mod 4 == 1 check removed → caught; code swap: b64 invalid_length -> invalid_padding → caught |
| B5 | `missing_and_forbidden_padding` | strong | b64: Required accepts missing padding → caught; b64: Forbidden accepts padding → caught; code swap: b64 invalid_padding -> invalid_length → caught |
| B6 | `two_rules_broken_at_once`, `wrong_padding_counts` | strong | b64: padding of 1 accepted for 2 data chars → caught; code swap: b64 invalid_length -> invalid_padding → caught; code swap: b64 invalid_padding -> invalid_length → caught |
| B7 | `padding_in_the_middle_is_an_invalid_character`, `two_rules_broken_at_once` | strong | b64: char position off by one → caught; code swap: b64 invalid_char -> invalid_length → caught |
| B8 | `every_two_and_three_character_tail`, `trailing_bits_must_be_zero` | strong | b64: trailing bits check removed → caught; b64: trailing bits only checks 2-char tail → caught; code swap: b64 trailing_bits -> invalid_padding → caught |
| B9 | `the_other_alphabet_is_refused` | strong | b64: standard also reads '-' as 62 → caught; b64: char position off by one → caught; code swap: b64 invalid_char -> invalid_length → caught |
| B10 | `one_more_than_a_multiple_of_four_is_an_invalid_length`, `two_rules_broken_at_once`, `white_space_is_refused_unless_asked_for` | strong | b64: whitespace set includes vertical tab → caught; b64: whitespace set lacks tab → caught; b64: whitespace skipped even when option off → caught; b64: char position off by one → caught (+1 more, all caught) |
| B11 | `optional_padding` | strong | b64: padding of 1 accepted for 2 data chars → caught; b64: Optional accepts wrong-length padding → caught; code swap: b64 invalid_padding -> invalid_length → caught |
| B12 | `every_byte_value_at_every_place_of_a_block` | strong | b64: standard also reads '-' as 62 → caught; b64: bytes >= 0x80 masked to 7 bits before lookup → caught |
| B13 | `high_bytes_and_control_bytes_are_invalid` | strong | b64: char position off by one → caught; b64: bytes >= 0x80 masked to 7 bits before lookup → caught; code swap: b64 invalid_char -> invalid_length → caught |
| B14 | `round_trip_for_every_length_up_to_300` | strong | b64: encode lower-case offset wrong → caught; b64: encode writes padding for NO_PAD 1-byte tail → caught |
| B15 | `encoded_len_values_and_limits` | strong | code swap: too_long -> buffer_too_small → caught; kind swap: too_long LimitExceeded -> InvalidArgument → caught |
| B16 | `decoded_len_max_is_always_enough` | strong | b64: decoded_len_max too small for 2-char tail → caught |
| B17 | `into_buffers` | strong | codec: encode buffer_too_small swaps needed/got → caught; codec: decode_into does not zero on error → caught; codec: decode_into too-small check off by one (>=) → caught; code swap: buffer_too_small -> too_long → caught |
| B18 | `eight_mebibytes_round_trip`, `sixty_four_mebibytes_round_trip` | strong (read, not mutated); the 64 MiB case is `#[ignore]` | none |
| B19 | `every_kind_of_input_is_taken` | strong (read, not mutated) | none |
| B20 | `an_error_never_holds_the_input` | strong | b64: error carries the bad character → caught |
| C1 | `empty_input_is_empty_output_for_every_preset`, `input_types_agree`, `rfc_4648_vectors` | strong | b32: Required accepts no padding → caught; b32: Forbidden accepts padding → caught |
| C2 | `impossible_lengths_fail_in_every_padding_mode`, `unpadded_lengths` | strong | b32: length mod 8 in {1,3,6} check: 6 allowed → caught; b32: length check removed → caught; code swap: b32 invalid_length -> invalid_padding → caught |
| C3 | `optional_padding`, `order_of_checks`, `padding_counts` (+1) | strong | b32: padding count rule loosened (rest+pad<=8) → caught; b32: padding accepted after rest 0/odd → caught; b32: Required accepts no padding → caught; b32: Forbidden accepts padding → caught (+1 more, all caught) |
| C4 | `trailing_bits`, `trailing_bits_for_every_final_symbol` | strong | b32: trailing bits unchecked → caught; code swap: b32 trailing_bits -> invalid_padding → caught |
| C5 | `lower_case`, `presets_and_options_are_plain_values` | strong | b32: lower case always folded → caught; b32: ignore_case has no effect → caught; b32: position off by one (fix) → caught; code swap: b32 invalid_char -> invalid_length → caught |
| C6 | `symbols_of_the_other_alphabet` | strong | b32: position off by one (fix) → caught; code swap: b32 invalid_char -> invalid_length → caught |
| C7 | `crockford_vectors` | strong (read, not mutated) | none |
| C8 | `crockford_reads_as_people_write`, `crockford_with_a_padding_rule_set_by_name`, `errors_never_carry_the_input` | strong | b32: crockford I maps to 0 → caught; b32: crockford O alias removed → caught; b32: crockford reads '=' padding with Forbidden → caught; b32: position off by one (fix) → caught (+2 more, all caught) |
| C9 | `crockford_strict_reads_the_32_symbols_only` | strong | b32: lower case always folded → caught; b32: crockford strict reads look-alikes → caught; code swap: b32 invalid_char -> invalid_length → caught |
| C10 | `crockford_length_and_trailing_bit_rules`, `trailing_bits_for_every_final_symbol` | strong | b32: trailing bits unchecked → caught; b32: crockford reads '=' padding with Forbidden → caught; code swap: b32 trailing_bits -> invalid_padding → caught |
| C11 | `white_space_is_refused_by_default`, `white_space_is_skipped_by_name` | weak (read: `is_err()` only for vertical tab, form feed, U+00A0, U+2028, NUL) | b64: whitespace set includes vertical tab → caught; b64: whitespace set lacks tab → caught; b32: whitespace skipped without option → caught; b32: position off by one (fix) → caught (+1 more, all caught) |
| C12 | `bytes_that_are_not_text`, `every_byte_at_every_block_position`, `every_byte_at_every_block_position_crockford_lenient` | strong | b32: crockford look-alike L maps to 0 → caught |
| C13 | `one_mebibyte_round_trips`, `round_trip_for_every_length` | strong | b32: encoded_len unpadded tail for 3 bytes = 6 → caught |
| C14 | `decoded_len_max_values`, `encoded_len_values` | strong | b32: encoded_len unpadded tail for 3 bytes = 6 → caught; b32: encoded_len overflow wraps → caught; code swap: too_long -> buffer_too_small → caught; kind swap: too_long LimitExceeded -> InvalidArgument → caught |
| C15 | `decode_into_buffers`, `decode_into_zeroes_the_buffer_on_every_error`, `encode_into_buffers` | strong | codec: encode buffer_too_small swaps needed/got → caught; codec: decode_into does not zero on error → caught; codec: decode_into too-small check off by one (>=) → caught; code swap: buffer_too_small -> too_long → caught |
| R1 | `an_empty_buffer_still_checks_the_source`, `empty_requests_succeed_and_check_the_source` | weak | random: bytes(0) skips the source → NOT caught by the named tests (survives the whole suite); random: array::<0> skips the source → NOT caught by the named tests (survives the whole suite) |
| R2 | `fill_of_33_mib_loops_over_short_reads`, `fill_of_many_sizes` | strong (read, not mutated) | none |
| R3 | `bytes_of_zero_and_of_too_many` | strong (read, not mutated) | random: bytes(0) skips the source → NOT caught by the named tests (survives the whole suite) |
| R4 | `arrays` | strong (read, not mutated) | random: array::<0> skips the source → NOT caught by the named tests (survives the whole suite) |
| R5 | `draws_differ_and_are_not_zero` | strong (read, not mutated) | none |
| R6 | `below_one_is_zero_and_still_reads`, `below_zero_is_an_empty_range_and_reads_nothing`, `the_real_source_gives_numbers_in_range` (+2) | strong | random: below(0) returns 0 → caught; random: accept rule value <= end → caught; code swap: random empty_range -> internal → caught; kind swap: random empty_range InvalidArgument -> OutOfRange → caught |
| R7 | `between_with_fixed_bits`, `ranges_at_the_ends_of_the_type_are_exactly_uniform`, `the_real_source_gives_numbers_in_range` (+1) | strong | random: between low>high swaps silently → caught; random: between full range errors → caught; random: between excludes high (fix) → caught; code swap: random empty_range -> internal → caught (+1 more, all caught) |
| R8 | `between_i64_with_fixed_bits`, `ranges_at_the_ends_of_the_type_are_exactly_uniform`, `the_real_source_gives_numbers_in_range` (+1) | strong | random: between_i64 low>high accepted → caught; random: between_i64 excludes high → caught; code swap: random empty_range -> internal → caught; kind swap: random empty_range InvalidArgument -> OutOfRange → caught |
| R9 | `ranges_at_the_ends_of_the_type_are_exactly_uniform`, `the_accept_rule_is_exactly_uniform_up_to_2000`, `three_is_rejected_for_end_three` | strong | random: accept rule value <= end → caught; random: modulo instead of reject → caught; random: mask one bit too wide → caught |
| R10 | `the_rejection_loop_has_an_end` | strong | random: mask one bit too wide → caught; random: rejection loop bound removed (hang) → caught |
| R11 | `fifty_two_items_stay_the_same_items`, `nothing_and_one_item_stay`, `two_items_come_in_both_orders` (+2) | strong | shuffle: never moves last item (below(last)) → caught; shuffle: no-op → caught |
| R12 | `a_failed_shuffle_of_owned_items_loses_none`, `a_source_that_fails_part_of_the_way_leaves_the_same_items` | strong | shuffle: no-op → caught |
| R13 | `choose_of_nothing_is_none`, `choose_of_one_is_that_one`, `choose_of_three_sees_each` (+1) | strong | choose: empty returns Err → caught; choose: never last item → caught |
| R14 | `all_ones_give_the_largest_f64_below_one`, `the_f64_is_the_top_53_bits`, `f64_is_in_the_unit_range` | strong | random: f64 uses 54 bits (can reach 1.0+) → caught; random: f64 divides by 2^53-1 (can give 1.0) → caught |
| R15 | `the_bool_is_the_low_bit`, `bool_gives_both_values` | strong | random: bool always from bit and 1==0 inverted is fine; use byte != 0 → caught |
| R16 | `a_token_is_not_stuck_bits`, `an_empty_token_still_asks_the_source`, `every_symbol_of_each_alphabet_shows_up` (+6) | strong | token: standard alphabet instead of url-safe → caught; token: padded → caught; token_hex: upper case → caught; token: length precheck removed → caught |
| R17 | `the_check_function_on_real_files`, `verify_refuses_wrong_files`, `wrong_files_in_place_of_the_device_are_refused` | strong | os: regular file accepted (char-device check off) → caught; os: device numbers not compared → caught; os: not_a_device code changed → caught |
| R18 | `a_missing_device_is_unavailable` | strong | os: missing device code read_failed → caught; os: missing device without cause → caught |
| R19 | `end_of_file_is_an_error` | strong | os: EOF treated as success → caught; os: buffer not zeroed on error → caught; code swap: os EOF read_failed -> unavailable → caught |
| R20 | `interrupted_forever_is_an_error`, `interrupted_reads_are_retried` | weak | os: interrupt limit 1024 -> 1025 (>) → caught; os: interrupt limit 1024 -> 1023 → caught; os: interrupts not reset after progress → NOT caught by the named tests (caught by other tests); code swap: os EOF read_failed -> unavailable → caught |
| R21 | `one_byte_per_read_fills_the_buffer` | strong (read, not mutated) | os: interrupts not reset after progress → NOT caught by the named tests (caught by other tests) |
| R22 | `a_failure_after_half_the_buffer_zeroes_all_of_it` | strong | os: buffer not zeroed on error → caught; code swap: os EOF read_failed -> unavailable → caught |
| R23 | `a_kept_handle_that_cannot_be_looked_at_is_replaced`, `a_kept_handle_that_fails_its_check_is_replaced`, `a_reopen_that_fails_the_check_too_is_an_error` (+1) | strong | os: not_a_device code changed → caught |
| R24 | `eight_threads_draw_without_error_or_repeat` | strong (read, not mutated) | none |
| R25 | `ready_twice_runs_the_gate_once`, `ready_can_be_called_again_and_again` | strong | os: seed gate runs on every call → caught |
| R26 | `a_poisoned_lock_is_recovered`, `the_poisoned_lock_of_the_program_is_recovered` | strong (read, not mutated) | none |
| R27 | `every_buffer_is_zeroed_and_refused`, `empty_requests_succeed_and_check_the_source`, `every_function_that_needs_the_source_is_unsupported` | strong (read, not mutated) | none |
| U1 | `generation_is_an_error_without_a_source`, `v4_is_random_with_version_and_variant` | strong | uuid: v4 version nibble 5 → caught; uuid: with_version does not set variant → caught |
| U2 | `v4_from_bytes_sets_six_bits` | strong | uuid: v4 version nibble 5 → caught; uuid: with_version does not set variant → caught; uuid: with_version clears whole byte 6 → caught |
| U3 | `v7_from_parts_places_the_fields` | strong | v7: variant bits not set in compose → caught |
| U4 | `v7_from_parts_time_limits` | strong | clock: 48-bit limit off by one (<) → caught; clock: 48-bit limit not enforced → caught; code swap: clock too_far -> before_epoch → caught |
| U5 | `v8_from_bytes_sets_six_bits` | strong | uuid: version 8 unknown → caught; uuid: with_version does not set variant → caught; uuid: with_version clears whole byte 6 → caught |
| U6 | `a_generator_of_its_own_is_strictly_increasing`, `one_thread_is_strictly_increasing` | strong | v7: variant bits not set in compose → caught |
| U7 | `calls_in_a_known_order_give_ids_in_that_order`, `eight_threads` | strong (read, not mutated) | none |
| U8 | `same_millisecond` | strong | v7: clock back resets time (>= instead of >) → caught; v7: same ms takes fresh seed (millis >=) → caught |
| U9 | `the_clock_steps_back` | strong | v7: clock back resets time (>= instead of >) → caught |
| U10 | `more_calls_than_the_counter_has_room_for` | strong | v7: counter max 0xFFF->0xFFE → caught; v7: seed mask 12 bits → caught; v7: counter overflow keeps counter seed 0 → caught |
| U11 | `the_seed_has_eleven_bits` | strong | v7: seed mask 12 bits → caught |
| U12 | `a_failed_call_changes_nothing`, `exhausted_at_the_last_millisecond` | strong | v7: counter max 0xFFF->0xFFE → caught; v7: exhausted check off (wraps time) → caught; v7: state updated before error (started=true on too_far) → caught; code swap: uuid exhausted -> invalid_format → caught (+1 more, all caught) |
| U13 | `a_clock_failure_changes_nothing`, `clock_past_the_limit` | strong | clock: 48-bit limit off by one (<) → caught; clock: 48-bit limit not enforced → caught; clock: before-epoch gives 0 → caught; code swap: clock too_far -> before_epoch → caught (+1 more, all caught) |
| U14 | `clock_at_zero` | strong | v7: first call at ms 0 treated as same ms → caught |
| U15 | `a_random_failure_changes_nothing`, `a_failed_call_changes_nothing` | strong | v7: state updated before error (started=true on too_far) → caught |
| U16 | `a_poisoned_lock_is_recovered`, `the_real_shared_state_survives_poison` | strong (read, not mutated) | none |
| U17 | `rfc_vectors_agree_with_their_own_facts`, `rfc_vectors_parse_and_print` | strong | uuid: hyphen place 13 -> 14 → caught; uuid: hyphen at 14 in output → caught |
| U18 | `every_letter_case_is_read` | strong | uuid: to_upper gives lower → caught |
| U19 | `lengths` | strong | uuid: hyphen place 13 -> 14 → caught; uuid: strict parse accepts simple form → caught; code swap: uuid invalid_length -> invalid_format (parse) → caught |
| U20 | `a_wide_character_over_a_hyphen_place`, `hyphens_in_wrong_places` | strong | uuid: hyphen place 13 -> 14 → caught; uuid: hyphen check dropped (hyphen places skipped unchecked) → caught; uuid: digits before hyphens (order) → caught; code swap: uuid invalid_format -> invalid_length → caught |
| U21 | `a_byte_that_is_no_hex_digit` | strong | uuid: position ignores offset (lenient forms) → caught; uuid: position off by one → caught; code swap: uuid invalid_char -> invalid_format → caught |
| U22 | `no_white_space_anywhere` | strong | uuid: lenient trims whitespace → caught; uuid: strict parse trims → caught; code swap: uuid invalid_length -> invalid_format (parse) → caught |
| U23 | `a_wide_character_over_a_hyphen_place`, `text_that_is_not_ascii` | weak (read: `is_err()` only for the 36-byte wide text) | uuid: position off by one → caught; code swap: uuid invalid_length -> invalid_format (parse) → caught; code swap: uuid invalid_char -> invalid_format → caught |
| U24 | `lenient_forms`, `lenient_forms_the_catalogue_leaves_open` | strong | uuid: position ignores offset (lenient forms) → caught; uuid: urn prefix case-sensitive → caught; uuid: lone brace -> length error → caught; uuid: braces accept simple inside → caught (+2 more, all caught) |
| U25 | `parse_bytes_with_invalid_utf8` | weak | uuid: parse_bytes accepts lenient forms → NOT caught by the named tests (caught by other tests); code swap: uuid invalid_char -> invalid_format → caught |
| U26 | `from_slice_wants_16_bytes` | strong | uuid: from_slice accepts longer slices → caught; code swap: uuid from_slice invalid_length -> invalid_format → caught |
| U27 | `the_traits_parse_like_parse` | strong | uuid: strict parse accepts simple form → caught; uuid: parse_bytes accepts lenient forms → NOT caught by the named tests (caught by other tests) |
| U28 | `the_text_forms` | strong | uuid: to_urn upper-case prefix → caught; uuid: to_upper gives lower → caught; uuid: hyphen at 14 in output → caught |
| U29 | `debug_and_format_flags` | strong | uuid: Display ignores width → caught; uuid: Debug without wrapper → caught |
| U30 | `nil_and_max` | strong | uuid: variant boundary 0xDF->0xDE → caught; uuid: version ignores variant → caught; uuid: is_max false → caught |
| U31 | `variant_from_byte_8` | strong | uuid: variant boundary 0xBF->0xBE → caught; uuid: variant boundary 0xDF->0xDE → caught |
| U32 | `version_needs_the_rfc_variant` | strong | uuid: version ignores variant → caught; uuid: version 8 unknown → caught |
| U33 | `unix_millis_of_the_vectors` | strong | uuid: gregorian epoch constant off by one day of ticks → caught; uuid: v6 ticks shift 12->8 → caught; uuid: unix_millis for v8 gives Some → caught |
| U34 | `gregorian_time_borders` | strong | uuid: v1 millis rounds toward zero → caught; uuid: gregorian epoch constant off by one day of ticks → caught; uuid: v1 ticks high nibble not masked → caught |
| U35 | `fields_of_version_1_and_6` | strong | uuid: v6 ticks shift 12->8 → caught; uuid: v1 ticks high nibble not masked → caught; uuid: clock_sequence not masked → caught |
| U36 | `numbers_are_big_endian` | strong | uuid: from_u128 little-endian → caught |
| U37 | `order_is_the_order_of_bytes_and_text` | strong (read, not mutated) | none |
| U38 | `default_hash_and_eq` | strong | uuid: default is MAX → caught |
| U39 | `a_wide_character_over_a_hyphen_place` | strong | code swap: uuid invalid_format -> invalid_length → caught |
| U40 | `lenient_forms_the_catalogue_leaves_open` | strong | uuid: position ignores offset (lenient forms) → caught; uuid: braces accept simple inside → caught |
| U41 | `display_precision_cuts_like_a_str` | strong | uuid: Display ignores width → caught |
| U42 | `no_error_holds_input` | strong (read, not mutated) | none |
| U43 | `a_failed_call_changes_nothing` | strong | v7: state updated before error (started=true on too_far) → caught |
| U44 | `the_time_ran_ahead_and_the_clock_catches_up` | strong (read, not mutated) | none |
| U45 | `calls_in_a_known_order_give_ids_in_that_order` | strong (read, not mutated) | none |
| L1 | `new_does_not_count_up`, `new_has_the_time_of_the_clock_and_fresh_random_bits`, `ids_are_unique` | strong | ulid: unix_millis drops top byte → caught |
| L2 | `from_parts_at_both_ends` | strong | ulid: from_parts random limit 2^80 accepted → caught |
| L3 | `from_parts_refuses_parts_that_do_not_fit`, `numbers_never_panic` | strong | clock: 48-bit limit off by one (<) → caught; clock: 48-bit limit not enforced → caught; ulid: from_parts random limit 2^80 accepted → caught; code swap: clock too_far -> before_epoch → caught |
| L4 | `the_time_vector_of_the_reference_implementation` | strong | ulid: unix_millis drops top byte → caught |
| L5 | `the_example_of_the_spec`, `text_and_binary_round_trip` | strong | ulid: unix_millis drops top byte → caught; ulid: output lower case alphabet → caught |
| L6 | `both_cases_read_and_upper_case_is_written`, `text_round_trips_from_the_text_side` | strong | ulid: output lower case alphabet → caught |
| L7 | `wrong_lengths` | strong | ulid: length error for 26-byte multibyte (checks chars) → caught; code swap: ulid invalid_length -> invalid_char → caught; code swap: ulid invalid_char -> invalid_length → caught |
| L8 | `a_first_character_above_7_is_an_overflow`, `the_other_vectors_of_section_8_3` | strong | ulid: overflow limit first > 7 -> > 8 → caught; ulid: overflow not checked → caught; code swap: ulid overflow -> invalid_char → caught |
| L9 | `i_l_o_u_at_every_position` | strong | ulid: position off by one → caught; ulid: FromStr/parse lenient → caught; ulid: parse_bytes lenient → caught; code swap: ulid invalid_char -> invalid_length → caught |
| L10 | `lenient_first_character_and_the_order_of_the_checks` | strong | ulid: overflow not checked → caught; ulid: overflow checked before chars → caught |
| L11 | `bytes_that_are_never_symbols`, `no_error_shows_a_byte_of_the_input` | strong | ulid: position off by one → caught; code swap: ulid invalid_char -> invalid_length → caught |
| L12 | `all_32_symbols_in_both_cases_strict_and_lenient`, `every_byte_at_every_position_against_the_tables` | strong | ulid: parse_bytes lenient → caught; code swap: ulid invalid_char -> invalid_length → caught |
| L13 | `same_millisecond_adds_exactly_one`, `the_generator_with_the_real_clock_goes_up`, `the_monotonic_example_of_the_spec` (+1) | strong | ulid gen: same ms uses new random → caught; ulid gen: increments by 2 → caught |
| L14 | `a_clock_that_steps_back_keeps_the_last_time`, `generator_with_random_clocks_only_goes_up` | strong | ulid gen: same ms uses new random → caught; ulid gen: increments by 2 → caught; ulid gen: clock back uses new time → caught |
| L15 | `a_clock_that_moves_on_takes_the_new_time_and_the_given_random`, `generator_with_random_clocks_only_goes_up` | strong | ulid gen: forward clock keeps incrementing old random → caught |
| L16 | `full_random_bits_are_an_error_and_the_state_stays`, `generator_with_random_clocks_only_goes_up` | strong | ulid gen: exhausted check off by one (>) → caught; ulid gen: exhausted too early (mask-1) → caught; ulid gen: state changed on exhausted → caught; code swap: ulid exhausted -> overflow → caught (+1 more, all caught) |
| L17 | `the_carry_runs_through_the_80_bits_and_stops_there`, `generator_with_random_clocks_only_goes_up` | strong | ulid gen: exhausted too early (mask-1) → caught; ulid gen: increments by 2 → caught |
| L18 | `monotonic_from_8_threads`, `monotonic_is_in_order_across_threads`, `ids_are_unique` | strong (read, not mutated) | none |
| L19 | `times_at_the_limits` | strong | clock: 48-bit limit off by one (<) → caught; clock: 48-bit limit not enforced → caught; clock: before-epoch gives 0 → caught; code swap: clock too_far -> before_epoch → caught (+1 more, all caught) |
| L20 | `hash_and_eq_follow_the_value`, `order_bytes_and_the_way_through_uuid`, `order_of_values_is_order_of_text_and_bytes` | strong | ulid: to_bytes little-endian → caught; ulid: Ulid->Uuid byte-swapped → caught |
| L21 | `encode_into_display_and_debug_agree` | strong | ulid: Debug without wrapper → caught |
| L22 | `invalid_utf8_is_an_error_not_a_panic`, `parsers_on_mutated_text_never_panic_and_accept_only_well_formed_text`, `parsers_on_random_bytes_never_panic` | strong | ulid: parse_bytes lenient → caught; code swap: ulid invalid_char -> invalid_length → caught |
| L23 | `from_parts_checks_the_time_first` | strong | ulid: from_parts checks random first → caught |
| L24 | `argument_errors_of_the_generator_leave_the_state_alone` | strong | ulid gen: state changed on exhausted → caught |
| L25 | `display_honours_width_fill_and_precision` | strong | ulid: Display ignores width → caught |
| G1 | `a_disabled_level_does_not_evaluate_its_arguments`, `logging_is_off_until_it_is_turned_on` | weak | global: enabled compares > (off by one level) → caught; global: fresh FAST_LEVEL is Trace → NOT caught by the named tests (survives the whole suite); global: __enabled ignores exact level (always true past fast check) → caught; logger: default level Debug → NOT caught by the named tests (caught by other tests) |
| G2 | `a_filter_passes_its_level_and_above`, `levels_are_ordered` | strong | level: filter passes one level lower (>= -> >) → caught; level: Warn and Error swapped in as_str → caught; global: enabled compares > (off by one level) → caught; logger: default level Debug → NOT caught by the named tests (caught by other tests) (+1 more, all caught) |
| G3 | `a_level_error_does_not_repeat_its_input`, `levels_parse_in_any_ascii_case`, `unknown_level_names_are_errors` | strong | level: parse trims → caught; level: parse case-sensitive → caught; level: 'off' parses as Level via filter only upper → caught; level: Warn and Error swapped in as_str → caught (+1 more, all caught) |
| G4 | `set_logger_replaces_and_returns_the_old_one` | strong | global: set_logger returns None → caught; global: clear_logger leaves fast level → caught; global: set_logger does not refresh fast level → caught |
| G5 | `the_level_changes_while_eight_threads_log` | strong | global: set_level does not store into logger → caught |
| G6 | `a_sink_may_call_every_function_of_the_module_from_inside_write`, `a_sink_may_replace_the_logger_from_inside_write` | strong | guard: no re-entrancy guard → caught |
| G7 | `a_scope_gets_the_records_of_its_thread`, `scope_guards_dropped_out_of_order`, `scopes_nest_and_restore_in_order` (+2) | strong | global: scoped level ignored by __enabled → caught; global: scoped logger ignored (global first) → caught; scope: drop guard out of order removes top → caught; scope: LIVE not decremented at guard drop → caught (+1 more, all caught) |
| G8 | `a_line_break_in_the_message_stays_on_one_line`, `an_xbase_error_reads_back_as_it_was_given`, `a_line_break_in_the_message_stays_on_one_line` (+1) | strong | escape: newline escaped as unicode form → caught |
| G9 | `the_named_characters_are_unsafe`, `the_named_hostile_characters_never_reach_a_line_raw`, `every_swept_character_reads_back_from_a_json_line` (+2) | strong | escape: U+202E not unsafe → caught; escape: U+2028 not unsafe → caught; escape: DEL not unsafe → caught; escape: U+E0001 not unsafe → caught (+7 more, all caught) |
| G10 | `an_xbase_error_reads_back_as_it_was_given`, `quotes_and_backslashes_are_escaped`, `every_swept_character_reads_back_from_a_json_line` (+1) | strong | escape: quote not escaped in JSON → caught |
| G11 | `a_message_cannot_fake_a_field` | strong | log: '=' is bare in text (a=b unquoted) → caught |
| G12 | `text_values_are_bare_only_when_safe` | strong | log: '@' no longer bare in text → caught; log: '=' is bare in text (a=b unquoted) → caught |
| G13 | `keys_are_kept_escaped_and_cut`, `keys_are_cleaned_and_cut` | weak | log: key byte '=' allowed → caught; log: empty key stays empty → caught; log: key cap 64 -> 65 at the room computation → NOT caught by the named tests (caught by other tests); log: key cap 64 -> 63 → caught |
| G14 | `reserved_and_repeated_keys_are_renamed`, `reserved_and_repeated_keys_are_renamed` | strong | log: reserved key 'msg' not renamed → caught; log: duplicate keys not renamed → caught |
| G15 | `no_line_has_a_key_twice`, `every_swept_character_reads_back_from_a_json_line` | strong | log: duplicate keys not renamed → caught; escape: quote not escaped in JSON → caught |
| G16 | `text_outside_the_basic_plane_is_passed_through`, `text_outside_the_basic_plane_is_passed_through` | strong | escape: emoji range treated unsafe → caught |
| G17 | `numbers_are_json_numbers`, `numbers_are_printed_whole` | strong | log: f64 uses Display not shortest Debug → caught |
| G18 | `floats_that_are_not_numbers_are_strings`, `floats_that_are_not_numbers_are_bare_words` | strong (read, not mutated) | none |
| G19 | `an_f32_is_a_number_in_its_own_shortest_form`, `the_common_value_types_are_accepted`, `an_f32_is_printed_in_its_own_shortest_form` | weak | log: Null written as empty string token → NOT caught by the named tests (caught by other tests) |
| G20 | `bytes_are_cut_between_two_bytes`, `bytes_are_lower_case_hex`, `bytes_are_lower_case_hex` | strong | log: cut mark changed → caught |
| G21 | `an_error_is_an_object`, `an_xbase_error_reads_back_as_it_was_given`, `an_error_is_its_messages_joined` (+1) | strong | log: error cause chain cap 32 -> 33 → caught |
| G22 | `a_value_that_fails_to_print_is_marked_and_the_record_is_written`, `a_value_that_fails_to_print_is_marked_and_the_record_is_written` | strong | log: format error mark changed → caught |
| G23 | `a_display_value_of_a_gibibyte_is_stopped_at_the_cap` | strong (read, not mutated) | none |
| G24 | `a_message_that_panics_drops_only_its_record`, `a_display_that_panics_is_counted_once` | strong | global: sink panic counted as write error → caught; logger: write outcome not counted → caught; guard: busy flag not reset after a record → caught |
| G25 | `a_message_that_logs_loses_only_the_inner_record`, `a_display_that_logs_is_counted_once` | strong | global: reentrant not counted → caught; guard: busy flag not reset after a record → caught; guard: no re-entrancy guard → caught |
| G26 | `a_secret_is_redacted_under_any_key` | strong | log: redacted token text changed → caught |
| G27 | `telling_keys_are_redacted_for_every_kind_of_value` | weak | redact: case-sensitive (no lowercase fold) → caught; redact: '-' not folded away → caught; redact: exact match instead of contains → caught; log: redacted token text changed → caught |
| G28 | `the_default_list_can_be_turned_off` | strong | redact: defaults always on → caught |
| G29 | `words_can_be_added_to_the_list` | strong | redact: extra words ignored → caught; redact: exact match instead of contains → caught |
| G30 | `the_message_is_not_scanned` | strong (read, not mutated) | none |
| G31 | `a_message_is_whole_up_to_8192_bytes_and_cut_past_that` | strong | log: cut mark changed → caught |
| G32 | `sixty_four_fields_are_written_and_more_are_counted` | strong | log: field cap 64 -> 65 → caught; log: field cap 64 -> 63 → caught |
| G33 | `a_record_longer_than_a_line_loses_whole_fields` | strong | log: field that does not fit ends the record (break) → caught; log: line limit check off (field kept past FIELD_LIMIT) → caught |
| G34 | `the_value_cap_is_held_to_its_limits`, `a_value_cap_of_zero_and_one_past_any_limit` | strong | log: max_value_bytes clamp removed → caught; log: max_value_bytes clamp to 65535 → caught; log: cut mark changed → caught |
| G35 | `a_writer_that_always_fails_is_counted_and_the_caller_goes_on` | weak | log: Ok(0) from writer loops → NOT caught by the named tests (another test hangs); global: stats write_errors reads panics counter → caught; logger: write outcome not counted → caught |
| G36 | `a_writer_that_takes_one_byte_at_a_time_gets_the_whole_line` | strong | log: interrupt limit 1024 -> 1025 (>) → caught; log: interrupt limit 1024 -> 1023 → caught; log: Ok(0) from writer loops → NOT caught by the named tests (another test hangs) |
| G37 | `a_writer_that_panics_is_caught_and_the_next_record_is_written` | strong | global: sink panic counted as write error → caught; guard: busy flag not reset after a record → caught |
| G38 | `a_sink_that_returns_an_error_is_counted`, `a_sink_that_fails_or_logs_is_counted_once` | strong | global: stats write_errors reads panics counter → caught; logger: write outcome not counted → caught |
| G39 | `a_sink_that_logs_is_stopped`, `a_sink_that_fails_or_logs_is_counted_once` | strong | global: reentrant not counted → caught; guard: no re-entrancy guard → caught |
| G40 | `lines_of_eight_threads_never_mix` | strong (read, not mutated) | none |
| G41 | `a_flush_that_fails_is_swallowed_and_counted`, `flush_and_the_flush_guard` | strong | global: flush() does nothing → caught; global: FlushGuard drop does nothing → caught; logger: flush errors not counted → caught |
| G42 | `a_memory_sink_keeps_the_newest_10_000_lines`, `lines_of_eight_threads_never_mix` | strong | memory sink: cap 10000 -> 10001 (>) → caught; memory sink: drops newest not oldest → caught |
| G43 | `logging_from_a_thread_local_destructor` | strong | global: Gone not counted → caught |
| G44 | `empty_parts_are_fine`, `empty_parts_reach_the_sink` | strong | log: empty key stays empty → caught |
| G45 | `exact_values`, `exact_values_from_system_time` | strong | civil: before-epoch millis rounds wrong (no -1 s) → caught; civil: leap rule drops the 100-year term → caught |
| G46 | `out_of_range_times_are_clamped` | strong | civil: year clamp 9999 -> 10000 → caught; civil: negative-year clamp to AFTER → caught |
| G47 | `every_400_year_border`, `every_day_matches_a_slow_counter`, `every_day_of_the_years_0_to_9999_matches_a_slow_counter` | strong | civil: leap rule drops the 100-year term → caught |
| G48 | `milliseconds_are_cut_not_rounded` | strong | civil: before-epoch millis rounds wrong (no -1 s) → caught |
| G49 | `without_timestamps_there_is_no_ts`, `without_timestamps_the_line_starts_with_the_level` | strong | log: timestamps always written → caught |
| G50 | `a_fixed_clock_gives_the_time_of_the_line`, `a_fixed_clock_gives_the_time_of_the_line` | strong | error: time_of ignores the given clock → caught |
| G51 | `zero_one_and_many_fields` | strong (read, not mutated) | none |
| G52 | `the_target` | strong | macros: default target is file!() → caught |
| G53 | `local_variables_with_the_names_the_macros_use`, `the_macros_do_not_mind_a_caller_that_shadows_std_names`, `the_macros_need_no_imports_and_do_not_mind_local_names` | strong (read, not mutated) | none |
| G54 | `nothing_is_moved`, `value_expressions_may_borrow_temporaries` | strong (read, not mutated) | none |
| G55 | `the_message_is_any_display_value` | strong (read, not mutated) | none |
| G56 | `local_variables_with_the_names_the_macros_use`, `the_macros_need_no_imports_and_do_not_mind_local_names` | strong (read, not mutated) | none |
| G57 | `field_names` | strong | global: __key keeps r# → caught |
| G58 | `a_scoped_level_decides_what_the_macros_evaluate`, `a_thread_without_any_logger_evaluates_nothing` | strong | global: enabled compares > (off by one level) → caught; global: __enabled ignores exact level (always true past fast check) → caught; global: scoped level ignored by __enabled → caught |
| G59 | `a_sink_that_fails_when_dropped_does_not_reach_the_caller` | strong (read, not mutated) | none |
| G60 | `a_leaked_scope_guard_does_no_harm`, `logging_from_a_thread_local_destructor` | strong | global: Gone not counted → caught; scope: thread exit does not release LIVE → caught |
| G61 | `a_sink_may_call_every_function_of_the_module_from_inside_write`, `flush_and_the_flush_guard` | strong | global: flush() does nothing → caught; global: FlushGuard drop does nothing → caught |
| G62 | `the_level_of_the_program_is_the_level_of_its_logger` | strong | global: __enabled ignores exact level (always true past fast check) → caught; global: clear_logger leaves fast level → caught; global: set_logger does not refresh fast level → caught; global: set_level does not store into logger → caught |
| G63 | `a_panic_payload_that_panics_when_dropped_is_caught_in_every_path`, `a_sink_that_panics_when_dropped_is_caught_wherever_xbase_drops_it`, `an_error_that_panics_when_dropped_does_not_get_out_of_a_log_call` | strong | global: sink panic counted as write error → caught |
| G64 | `a_writer_that_is_interrupted_for_ever_does_not_hold_the_log_call`, `interrupted_writes_in_the_middle_of_a_line_are_retried` | strong | log: interrupt limit 1024 -> 1025 (>) → caught; log: interrupt limit 1024 -> 1023 → caught |
| G65 | `later_fields_survive_hostile_earlier_values`, `the_count_of_dropped_fields_always_fits`, `the_message_cap_counts_bytes_after_escaping` (+1) | strong | log: field that does not fit ends the record (break) → caught |
| G66 | `an_f32_is_a_number_in_its_own_shortest_form`, `an_f32_is_printed_in_its_own_shortest_form` | strong (read, not mutated) | none |
| G67 | `a_display_value_can_be_made_inside_the_field`, `a_display_value_can_be_made_inside_the_field` | strong (read, not mutated) | none |
| G68 | `the_macros_do_not_mind_a_caller_that_shadows_std_names` | strong (read, not mutated) | none |
| G69 | `camel_case_and_joined_keys_are_hidden`, `what_the_default_words_do_not_hide_is_pinned` | strong | redact: '-' not folded away → caught; redact: 'session' replaced by nonsense word → caught; redact: 'cookie' replaced → caught; redact: 'credential' replaced → NOT caught by the named tests (caught by other tests) |
| G70 | `an_error_converted_from_std_says_its_text_once`, `an_xbase_error_reads_back_as_it_was_given`, `an_error_converted_from_std_says_its_text_once` (+1) | strong (read, not mutated) | none |
| G71 | `every_swept_character_reads_back_from_a_json_line`, `every_swept_character_reads_back_from_a_text_line` | strong | escape: U+202E not unsafe → caught; escape: U+00AD soft hyphen not unsafe → caught; escape: U+3164 hangul filler not unsafe → caught; escape: U+FFF9 not unsafe → caught |

Bounds, through the public API, at limit − 1, limit, limit + 1 (all ran, all as documented):

| Bound | Result | Pinned by the project's tests? |
|---|---|---|
| 32 context frames | 31 and 32 kept; 33 gives 32 and `(1 more)` | Yes (both off-by-one mutations caught) |
| 16 attributes | 15, 16 kept; 17th dropped | Yes |
| 32 causes walked | 31 → `chain()` 32; 32 → 33; 33 and 34 → 33 | Yes |
| 1,024 causes kept | 1,024 wraps: none dropped; 1,025: `(512 causes dropped)`; 1,537: `(1024 causes dropped)` | Yes (unit tests) |
| 8,192 bytes of foreign text | 8,191 and 8,192 whole; 8,193 cut with `…<cut>` | 8,193 mutation caught; the 8,192 side by reading |
| 64-byte code | 63, 64 valid; 65 → `xbase.error.bad_code` | Yes |
| 120-character echo | 119, 120 whole; 121 → 120 | Yes |
| 8,192-byte message, 2,048-byte value, 2,048-byte target | whole at the limit, cut one past it | Message and value: yes. Target: unit test only |
| 64 fields | 63, 64 written; 65 → `fields_dropped=1` | Yes |
| 64-byte key | 63, 64 whole; 65 → 64 | Only by `a_renamed_key_stays_inside_64_bytes` (see G13) |
| 65,536-byte line | longest line seen: text 65,481, JSON 65,065 bytes with the line feed | Yes (unit tests) |
| `max_value_bytes` 65,536 | see D2 | The drop is pinned; the size where it starts is not |
| 10,000 lines in `MemorySink` | 9,999 and 10,000 kept; 10,001 drops the oldest | Yes |
| 1,024 interrupted writes | 1,023 pass, 1,024 fail | Yes |
| 1,024 interrupted reads, 64 refills, 256-byte draw buffer | not reachable through the public API | Unit tests with injected readers; both interrupt mutations caught |
| 2^48 − 1 ms | `v7_from_parts`, `Ulid::from_parts`, both generators: limit ok, limit + 1 `xbase.clock.too_far` | Yes |
| 2^80 − 1 random | ok; 2^80 → `xbase.ulid.invalid_parts`; generator at the limit → `exhausted` | Yes |
| 12-bit counter | 4,096th call in one millisecond moves the time field by 1; at 2^48 − 1 → `xbase.uuid.exhausted` | Yes |

### 5.2 Part 2: my cases that the catalogue does not have

| # | Case | Expected | Seen | Status |
|---|---|---|---|---|
| 1 | Codec with `decode_padding` unlike its writer (`STANDARD.decode_padding(Forbidden)`) decodes its own output | documented either way | refuses `yA==` with `invalid_padding` | handled and tested (documented; tests in `base64.rs`, `base32.rs`) |
| 2 | `log::set_level` before any logger | documented either way | lost; level is the new logger's | handled and tested (doc test of `set_level`) |
| 3 | `Logger::with_level` on a clone | documented either way | changes every clone | handled and tested (`a_logger_and_its_clones_share_sink_and_level`) |
| 4 | UUID generator given a far-future time, then real time | keeps increasing | stays at the far time, counter goes up | handled and tested (U44) |
| 5 | Scope guard leaked with `mem::forget`; logging and `scoped` inside a thread-local destructor | no panic | no panic, records written | handled and tested (G60, G43) |
| 6 | Interrupt count reset by a good read | reset | reset | handled and tested (unit test, see R20) |
| 7 | Cause depth 1,024 / 1,025 / 1,537 | cut and counted | so | handled and tested (unit tests) |
| 8 | `parse_bytes` of the lenient forms | refused | refused | handled and tested (by `lengths`, `lenient_forms`; not under U25) |
| 9 | Logger made with `Logger::new` has level `Info` | `Info` | `Info` | handled and tested (by tests of other items) |
| 10 | No free file descriptor | error, no panic | `xbase.random.unavailable` with the OS error as cause, for every call | handled but untested (R29) |
| 11 | Standard streams closed at start | no descriptor mix-up | all `Ok` (the Rust runtime reopens them on `/dev/null`) | handled but untested (R30) |
| 12 | `bytes(isize::MAX + 1)` | error | `xbase.alloc.failed` | handled but untested (R31) |
| 13 | `Error` and `ErrorKind` with width or precision | pad or ignore | ignored | handled but untested (E33) |
| 14 | 1 MB message | cap or not | not capped | handled but untested (E34) |
| 15 | `echo` of 120 escaped characters | at most 120? | 240 out | handled but untested (E35) |
| 16 | `io::Error` that holds an xbase `Error` | inner code kept? | code `std.io`, kind `Io`, inner error is the cause | handled; a test was not confirmed |
| 17 | Writer returns `Ok(0)` | no loop | one write error | handled but untested (G73) |
| 18 | Writer returns more than it was given | no panic | no panic | handled but untested (G74) |
| 19 | Writer returns `WouldBlock` | write error | write error | handled but untested (G74) |
| 20 | Sink that forwards through `Logger::log` | works or documented | dropped as re-entrant | handled but untested (G75) |
| 21 | `Level` with width | padded | padded | handled but untested (G79) |
| 22 | Leap-second instant, 1 ns before 1970 | no odd output | as G81 | handled but untested (G81) |
| 23 | Fresh process `enabled()` | false | false | handled; the test cannot see a break (G72) |
| 24 | ULID generator at the largest time and random | error for ever | `exhausted` for ever | handled but untested (L26) |
| 25 | `choose` on `[(); usize::MAX]` | returns | returns | handled but untested (R28) |
| 26 | 64 threads × 2,000 `u64()`; 8 threads × 50,000 `Uuid::v7()` and `Ulid::monotonic()` | unique, ordered per thread | 128,000, 400,000 and 400,000 unique; ordered | handled; larger than the catalogue's runs |
| 27 | Logger replaced 240,343 times while 8 threads log | no panic, no deadlock | none | handled but untested at this rate |
| 28 | Duplicate keys after cleaning (`a b`, `a_b`, `a\nb`) and after the cut (two 65-byte keys) | unique keys | `a_b`, `a_b_2`, `a_b_3`; `…_2` inside 64 bytes | handled; the second is `a_renamed_key_stays_inside_64_bytes` |
| 29 | `redact_keys(&[""])`; 10,000 extra words | no "hide all", no slowdown | empty word ignored; works | handled but untested |
| 30 | Macro message expression when the level is off | not evaluated | not evaluated | handled but untested for the message (G1 covers values) |
| 31 | `target:` given as `&String`, `String`; key `r#type` | compiles | compiles; key `type` | handled (G57 for the key) |
| 32 | Lenient UUID: `URN:UUID:` upper case, `{urn:uuid:…}`, 32 hyphens | pinned | ok, error, `invalid_format` | handled (U24, U40) |
| 33 | `v1` ticks 9,999 and 10,000 | −12,219,292,800,000 and …799,999 | so | handled (U34 covers the rounding) |
| 34 | `shuffle` on a huge zero-sized slice | returns | does not return | **not handled: D1** |
| 35 | Value at the largest value cap | cut | dropped whole | **not handled: D2** |
| 36 | Cause whose `Display` panics | no panic or documented | panic passes through | **not handled: D3** |
| 37 | Invisible format characters outside the list | escaped | raw | **not handled: D4** |
| 38 | Key that prints as a hidden word | hidden | shown | **not handled: D5** (D6 and D7 came from the boundary and option sweeps) |

### 5.3 Part 3: sweeps

| Sweep | Inputs | Result |
|---|---|---|
| hex decode and `decode_into`, 3 presets | 9,000,000 | 0 panics; every accepted text of `LOWER` and `UPPER` encodes back to itself; `decode` and `decode_into` agree; buffer all zero on every error |
| base64, 4 presets × 4 padding settings × white space on/off | 48,000,000 | the same; `decoded_len_max` never too small |
| base32, 6 presets × 4 padding settings × 4 case and white-space settings | 48,000,000 | the same |
| `Uuid::parse`, `parse_lenient`, `parse_bytes`, `from_slice`, `FromStr`, `TryFrom` | 6,000,000 | 0 panics; strict accepts only the canonical text in either case; lenient only the four forms; positions inside the text |
| `Ulid::parse`, `parse_lenient`, `parse_bytes`, `FromStr`, `TryFrom` | 6,000,000 | the same |
| `Level` and `LevelFilter` `from_str`, `echo`, `is_valid_code` | 3,000,000 | 0 panics; `echo` output has no character of the escape list |
| Log records through the text and JSON memory sinks; `Error` display, debug, report | 400,000 | 0 panics; one line each; every JSON line parses with the project's checker and reads back message and target; every text line parses |
| Round trips, 13 codec presets, lengths 0 to 96 | 504,400 | 0 failures |
| Round trips, UUID and ULID, all text and binary forms, order | 1,000,000 values each | 0 failures |

Inputs were random bytes and valid texts changed by bit flips, cuts, doubling, inserted `=`, white space, NUL, bytes 0x80–0xFF, whole and half multi-byte characters, case swaps and swapped positions. Seeds are fixed (`0xA11D_0001` to `0xA11D_0008`).

## 6. What I could not check

- macOS, Windows, wasm and any 32-bit target: nothing was run there. `usize::MAX` cases were run on 64 bits only.
- `fork`, real signals and `EINTR`, short reads from the kernel, a replaced device, a reused descriptor: safe Rust with std alone cannot make them. They are covered only by the project's injected readers, which I mutated (11 mutations, 10 caught by named tests, 1 by a unit test).
- The system clock before 1970 or past 2^48 − 1 ms through `Uuid::v7()` and `Ulid::new()`: only through `next_from_parts` and the mutations of `util/clock.rs`.
- `RANDOM_MAX_INTERRUPTS`, `RANDOM_MAX_REFILLS` and the draw buffer through the public API.
- Memory exhaustion with overcommit, `panic = "abort"`, early boot.
- Whether `ct::eq` runs in constant time.
- 43 items were judged by the presence of assertions in the named tests, not by a mutation and not line by line. The doc tests were not mutated.
- For case 16 of 5.2, and for the echo and message cases, I did not confirm whether a test exists; they are listed as untested or unconfirmed.
- The harness first counted a test process that died (stack overflow) as "passed". This was found, fixed, and all 19 survivors of the first five batches were run again; one changed to "caught".
