# Wave 1 fixes: encodings and the random source

What was done about the review in [`wave1-encodings-random.md`](wave1-encodings-random.md) and about the five rulings of the orchestrator. Every change has a test that fails without it.

Run on Linux x86-64 (kernel 6.18), rustc 1.97.0 and 1.85.0. The three other targets were type-checked. Nothing was run on macOS, a BSD, Android or Windows.

## Contents

1. The rulings
2. The findings
3. The missing tests
4. Catalogue items whose rule changed
5. Machine code, read again
6. Edits outside the owned files
7. Not done, and open points

---

## 1. The rulings

### Ruling 1: the order of checks

All three decoders now apply the rules in this order, and the first rule that the text breaks gives the error:

1. **Characters.** The first character that is not in the alphabet, lowest position first: `invalid_char` with `position`. White space that is not skipped is such a character. So is an `=` that has anything but `=` after it.
2. **The length.** `odd_length` for hex; `invalid_length` for base64 (length modulo 4 is 1) and base32 (length modulo 8 is 1, 3 or 6). `=` at the end counts for the length; skipped white space does not.
3. **The padding.** `invalid_padding`.
4. **The unused bits** of the last character. `trailing_bits`.
5. **The room in the buffer**, for `decode_into` only, and only for text that passed 1 to 4. See ruling 2.

How the reviewer's three notes were taken:

- **A misplaced `=` stays an `invalid_char` (B7, C3, C8).** The rule is one sentence: the `=` characters at the very end of the text are the padding, everything before them is data, and `=` is not in any alphabet. So `"Zg==Zg=="`, `"Z=9v"`, `"=m9v"` and `"Zm=v"` fail in step 1 with the position of the first wrong `=`, as before. A text with a misplaced `=` **and** a bad length is now an `invalid_char` (`"Z=9vY"`, position 1); before, it was an `invalid_length`. `"Zm9v="` has its `=` at the end, so it passes step 1 and is an `invalid_length`, as before. With the Crockford alphabet and padding forbidden, `=` is never padding, so it is a bad character wherever it stands (`"CR="` is `invalid_char` at 2; before, `invalid_length`).
- **The scan meets every length.** Each decoder has one pass, `decode_pass`, that reads all data characters of a text of any length and writes bytes only for as long as the output has room. It needs no output buffer at all: `decode` gives it an empty one when the length or the padding count already says the text will be refused, so no memory is asked for such a text. A last group that no encoder writes (base64: one character; base32: 1, 3 or 6) is read like any other; the length rule or the padding rule then refuses the text.
- **The success path has no branch on data and no table indexed by data.** The pass folds a "bad" flag over the whole text and looks at it once, after the loop. The position is found by a second, plain pass that runs only when the flag is set. Text that is doomed by its length is not searched with plain code either: it goes through the same pass, with an empty output. Section 5 says what the machine code looks like now.

Files: `src/hex.rs`, `src/base64.rs`, `src/base32.rs` (`decode_pass`, `decode_text`, `shape` and `shape_error`, `layout` and `layout_error`).

Tests: `two_rules_broken_at_once` in `tests/hex.rs`, `tests/base64.rs` and `tests/base32.rs` (every pair of rules, each with a text that breaks both and a text that breaks only the second); `order_of_checks` in `tests/base32.rs`; the reference decoders of section 3, which give code and position for every option set.

### Ruling 2: buffers

- `decode_into` sets the **whole** buffer to zero on **every** error, "buffer too small" included. This was already so; it is now one function, `util::codec::finish_decode_into`, that all three codecs end in.
- `encode_into` writes nothing into a buffer that is too small: `util::codec::encode_room` gives out the buffer only when it is large enough.
- **Where the buffer check sits: last, after rule 4.** The ruling allowed it before the character scan; the reviewer said "after step 4 is the cleaner rule: a bad text is always reported as a bad text". I took the reviewer's rule, for three reasons. It is one sentence with no exception: `buffer_too_small` is given only for valid text. Its `needed` is then always the real size of the decoded bytes, never a number worked out for text that is not valid. And it costs nothing in timing: whether the buffer is large enough is public, and the pass writes or does not write by the position in the buffer, never by a data value.
- The price: with a buffer that is too small the pass still writes decoded bytes into the part that is there, before the error is known. The whole buffer is set to zero before `decode_into` returns, in the same place as for every other error.
- The result is the same for all three codecs, and the module text of each says it in the same words (rule 5 of "Order of checks when decoding").

