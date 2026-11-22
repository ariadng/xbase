# Wave 2 fixes: UUID, ULID, tokens

Fix agent for the findings of [`wave2-ids.md`](wave2-ids.md). Date: 2026-11-22. Branch `wp/fc`.

Files touched: `src/uuid/mod.rs`, `src/uuid/parse.rs`, `src/uuid/v7.rs`, `src/ulid/mod.rs`, `src/ulid/codec.rs`, `src/ulid/monotonic.rs`, `src/random/token.rs`, `tests/uuid.rs`, `tests/uuid_v7.rs`, `tests/ulid.rs`, `tests/random_token.rs`, `tools/check.sh`, `tools/check-selftest.sh`, this file. No other file.

## Contents

1. Findings
2. The `tools/check.sh` hunk
3. The "missing tests" of the review
4. Catalogue items whose rule changed
5. New catalogue items proposed
6. Additions and changes that can be seen from outside
7. Not done, and uncertain

---

## 1. Findings

### C1 (critical): after `fork`, parent and child returned the same monotonic ULID

**Done.**

**What changed.** Both generator types (`UlidGenerator`, `UuidV7Generator`) have one more private field, `user: Option<u32>`: the ID the operating system gave the running program at the last ID that `next` (or the shared form, `Ulid::monotonic` and `Uuid::v7`) made. The state step takes the ID of the running program as a parameter. When the step is given an ID and the state holds another one, the state is a copy that a `fork` made, and the copied sequence is not continued.

- **ULID** (`src/ulid/monotonic.rs`, `step`): the call is the step of a first call. The result is the time of the clock and the 80 fresh random bits of that call, whatever the copied time is. This is the orchestrator's ruling, word for word. The order is promised inside one running program only, and the docs say so: the first ID of a child is above the IDs made before the `fork` only when the clock has moved on by then.
- **UUID v7** (`src/uuid/v7.rs`, `advance`): the call is the step of a *full counter*: the time moves 1 millisecond past the copied time and the counter is set from the random bytes of the call (or the plain step of a new millisecond, when the clock is already past the copied time). See "Why v7 does not start afresh" below.
- **`next_from_parts` stays pure** in both types, as ruled: it gets no ID, makes no check and does not touch the field. Its time and bytes are the caller's, and so is the care after a `fork`. The docs of both functions say that parent and child get the same ID from it.
- A state that only `next_from_parts` built holds no ID. The first `next` on it counts on and writes its ID. There is nothing to compare with, and to start again there would break the order inside one program.
- An error leaves the whole state as it was, the new field included. A child whose first call fails still starts again on the next good call.
- The ID of the running program is read after the random bytes (a platform with no random source fails before anything else is asked) and before the lock is taken.

**The one place that reads the ID.** `pub(crate) fn program_id() -> u32` in `src/uuid/v7.rs`, re-exported as `crate::uuid::program_id` and used by `src/ulid/monotonic.rs` (the script has `ulid` one layer above `uuid`). The body is the single line `std::process::id()`. On `wasm32-unknown-unknown` std does not have such an ID and `std::process::id()` panics there ("no pids on this platform"; this is from memory of the std sources, the sources are not installed here), so a second body, under the condition `all(target_family = "wasm", target_os = "unknown")` that the script already lists, returns 0. There is no `fork` on that target, and the random source fails there before the ID would be asked.

**Why v7 does not start afresh.** The ruling asks for the same guard on v7 "unless you can show it would weaken an existing promise". Starting afresh (the time of the clock, a new seed) would: today every v7 UUID of a child is above every UUID made before the `fork`, because the child counts on from the copied state. With a fresh seed in the same millisecond the child's counter would be below the copied one about half the time, and after a step back of the clock the child's time would be below it. The step of a full counter keeps that order and still does not continue the copied counter. RFC 9562 section 6.2 allows the time to run ahead, and xbase already does it when the counter is full. For ULID the spec has no such rule (proposal 5.4: "xbase follows each standard's own answer"), so the ULID side follows the ruling as given. At the last millisecond (2^48 - 1) there is no later one to move to; there the copied counter goes on, and the 62 random bits keep parent and child apart as before.