Before, a text with a bad character and a short buffer gave `buffer_too_small`. Now it gives `invalid_char`.

Tests: `every_buffer_size_from_nothing_to_more_than_enough` and `bad_text_is_bad_text_for_every_buffer_size` in `tests/encoding_props.rs`; `every_buffer_size_from_nothing_to_more_than_enough` in `tests/base32_props.rs`; `decode_into_zeroes_the_buffer_on_every_error` in `tests/base32.rs`; the unit tests of `src/util/codec.rs`.

### Ruling 3: shared helpers

New file `src/util/codec.rs`:

| Item | What |
|---|---|
| `too_long()` | `xbase.encoding.too_long`, one wording: "the encoded length does not fit the address space" |
| `buffer_too_small(needed, got)` | `xbase.encoding.buffer_too_small`, one wording: "the output buffer is too small" |
| `mask_of(flag)` | `0xFF` or `0x00` for a setting (was private in `hex.rs`) |
| `is_whitespace(byte)` | the four bytes `ignore_whitespace` skips (was `is_space` in `base64.rs` and `is_whitespace` in `base32.rs`) |
| `encode_room(out, needed)` | the buffer rule of every `encode_into` |
| `written_text(bytes, what)` | the `&str` an encoder wrote |
| `finish_decode_into(out, result)` | the buffer rules of every `decode_into` |
| `decode_to_vec(size, decode)` | the frame of every `decode`: one allocation, zeros on error |

`mask_in_range`, `mask_eq` and `select` were already shared, in `util/alphabet.rs`, and stay there. The private copies of `too_long`, `buffer_too_small`, `mask_of`, `is_space` and `not_ascii` in the three codecs are gone.

The module text of the three codecs now has the same sections in the same order: what it is; which presets read more than one spelling; `# Rules`; `# Order of checks when decoding`; `# Errors` (a table); `# Constant time`; `# Examples`. The constant-time paragraph of proposal 5.6 is word for word the same in all three, and base32 now has the sentence "There is one implementation, and it is the careful one".

Tests: `hex_and_base64_word_the_shared_errors_alike` in `tests/encoding_props.rs`; `the_shared_errors_have_the_wording_of_the_other_codecs` in `tests/base32_props.rs`; `the_two_errors_have_one_wording` in `src/util/codec.rs`.

### Ruling 4: empty requests still check the source

Kept. The module text of `random` says it under "`Ok` means the same for every length", and `fill`, `bytes`, `array` and `ready` each say it. Tests: `an_empty_buffer_still_checks_the_source` in `src/random/os_unix.rs` (a missing device and a wrong file both fail for a buffer of nothing); `every_buffer_is_zeroed_and_refused` in `src/random/os_unsupported.rs`; `empty_requests_succeed_and_check_the_source` in `tests/random.rs`.

### Ruling 5: a named pipe at `/dev/urandom`

**Applied, on Linux and Android, for the architectures where the value of `O_NONBLOCK` is certain.**

- `NO_WAIT_FLAG` in `src/random/os_unix.rs` is `Some(0o4000)` for x86, x86-64, ARM, AArch64, RISC-V (32 and 64), s390x, PowerPC (32 and 64) and LoongArch64 (the value of `asm-generic/fcntl.h`); `Some(0o200)` for MIPS (four names); `Some(0x4000)` for SPARC (two names); `None` for everything else. Alpha and PA-RISC are left out on purpose: their values differ again, and PA-RISC changed its value over time. On every system that is not Linux or Android it is `None`, and the devices are opened as before.
- It is passed with `OpenOptions::custom_flags`, which is safe and stable. No `unsafe`, no dependency.
- `/dev/urandom` is always opened without waiting. The device check runs after the open as before. A read of `/dev/urandom` never waits and never returns "would block", with or without the flag; if a kernel ever did return it, the read loop treats it as any other read error and the call fails with zeros.
- **`/dev/random` is never read through a handle opened without waiting**, because that read must wait for the seeding. The gate works in two steps: a first handle is opened without waiting, checked to be device 1:8 and closed; then the device is opened again in the normal way, checked again, read for one byte, and checked a third time. A pipe in the place of `/dev/random` fails the first step at once.
- What is left, and is written in the module text of `random` and at the top of `os_unix.rs`: the short time between the two steps of the gate (someone with the right to change `/dev` swaps the device for a pipe exactly then); and every system where the flag is not known, where a pipe still makes the call hang. In no case are bytes from a pipe returned.