**The tests** (unit tests; the state is copied by hand and the ID of the program is given by the test, because std has no `fork`):

| Test | File | What it proves |
|---|---|---|
| `parent_and_child_of_a_fork_do_not_share_the_next_id` | `src/ulid/monotonic.rs` | Parent counts on; two children start again with their own bits; none returns "last + 1"; then each counts for itself. |
| `a_child_starts_again_whatever_the_clock_says` | same | Clocks 0, 1, 999, 1 000 (the copied time), 1 001 and 2^48 - 1; a full copied state is no error in the child; an error in the child leaves the copy as it was. |
| `the_shared_state_of_a_child_starts_again` | same | The path of `Ulid::monotonic`, also for a child of a child. |
| `random_runs_with_forks_never_give_the_copied_next_id` | same | 2 000 states, copied at a clock at or below the copied time. |
| `next_from_parts_does_not_look_at_the_program` | both | The pure form gives the same ID on both sides and leaves the note alone; a state without a note. |
| `the_real_calls_note_the_real_program` | both | `next`, `Ulid::monotonic` and `Uuid::v7` write `std::process::id()`; a state with the note of another program and a time far in the future is not continued. |
| `a_child_of_a_fork_does_not_count_on`, `a_child_stays_above_the_copied_state_for_every_clock`, `a_child_at_the_last_millisecond` | `src/uuid/v7.rs` | The v7 rule above, at every kind of clock and at the last millisecond. |

**Fails before the fix.** With the comparison turned off (`here != there && false`) 6 of the ULID tests and 4 of the v7 tests fail; with the fix they pass.

**The real `fork`.** The reviewer's run used `fork` from libc in a test crate. That cannot be part of this suite: std has no `fork`, a child started by running the test program again copies no memory, and calling libc needs `unsafe`. Python cannot drive it either, since it cannot call into Rust without a foreign-function layer. So the suite tests the seam. To see the real thing once, a program outside the repository (in a scratch directory, with `extern "C" { fn fork() -> i32; ... }` and `unsafe`, not committed) was run against this branch and against the code before the fix. 300 rounds, 2 ms apart, one ID of each kind before the `fork` and one on each side after it:

| | Before the fix | After the fix |
|---|---|---|
| Same ULID in parent and child, `Ulid::monotonic` | 222 of 300 | 0 of 300 |
| Same ULID in parent and child, `UlidGenerator::next` | 222 of 300 | 0 of 300 |
| Same UUID, `Uuid::v7` and `UuidV7Generator::next` | 0 of 300 | 0 of 300 |
| First ULID of the child below the ID made before the `fork` | 0 | 112 of 300 |
| First v7 UUID of the child below the UUID made before the `fork` | 0 | 0 |
| First v7 UUID of the child 1 ms ahead of the copied time | 77 (the clock had moved on) | 298 |

```
before fork 01M81829N2QDGW012T2J0BT802
parent      01M81829N2QDGW012T2J0BT803
child       01M81829N2TDR4D81Q416J71R7
```

The fourth row is the price of the ruling for ULID, and it is in the docs. See section 7, point 1.

**Limits of the check, stated in the module docs.** It compares IDs of running programs. It cannot see a child that was given the very ID its parent had: a child that is the first program of a new ID space when its parent was the first of its own, or an ID that came round again (the parent ends, and a later child of a child that never made an ID gets the old number). For v7 the random bits still differ there; for ULID the docs say to make the first ID of such a child with `Ulid::new`.

### Q1: `fork` while another thread holds a generator lock

**Documented, mutex kept in both modules.** The limit is in both module docs and at `Uuid::v7` and `Ulid::monotonic`: do not `fork` a program with several threads while another thread may be making an ID; that thread can hold a lock at the instant of the `fork`, the copy in the child is never unlocked, and the child's next call waits for ever. Call `fork` while the program has one thread, or use a generator of the child's own (`next_from_parts` takes no lock at all).

**The v7 atomic was not built.** Reasons:

1. With the fix for C1 the v7 state is 48 bits of time, 12 of counter, the "started" flag and 32 bits of program ID: 93 bits. It no longer fits one `AtomicU64`. Two atomics can be made right (every step is strictly upward whichever ID a racing thread saw), but that is an argument, not something the existing tests prove, and the ruling says to keep the mutex on any doubt.
2. It would not remove the limit. The random source (`src/random/os_unix.rs`, not a file of this package) keeps its handle behind an `RwLock` and takes the write lock when it opens or reopens the device. A `fork` at that instant leaves the child's `Uuid::v7` waiting in the random source, atomic state or not. So the sentence in the docs would have to stay as it is.
3. One pattern in both modules (finding C4) is worth more than a lock-free path in one of them. Proposal 5.3 had already rejected the atomic for the same reason.

### C2 (minor): `invalid_length` had the attribute `length` for ULID and none for UUID

**Done.** `xbase.uuid.invalid_length` now carries `length`, the length in bytes of what the caller gave: for `parse`, `parse_bytes`, `FromStr`, `TryFrom<&str>`, `parse_lenient` (with braces, the length of the whole text, braces counted, as `position` counts them) and for `from_slice` and `TryFrom<&[u8]>` (the length of the slice).

Wording, now the same in both modules:

| Where | Old | New |
|---|---|---|
| ULID length | `the text of a ULID is 26 characters long` | `the text does not have the length of a ULID` |
| ULID character | `a character that is not in the ULID alphabet` | `the text has a byte that is not in the ULID alphabet` |
| UUID slice | `a UUID is 16 bytes long` | `the slice does not have the length of a UUID` |
| UUID text (unchanged) | `the text does not have the length of a UUID`, `the text has a byte that is not a hex digit` | |

The UUID error table has the "Kind" column and the rows for the clock and random codes that the ULID table has; both tables name the two attributes in the same words; both end with the same sentence about what an error never holds.

**Tests.** `a_length_error_says_the_length` (U48) in `tests/uuid.rs`: the exact number for 120 short lengths, 1 000, 65 536 and 1 MiB, strict and lenient; the braced forms; bytes and not characters; every slice length from 0 to 40; and that the two modules give the same attribute and the same sentence. `every_byte_at_every_place_of_every_form_against_a_model` checks `length` in every length error of more than 180 000 texts. `assert_length`, used by the older tests, now also asks that `length` is the only attribute. **Fails before the fix:** with the two `with_attr` calls taken out, 9 tests of `tests/uuid.rs` fail.

### C3 (minor): no test drove a clock error or a random error through the ULID generator

**Done.** `UlidGenerator` has the private `next_with(random, user, clock)` and the module has `shared_next(shared, random, user, clock)`, the same seam as UUID. `next` and `Ulid::monotonic` are one line each and call them with the real sources. The weak test `a_clock_error_is_handed_on_before_the_state_is_touched` is gone. In its place, in `src/ulid/monotonic.rs`:

- `a_clock_failure_changes_nothing` (L19): a clock 1 ms before 1970 and a clock at 2^48 ms, built with `clock::millis_of` as the real clock builds them, through `next_with` and through `shared_next`, on a new state, on a used state and in a child; the state is compared field by field after each error, and the next good call is exactly "last + 1".
- `a_random_failure_changes_nothing` (L26): a failing random source; the closures for the program ID and the clock panic if they are called at all.
- `an_exhausted_call_through_the_real_path_changes_nothing` (L16).
- `the_clock_is_read_inside_the_lock`: the clock is read with the lock held; the program ID before it is taken.
- `the_clock_at_its_limits` (L30): see section 3, item 9.

**Fails before the fix:** the old code has no seam, so these tests do not compile against it; the old test passed whatever `next` did. The fault the review feared was then put into the new code, in a copy of the tree: one store of the state before the clock is read in `next_with`. `a_clock_failure_changes_nothing`, `the_clock_at_its_limits` and six more tests fail on it.