Only x86-64 was run. The other values come from the kernel headers as I know them and were not run.

Tests in `src/random/os_unix.rs`: `a_named_pipe_in_place_of_a_device_does_not_hang` (a real pipe made with `mkfifo`, as `/dev/urandom`, as `/dev/random`, and as the path behind a kept handle that went bad; each must come back within ten seconds with the right error and no descriptor left open); `how_the_devices_are_opened`; `a_device_opened_without_waiting_reads_as_always`; `the_flag_for_this_system`. With the flag taken out, the first of these fails with "the call did not come back".

---

## 2. The findings

### A1: closing and not closing, one rule for every handle

The rule, now at the top of `os_unix.rs` and applied in every path:

- A handle that **passed a check and then fails a later one** is never closed. It is abandoned (`Source::abandon`): the pointer of the caller is forgotten, and the one in the slot too when it is the kept handle. Its descriptor number may belong to another file by now.
- A handle that **fails its first check**, right after it was opened, is closed. Nothing else has had its number.
- A handle whose last check passed is closed in the normal way.

Before, only the handle in the slot was abandoned. A handle that lost the race for the slot, or the second handle of a call, was closed when it failed its check after the read. The handle that the seeding gate reads is now checked after its read as well, and abandoned when it fails.

One more change in the same code: when a read fails **and** the handle then fails its check, the call is done once more on a new handle (before: the read error was returned). A descriptor that was closed under a read shows up exactly like this.