### C4 (minor): the poison mark was cleared in one module and kept in the other

**Done.** `shared_next` of ULID does what the one of UUID does: `unwrap_or_else(PoisonError::into_inner)`, then `clear_poison()`. Tests `a_poisoned_lock_is_recovered` (a thread dies with the lock held, another dies inside the clock; the mark is gone after the next call and no value is skipped or repeated) and `the_real_shared_state_survives_poison` (L29). **Fails before the fix:** without the `clear_poison()` line both fail.

### C5 (minor): the docs of `token` promised more than Linux can keep

**Done for `token` and `token_hex`** (`token_hex` says "as `token`"). The sentence "The call does not stop the program for any length" is gone. The docs now say which error comes when (`too_long` when the text would not fit a string, `alloc.failed` when the memory is refused, both before the random source is asked), that xbase itself never stops the program over a length, that it cannot speak for an operating system that hands out more memory than it has, and that a length from outside needs a limit of the caller's own. Test for the part that can be tested: `the_last_length_that_fits_and_the_first_that_does_not` (section 3, item 8).

**Not done: the same sentence in `random::bytes`.** `src/random/mod.rs` is not a file of this package. See section 7.

---

## 2. The `tools/check.sh` hunk

The word `process` stays banned everywhere. One line is let through, in one file: `std::process::id()` with nothing else on the line, in `src/uuid/v7.rs`.

```diff
@@ -590,13 +590,17 @@ RAW_LIB=$(library_code)
 # - the type `std::net::AddrParseError`, in the conversions of error/convert.rs
 #   (a parse error, not networking);
 # - the one import of the unwind guard, in log/guard.rs;
-# - `TextSink::stderr()` and its three relatives, in log/global.rs.
+# - `TextSink::stderr()` and its three relatives, in log/global.rs;
+# - the one read of the ID of the running program, in uuid/v7.rs: the line
+#   `std::process::id()` with nothing else on it (wave 2 review, C1: a
+#   generator state copied by fork must be told from the original).
 LIB=$(printf '%s\n' "$RAW_LIB" | sed -E \
     -e 's/clippy[[:space:]]*::[[:space:]]*[A-Za-z0-9_]+/clippy-lint/g' \
     -e '/^src\/lib\.rs:/ s/env!\("CARGO_PKG_VERSION"\)/package-version/g' \
     -e '/^src\/error\/convert\.rs:/ s/std::net::AddrParseError/std-addr-parse-error/g' \
     -e '/^src\/log\/guard\.rs:/ s/^([^:]*:[0-9]+:)use std::panic::\{(AssertUnwindSafe, catch_unwind|catch_unwind, AssertUnwindSafe)\};$/\1unwind-guard-import/' \
-    -e '/^src\/log\/global\.rs:/ s/(TextSink|JsonSink)::(stderr|stdout)\(\)/sink-on-a-standard-stream/g')
+    -e '/^src\/log\/global\.rs:/ s/(TextSink|JsonSink)::(stderr|stdout)\(\)/sink-on-a-standard-stream/g' \
+    -e '/^src\/uuid\/v7\.rs:/ s/^([^:]*:[0-9]+:)[[:space:]]*std::process::id\(\)$/\1program-id-read/')
 check_absent "no unsafe" '\bunsafe\b'
@@ -605,7 +609,7 @@ check_absent "no todo!" '\btodo\b'
 check_absent "no assert! outside tests" '\b(debug_)?assert(_eq|_ne)?\b'
-check_absent "no std::process, exit or abort" '\bprocess\b|\bexit\b|\babort\b'
+check_absent "no std::process, exit or abort (but the program ID read in uuid/v7.rs)" '\bprocess\b|\bexit\b|\babort\b'
```

Nothing else in the script changed. The wasm body uses a `#[cfg]` condition that was already on the script's list.

**Self-test: 13 new cases** (226 in all, 213 before), after the existing `std::process` case:

| Case | Must |
|---|---|
| `std::process::id()` in a file of `util` | fail |
| the same in another file of `src/uuid/` | fail |
| the same in `src/ulid/monotonic.rs` | fail |
| `std::process::exit(3)` in `src/uuid/v7.rs` | fail |
| `std::process::abort()` there | fail |
| `std::process::Command::new(..)` there | fail |
| `use std::process;` there | fail |
| `use std::process::id as zz_id;` there | fail |
| `std::process::id() + 1` (more on the line) there | fail |
| `std::process::id(); std::process::exit(3)` on one line there | fail |
| `fn zz_bad() -> u32 { std::process::id() }` on one line there | fail |
| the word in a string there | fail |
| the exact line a second time there | pass |

The self-test also says so when `src/uuid/v7.rs` no longer holds exactly one such line.

---

## 3. The "missing tests" of the review

| # | Asked for | Done as |
|---|---|---|
| 1 | Parent and child after `fork` | The unit tests of C1 above (U46, U47, L27, L28). The real `fork` was run once outside the suite; see C1. |
| 2 | Clock and random failures through `UlidGenerator::next` and `Ulid::monotonic` | C3 above (L19, L26, L16). |
| 3 | A model check of both generators over random step sequences | ULID had one (`generator_with_random_clocks_only_goes_up` in `tests/ulid_props.rs`, 40 000 steps against a model, exact values). New for v7: `random_steps_agree_with_a_model_bit_for_bit` (U49) in `tests/uuid_v7.rs`: 600 walks of 400 steps, two in three starting at one of the 48 border states (times 0, 1, 2, 2^48 - 3, 2^48 - 2, 2^48 - 1; counters 0, 1, 0x7FE, 0x7FF, 0x800, 0xFFD, 0xFFE, 0xFFF), against the state step of proposal 5.3 written a second time. Every call gives the model's 128 bits or its error; an error leaves the generator as it was. More than 100 000 `Ok`, more than 1 000 of each error and more than 10 counter roll-overs are asked for. |
| 4 | Real-time order across threads, for both types | v7 had it (`calls_in_a_known_order_give_ids_in_that_order`, U45, part 2). New for ULID: `a_call_that_began_after_another_returned_gives_the_larger_id` (L18) in `tests/ulid.rs`: 8 threads, 32 000 free calls, a shared counter read before and after each; the test also checks that more than 31 000 calls had a call that returned before them. |
| 5 | v7: each input bit reaches at most one output bit; the first two bytes are unused in the same millisecond | `every_input_bit_has_one_place` (U50) in `tests/uuid_v7.rs`: each of the 80 bits flipped alone, on a new millisecond and in the same one; no bit reaches two places, no two bits share one, and together they reach exactly `rand_b` (and the 11 seed bits on a new millisecond). The same for `v7_from_parts` (12 + 62 bits, each time bit in its place) and for `v4_from_bytes` and `v8_from_bytes` (20 000 values, six fixed bits). |
| 6 | Every byte at every position of each lenient form, and 1 MiB of text | `every_byte_at_every_place_of_every_form_against_a_model` (U48) in `tests/uuid.rs`: the reviewer's nine spellings; every byte value written over and put in at every position, one byte taken out, a 2-byte and a 4-byte character over and before every position; then 1 MiB of six fill bytes, plain, in braces, after `urn:uuid:` and after a valid UUID. More than 180 000 texts. `parse`, `parse_bytes`, `FromStr`, `TryFrom` and `parse_lenient` must give the code, the `position` and the `length` of a model written from the docs. (`tests/uuid_props.rs` had the four accepted forms with all 256 bytes, but compared only "read or not" and part of the codes.) |
| 7 | `Display` with a precision and with `+` and `0`, both types, compared with `str` | `display_flags_are_those_of_a_str` in `tests/uuid.rs` (U51) and in `tests/ulid.rs` (L31): 13 fixed formats (`+`, `#`, `0`, precision 0 to 65 535, fills of 1, 2 and 4 bytes and NUL) and 2 × 1 800 (UUID) or 2 × 1 050 (ULID) width × precision pairs, for five values each; `Debug` with flags. |
| 8 | Tokens of 1 MiB and of lengths just below the overflow limit | `tokens_of_a_mebibyte` (1 MiB, + 1, + 2: length, alphabet, read back by the strict decoders, all 256 byte values present) and `the_last_length_that_fits_and_the_first_that_does_not` (`usize::MAX / 4 * 3 + 2` and the three below it give `alloc.failed`, one more gives `too_long`; for hex `usize::MAX / 2` and one more) in `tests/random_token.rs`, both R16. Every huge length there is above half the address space, so no memory is touched whatever the kernel's settings. |
| 9 | Clock: 2^48 - 1 ms plus 999 999 ns, and the far ends of `SystemTime` | `src/util/clock.rs` is not a file of this package, so the test drives the clock checks through the ULID generator: `the_clock_at_its_limits` (L30) in `src/ulid/monotonic.rs`. The last nanosecond is taken and gives 2^48 - 1; one nanosecond more is `too_far`; 1 ns before 1970 is `before_epoch`; 999 999 ns after 1970 is millisecond 0; the largest and the smallest `SystemTime` of the platform (found by walking until `checked_add` and `checked_sub` refuse 1 ns more) give the two errors, with the state untouched. |