Tests: `a_handle_that_is_not_the_kept_one_is_abandoned_too` (the reviewer's probe as a test: an opener that lets "another thread" get its handle into the slot first; without the fix the list of closed handles is `[0, 2]`, with it `[2]`); `a_second_handle_that_changes_under_its_read_is_abandoned`; `a_fresh_handle_that_fails_its_first_check_is_closed`; `a_read_error_on_a_handle_that_changed_is_tried_again`; `a_seeding_handle_that_changes_under_its_read_is_abandoned`; `abandon_takes_out_only_the_handle_that_failed`.

### A2: `hex::Display` and `Debug`

`Debug` is written by hand and prints the number of bytes in one fixed shape, `Display { len: 6 }`, and nothing of the data, neither as hex nor as a list. `{}` is unchanged. `Clone` and `Copy` stay.

Test: `the_debug_form_of_display_holds_no_data` in `tests/hex.rs`.

### A3: what the two checks do and do not catch

The sentence "Bytes are never taken from a file that is not the random device" is gone. `src/random/mod.rs` now has two lists, "What the check catches" and "What the check cannot catch". The second names: other code in the same program that closes the descriptor, lets another file take its number during a read and puts the device back before the second look; the read that has already happened when the second look refuses it (it may have taken bytes out of a pipe or socket of that other code, or waited on it); a device that root made with the same numbers; and, on systems other than Linux and Android, whether the first handle was the right character device. The same is at the top of `os_unix.rs`.

`docs/security.md` should carry the same words. That file belongs to package H1.

### A4: the same device as the first time

On Unix systems where the device numbers are not checked, the `st_rdev` of the first handle to `/dev/urandom` that passed its check is remembered (`Source::known`, a `OnceLock<u64>`), and every later check, of the kept handle and of every newly opened one, asks for the same number. A kept descriptor that was reused by a terminal, by `/dev/zero` or by any other character device is now caught there too.

Only `st_rdev` is used. `st_dev` and `st_ino` name the node in the file system, not the device: after a `chroot` a new node for the same device has other values, and the source would refuse the right device for ever.

On Linux and Android nothing is remembered; the fixed numbers say more.

The limit that stays: the first open cannot be told from the right device where there is no number to compare with.

The code can be told to act as on such a system (`Source::numbered`, set to `false` only by tests), so it was run on Linux. Tests: `without_numbers_a_kept_handle_that_becomes_another_device_is_caught`, `without_numbers_a_change_under_the_read_is_caught`, `without_numbers_a_reopen_must_give_the_first_device_again`, `without_numbers_the_first_character_device_is_taken_on_trust`, `without_numbers_real_devices_are_told_apart` (a real handle to `/dev/zero` in the place of the kept one: without the fix its zeros are handed out), `the_remembered_number_is_checked`, `with_numbers_nothing_is_remembered`. Type-checked for `aarch64-apple-darwin` by `tools/check.sh`.

### A5: `decode_padding` against the encoder

Documented on both `decode_padding` methods with a table of preset against rule, and in one paragraph on each of the ten presets. The two combinations that make a codec refuse its own output (`Forbidden` on a preset that writes padding, `Required` on one that does not) are named. They are of no use for a round trip, and they are not a danger to data: the decoder refuses, it never reads wrongly. The signature is unchanged.

Tests: `a_padding_rule_set_against_the_encoder` in `tests/base64.rs` (4 presets × 3 rules × 10 lengths) and in `tests/base32.rs` (6 presets × 3 rules × 12 lengths).

### A6: `random::array` and the stack

The docs of `array` say that the array lives on the stack, that a very large `N` can overflow the stack and end the program, that `N` is fixed at compile time, and to use `bytes` or `fill` for large sizes. The line "No function here panics" in the module text now names this as the one thing it does not cover. No test: a stack overflow cannot be tested without ending the test program.

### A7: small differences between the three codecs

1. Messages: see ruling 3. One text for each code.
2. Module docs: see ruling 3. The same shape.
3. `=` in the two Crockford presets: kept as it was, and written into "Order of checks when decoding" of base32.
4. `"Zg="` and `"MY="` give different codes: kept, each follows its own length rule.

---

## 3. The missing tests

| # | Test asked for | Done | Where |
|---|---|---|---|
| 1 | A1 | yes | `a_handle_that_is_not_the_kept_one_is_abandoned_too`, `src/random/os_unix.rs` |
| 2 | Descriptor count | yes | `failed_opens_and_failed_gates_leave_no_descriptor_open`, `src/random/os_unix.rs`. Other tests open files at the same time, so the count is taken for each target path, with paths that no other test opens, around 2 000 failing calls each |
| 3 | Real descriptor reuse through the public API | **no** | See section 7 |
| 4 | Option matrix against a reference decoder | yes | `every_base64_option_set_agrees_with_the_reference_*` and `every_hex_preset_agrees_with_the_reference` in `tests/encoding_props.rs` (28 option sets); `every_option_set_agrees_with_the_reference_*` in `tests/base32_props.rs` (78 option sets). The reference gives the code and the position, in the new order |
| 5 | A5 | yes | section 2 |
| 6 | Buffer sweep | yes | ruling 2 |
| 7 | Ranges at the ends with an injected source | yes | `ranges_at_the_ends_of_the_type_are_exactly_uniform`, `src/random/uniform.rs` |
| 8 | A2 | yes | section 2 |
| 9 | Two rules at once | yes | ruling 1 |

The sweep over **all** 65 536 texts of two bytes for every option set is in the files but not in the default run (`#[ignore]`, four tests named `*_on_all_two_bytes_*`): in a debug build it takes about a minute. It was run once in a release build and passed. The default run has every text of one byte, and every text of two bytes where one byte is of a chosen kind (about 40 kinds: symbols of each range, the neighbours of the ranges, padding, white space, bytes that are not text) and the other is any of the 256.

---

## 4. Catalogue items whose rule changed

The catalogue is in `docs/plan/proposal.md`, which this package may not edit. The tests follow the new rules and keep their `// ID` comments. For the orchestrator to carry into the catalogue:

| Item | Old rule | New rule | Why |
|---|---|---|---|
| **H4** | `decode("abc")` is `odd_length` for every preset; in the tests also `"g"` and `"zzz"` | Still `odd_length` when every character is a digit of the preset. `"g"`, `"zzz"`, and `"abc"` with `UPPER` are `invalid_char` | ruling 1 |
| **H5** | `decode("00 00")` (5 bytes) is `odd_length`, "because the length rule comes first" | `invalid_char`, position 2, because the character rule comes first | ruling 1 |
| **H8** | `"é0"` (3 bytes) is `odd_length` | `invalid_char`, position 0 | ruling 1 |
| **H11** | not stated: a bad text and a short buffer | the error of the text, never `buffer_too_small`; the buffer is zero | ruling 2 |
| **H16** | in the tests: `"00\n"` is `odd_length` | `invalid_char`, position 2 | ruling 1 |
| **B4** | Length mod 4 = 1 is `invalid_length` "every preset and every padding mode"; in the tests also `"!"` and `"Zm9v!"` | Still so when every character is in the alphabet or is `=` at the end. `"!"` and `"Zm9v!"` are `invalid_char` | ruling 1 |
| **B6** | "`invalid_padding` or `invalid_length` by the order rule; the tests pin which" | The codes of the eight texts are as before (each has only alphabet characters and `=` at the end). The comment in the test now says why | ruling 1; no code changed |
| **B7** | a misplaced `=` is `invalid_char` | The same, and now also when the length is bad (`"Z=9vY"`) | ruling 1, reviewer's note 1 |
| **B10** | The item says "`invalid_char` by default" for `"Zm9v\n"`, `" Zm9v"`, `"Zm 9v"`. The code and the tests gave `invalid_length` for these three, by the old order | `invalid_char` at positions 4, 0 and 2, as the item says | ruling 1. The item was right; the code now agrees with it |
| **B17** | as H11 | as H11 | ruling 2 |
| **C2** | "Lengths mod 8 of 1, 3, 6 → `invalid_length`"; the tests had it "before every other check", also for `"!!!"`, `"   "` and bytes of `0xFF` | Still `invalid_length` when every character is a symbol or is `=` at the end. Text of such a length with a bad character is `invalid_char` | ruling 1 |
| **C3** | The test `order_of_checks` pinned length, character, padding, bits | Character, length, padding, bits. `"!Z="` is `invalid_char` at 0 | ruling 1 |
| **C8** | `CROCKFORD.decode` of `=` is `invalid_char`; in the tests `"CSQP-YRK1"` (9 characters) was `invalid_length` | `invalid_char` at 4 | ruling 1 |
| **C10** | in the tests: `"U"` and `"CR="` with a Crockford preset were `invalid_length` | `invalid_char` at 0 and at 2 | ruling 1; for `"CR="`, C8 |
| **C11** | "as base64 item 10". The tests had one inserted white-space character as `invalid_length` | `invalid_char` with the position | ruling 1 |
| **C15** | as H11 | as H11 | ruling 2 |
| **R1** | "`fill(&mut [])` → `Ok(())` on every platform, and the source is not touched" | The source is opened and checked for every length. `Ok` only where a call for real bytes would give `Ok`. On a platform without a source, `fill(&mut [])` is `xbase.random.unsupported` | ruling 4 |
| **R23** | "Cached handle fails its check → dropped, reopened" | Abandoned, not dropped: it is never closed. Reopened as before | finding A1, and the design of package R1 before it |
| **R25** | "the seeding gate runs once (internal counter)" | The gate runs once; one run is two opens of `/dev/random` (the first look, and the handle that is read) | ruling 5 |

Proposal 5.5 point 7 and section 3.3 say nothing about the order of the buffer check; the three module texts now do.

Not changed, checked: H1 to H3, H6, H7, H9, H10, H12 to H15; B1 to B3, B5, B8, B9, B11 to B16, B18 to B20; C1, C4 to C7, C9, C12 to C14; R2 to R15, R17 to R22, R24, R26, R27.

---

## 5. Machine code, read again

Built with `cargo rustc --release --lib -- --emit asm` (rustc 1.97.0, x86-64, default target features) after all the changes, and read by hand. It says what this compiler did with this source, and nothing more.

**`ct::eq`** (the file was not changed). One branch on the two lengths. Three loops chosen by length: 32 bytes at a time with `pxor` and `por`, 4 bytes at a time, 1 byte at a time; each ends on a counter. The folded byte is stored to the stack, then one `cmpb $0` and `sete`. No branch on a data byte, no table.

**`Hex::decode_text`** (the pass is inlined). The main loop is still vectorised. The new loop over what has no room in the output is vectorised as well. Inside the loops the branches test the two settings (`read_lower`, `read_upper`, as bytes on the stack or in a register) and counters. The "bad" flag is tested once after all the loops (`testb %r11b, %r11b`). Only behind that test come the compares on data of the second pass (`cmpb $10`, `cmpb $6`, `cmpb $5`). The test for an odd length comes after. Loads from constants are fixed vector constants, not indexed by data.

**`Base64::decode_text`** (the pass is inlined). The inner loop maps a byte with `lea`, `sub`, `or`, `shr $8`, `not`, `neg`, `and`: no compare on the byte. Branches in the loop: the end of the text; the `ignore_whitespace` setting; with that setting on, a bit test of the byte against the white-space set (public by the documents); the group counter reaching 4; the end of the output buffer, now after each of the three bytes of a group; the loop counter. The flag is tested after the loop.

**`Base32::decode_text`** (the pass is inlined). As the review found it: the loop walks the span table of the alphabet, indexed by the setting and the span counter, never by the byte. Branches: the end of the text, the white-space setting and test, the end of the span table, the group counter reaching 8, the end of the output buffer. The flags are tested after the loop.

So the one new kind of branch in the loops is "is there room left in the output", which was there before in base64 and base32 and depends only on lengths.

---

## 6. Edits outside the owned files

- `src/util/mod.rs`: one line added, `pub(crate) mod codec;`, as allowed.
- `tools/check.sh`: **not edited.** The layer check goes by the name of the module (`util`), so the new file needed no entry, and the script has no rule about `custom_flags` or `OpenOptionsExt`; the word `fs` is allowed in `random/os_unix.rs` already.
- No new lint allowance. `tools/clippy-allow.txt` is unchanged.

---

## 7. Not done, and open points

1. **Missing test 3, real descriptor reuse through the public API, was not added.** It needs `OwnedFd::from_raw_fd` in an `unsafe` block in `tests/random.rs`, to close a descriptor that belongs to the random source. The other tests of that file use the same source at the same moment, so the test has to run itself again as a program of its own. I wrote it that way; the tool that runs commands in this work session refused the step as destructive, and I did not go around the refusal. What stands in its place: the tests of `os_unix.rs` that swap the kept handle for a real handle to `/dev/null`, to `/dev/zero` and to a regular file, the descriptor-count test, and the reviewer's run by hand. Whether to add the test is for the orchestrator to decide.
2. **`docs/security.md`** should carry the words of A3 and the pipe limit of ruling 5. Not my file.
3. **The values of `O_NONBLOCK` for MIPS, SPARC, PowerPC, s390x, RISC-V, LoongArch, 32-bit x86 and ARM were not run**, only x86-64. A reader who doubts one can set that line to `None`; the behaviour is then the one before this change.
4. **The price of A1 and A4 under a broken program.** One descriptor stays open for every handle that is abandoned. Each such event needs other code to have closed a descriptor it does not own.
5. **`src/random/token.rs`** uses `fill` and the codecs, and is not mine. Nothing in it had to change for these fixes.
6. **`tools/check-selftest.sh` fails one of its 140 cases, and did so before this work.** The case "a comment with a list of IDs does not name each of them" expects the line `B 18` in the catalogue report, which was true while no base64 test existed. Run on an unchanged copy of the commit this branch started from: the same one failure. `tools/check.sh` itself passes. The self-test is not a file of this package.

## Numbers

| | Before | After |
|---|---|---|
| Tests passed by `cargo test` (unit, integration and doc tests) | 724 | 767 |
| Ignored (slow sweeps, run by hand) | 6 | 10 |

The suite was run ten times in a row on rustc 1.97.0 and once on 1.85.0: 767 passed, 0 failed, each time.