---

## 4. Catalogue items whose rule changed

| Item | Old | New | Why |
|---|---|---|---|
| U19, U22, U23, U24, U26 | `invalid_length`, no attribute | `invalid_length` with the attribute `length`: the length in bytes of the text or slice given | C2. |
| L7 | `invalid_length` (the attribute was there, not in the catalogue) | the same, with `length` named | C2: the catalogue should name it for both. |
| L13, L14 | Same millisecond, or a clock that went back: the last ULID plus 1 | The same inside one running program. In the child of a `fork`, the first call of `next` or `Ulid::monotonic` is a first call: the clock and fresh random bits. `next_from_parts` as before. | C1. |
| L16 | Full random part and the same millisecond: `exhausted` | The same inside one running program. A child that got a full state by `fork` starts again and does not fail. | C1. |
| L19 | "Clock before 1970, past 2^48 - 1: the `xbase.clock.*` errors" | The same, and the test must drive them through `next` or `monotonic` and compare the state | C3. |
| U8, U9 | Same millisecond, or a clock that went back: the counter goes up by 1 | The same inside one running program. In the child of a `fork`, the first call of `next` or `Uuid::v7` moves the time 1 ms past the copied time and sets the counter afresh. `next_from_parts` as before. | C1. |
| R16 | `token(usize::MAX)` gives `Err`, no abort (docs: "does not stop the program for any length") | The same result for every length xbase can judge. The promise in the docs is now: an error when the length does not fit or the memory is refused; nothing is said for an operating system that grants memory it does not have. | C5. |

Outside the catalogue, for the orchestrator (not files of this package):

- **Proposal 6, row T9**: "v7 and monotonic ULID: one locked state per process; fork children differ in the random bits." It was false for ULID. Proposed: "v7 and monotonic ULID: one locked state per process. The state notes the ID of the process; in a fork child v7 moves 1 ms ahead with a fresh counter and 62 fresh bits, and monotonic ULID starts again with 80 fresh bits."
- **Proposal 5.3, "Fork"**: "Parent and child may then use the same time and counter values" is now true only at the last millisecond and for `next_from_parts`.
- **Proposal 5.3 and 5.4**: the state is `(u64, u16)` and "(last time, last random)" there; both now also hold the "started" flag and the program ID.
- **PLAN 5.2**, the row of words allowed nowhere: `process` now has one exempt line in `src/uuid/v7.rs`.
- **`docs/security.md`** (wave 3): the two limits (Q1, and what the program-ID check cannot see).

---

## 5. New catalogue items proposed

UUID, after U45:

- **U46.** `next` and `Uuid::v7` in the child of a `fork` (state copied, another program ID): the time is the copied time plus 1 ms, or the clock when that is later; the counter is the seed of the call; the UUID is above every UUID made before the `fork`. At the last millisecond the counter goes on; with a full counter there, `exhausted` and the state unchanged. The parent counts on.
- **U47.** `next_from_parts` in the child of a `fork`: the same UUID as in the parent for the same arguments; the note of the program is not read and not written. A state built only by `next_from_parts` holds no note, and the first `next` counts on.
- **U48.** `invalid_length` carries `length`: the length in bytes of the whole text given (braces counted) or of the slice. Every byte at every position of the nine spellings gives the code, `position` and `length` of the model.
- **U49.** Random step sequences from ordinary and border states give exactly the 128 bits, or the error, of the state step of proposal 5.3.
- **U50.** Each of the 80 random input bits reaches at most one output bit and no two share one; the first two bytes are unused in the same millisecond.
- **U51.** `Display` with a precision and with `+`, `0`, `#` gives what the same format gives for the text as a `str`; `Debug` takes no flag.

ULID, after L25:

- **L26.** Random source failure (injected) through `next` and `monotonic`: the error; the program ID and the clock are not asked; the state is unchanged and the next good call is the last ULID plus 1.
- **L27.** `next` and `Ulid::monotonic` in the child of a `fork`: the time of the clock and the random bits of the call, for every clock, also when the copied state is full; never the copied ULID plus 1. The parent counts on.
- **L28.** `next_from_parts` in the child of a `fork`: as U47.
- **L29.** Poisoned generator lock: recovered, the mark is cleared, no value skipped or repeated (the ULID twin of U16).
- **L30.** The clock at its limits through the generator: 2^48 - 1 ms plus 999 999 ns is taken; 1 ns more is `too_far`; 1 ns before 1970 is `before_epoch`; the far ends of `SystemTime` give the two errors.
- **L31.** As U51, for `Ulid`.

---

## 6. Additions and changes that can be seen from outside

No public signature changed and none was added.

- `xbase.uuid.invalid_length` has the attribute `length` (C2).
- Three error messages changed (table in C2).
- `{:?}` of `UuidV7Generator` and `UlidGenerator` shows one more field, `user`.
- `Ulid::monotonic`, `UlidGenerator::next`, `Uuid::v7` and `UuidV7Generator::next` behave differently in the child of a `fork` (C1). Inside one running program nothing changed: the model tests and the thread tests that were there pass unchanged.
- Each of those four calls makes one more system call on Linux (`getpid`).

Inside the crate: `pub(crate) fn uuid::program_id() -> u32`; private `UlidGenerator::next_with`, `UlidGenerator::step`, `ulid::monotonic::shared_next`; `UuidV7Generator::advance`, `next_with` and `uuid::v7::shared_next` take one more argument. No new lint allowance; `tools/clippy-allow.txt` is unchanged.

---

## 7. Not done, and uncertain

1. **The first ULID of a child can be below the IDs made before the `fork`** (112 of 300 rounds in the real run). That is the ruling as written, and the docs say it in bold. If the orchestrator prefers the order kept along a line of forks, the v7 rule works for ULID too: the copied time plus 1 ms (or the clock, when later) and fresh random bits. It is a change of one line in `step` and of the expected values in three tests. It was not done because the ULID spec has no rule that lets the time run ahead of the clock, and because the ruling is explicit.
2. **C5, `random::bytes`:** the same sentence should be softened there; `src/random/mod.rs` is not in this package's file list.
3. **Q2 (one unexplained `check.sh: FAILED` in the review):** not seen here. `tools/check.sh` was run in full with its output kept and passed; `cargo test` was run 20 times (12 in one loop, which the machine stopped at its time limit, and 8 in a second) and passed 20 times, 1 036 tests each.
4. **`std::process::id()` on wasm** panics by my memory of the std sources; the sources are not installed on this machine, so this was not read here. The `cfg` makes the question moot: the call is not compiled for that target. The three other targets type-check and pass clippy with the gate.
5. **The program-ID check has the two blind spots** named under C1. Both need the same number twice, so neither is reached by a plain `fork`.
6. **Nothing was run on any platform but Linux x86-64.**
