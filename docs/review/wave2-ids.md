# Wave 2 review: UUID, ULID, tokens

Reviewer: independent (built none of this code). Date: 2026-11-22.

Scope: `src/uuid/`, `src/ulid/`, `src/random/token.rs`, `src/util/clock.rs`, `src/util/alphabet.rs`. Every line was read against `PLAN.md`, the proposal (3.4 to 3.6, 4.4, 5.2 to 5.4, 6, 7.6 to 7.8, 8.2, 8.3) and `foundation-notes.md`. All probes were run in a scratch copy, release build, Linux x86-64, 4 cores.

Counts: 1 critical, 0 major, 4 minor, 2 questions.

## Findings

### C1 — critical — after `fork`, parent and child give the same monotonic ULID

File: `src/ulid/monotonic.rs`, lines 59 to 69 (`Ulid::monotonic`) and 196 to 218 (`next_from_parts`). Also the threat list, proposal section 6, row T9.

What is wrong. The shared state (last time, last random part) is plain memory, so a `fork` copies it. In the same millisecond, or for as long as the clock is at or behind the stored time, the next ID is "last plus 1" and uses no fresh random bits. Parent and child therefore return the identical ULID. Row T9 says "fork children differ in the random bits". That is true for UUID v7 (62 fresh bits in every ID) and false for the monotonic ULID. The ULID docs do not mention `fork` at all; the UUID docs do.

What was run. `tests/pz_fork.rs` in the scratch copy: the test crate (not the library) calls `fork` from libc. Each round: one `Ulid::monotonic()` and one `Uuid::v7()`, then `fork`, then one of each in the parent and in the child. 300 rounds, 2 ms apart.

Result: in 170 of 300 rounds the parent and the child returned the same ULID. Example:

```
before fork 01M808GF4AK03S6KAG46B6SKDT
parent      01M808GF4AK03S6KAG46B6SKDV
child       01M808GF4AK03S6KAG46B6SKDV
```

In the same 170 rounds the v7 UUIDs had the same time and counter but different random bits, so no UUID was equal (0 of 300), as the UUID docs promise.

How it is reached in real use. A server that makes one ID and then forks workers (pre-fork servers, daemonising, any `fork` without `exec`). The window is the rest of the millisecond of the last ID, or, after the clock stepped back, the whole size of the step. During that window every worker makes the same run of IDs: last+1, last+2, and so on. The same holds for a `UlidGenerator` value copied by `fork`.

Suggested fix, in order of strength:

1. Keep the process ID in the state and, when it has changed, treat the call as a first call (fresh random part, time not below the stored time). This needs `std::process::id()`, a word the plan bans in library code, so it needs a one-file exception from the orchestrator. The same check would also be right for `UuidV7Generator`, though v7 does not need it.
2. If that is refused: say it plainly in the docs of `Ulid::monotonic`, `UlidGenerator` and the module ("after a fork, parent and child give the same IDs until the clock has passed the time of the last ID; make the first ID after a fork with `Ulid::new`, or do not use the monotonic form in programs that fork"), and correct row T9.

Either way add the `fork` test (it can live in an integration test, where `unsafe` is not forbidden) or, without it, a unit test that copies the state by hand.

### C2 — minor — `invalid_length` has an attribute `length` for ULID and none for UUID

Files: `src/ulid/codec.rs` lines 148 to 154 (has `.with_attr("length", text.len())`); `src/uuid/parse.rs` lines 218 to 223 and `src/uuid/mod.rs` lines 268 to 276 (none).

What was run. `tests/pz_parse.rs` prints every distinct error text. ULID: `... [xbase.ulid.invalid_length, invalid_input] length=27`. UUID: `... [xbase.uuid.invalid_length, invalid_input]` with no attribute, for text and for `from_slice`.

The two modules answer the same mistake in two shapes. A length is not input, so either is safe. Suggested fix: add `length` to the three UUID places (text, lenient text, `from_slice`) and name it in the UUID error table, as the ULID table does. Smaller differences of the same kind, for one pass: the UUID error table has no "Kind" column and the ULID table has one; the UUID message says "a byte that is not a hex digit", the ULID message says "a character that is not in the ULID alphabet" though the position is a byte offset and `parse_bytes` can meet a byte that is no character.

### C3 — minor — no test drives a clock error or a random error through the ULID generator

File: `src/ulid/monotonic.rs`, test `a_clock_error_is_handed_on_before_the_state_is_touched` (lines 262 to 272), which is the test that names L19.

The test calls only `clock::millis_of` on two times. It never touches a `UlidGenerator`, so it would still pass if `next` or `monotonic` wrote the state before reading the clock. The UUID side has real seams (`next_with`, `shared_next`) and tests both failures on both paths (`a_random_failure_changes_nothing`, `a_clock_failure_changes_nothing`, `the_clock_is_read_inside_the_lock`). By reading, the ULID code is right today: random bytes first, outside the lock; then the clock, with `?`, before any store. It is only untested.

Suggested fix: give `UlidGenerator` the same private `next_with(random: Result<u128>, clock: impl FnOnce() -> Result<u64>)` and a `shared_next`, and port the three UUID tests.

### C4 — minor — the poison mark is cleared in one module and kept in the other

Files: `src/uuid/v7.rs` lines 101 to 102 (`unwrap_or_else(PoisonError::into_inner)` then `clear_poison()`); `src/ulid/monotonic.rs` line 66 (no `clear_poison`).

Nothing can be seen from outside: both recover on every call (the existing poison tests pass for both). It is a difference between two files that should be one pattern. Suggested fix: pick one; `clear_poison` is the tidier.

### C5 — minor — the docs of `token` promise more than Linux can keep for very large lengths (not run)

File: `src/random/token.rs` line 27: "The call does not stop the program for any length."

What was run: lengths whose text size overflows `usize` give `xbase.encoding.too_long` before any allocation (`usize::MAX`, `usize::MAX - 1`; for hex also `usize::MAX / 2 + 1` and above). Lengths from 2^47 to `isize::MAX` give `xbase.alloc.failed`. All are errors, none a panic or abort.

What was not run: lengths between the free memory and the limit the kernel refuses outright. `random::bytes` reserves, then writes zeros over the whole buffer, then fills it. Where the kernel grants memory it does not have (`vm.overcommit_memory = 1`, or a container limit below the machine's memory), the reserve succeeds and the program is killed while the pages are written. I did not run this, so as not to bring down the machine other agents share. The sentence is true for the allocator saying no; it cannot be true for the kernel killing the process. Suggested fix: soften the sentence ("fails with an error when the memory is refused"), here and in `random::bytes`.

## Questions (not confirmed)

**Q1. `fork` while another thread holds one of the two locks.** `Uuid::v7` and `Ulid::monotonic` hold a `Mutex` for a clock read and a few integer steps. If a program with several threads forks at the instant another thread holds it, the child's copy stays locked and the child's first call would wait for ever. This is the general rule for `fork` in programs with threads, the window is some tens of nanoseconds, and I did not reproduce it. Worth one line in the docs next to the fix for C1.

**Q2. One run of `tools/check.sh` ended with `check.sh: FAILED`,** on a fresh copy of the repository, while my probes were idle. I had kept only the last 25 lines, all `ok`. Four more runs all passed. The cause is unknown and may be outside this scope (a test that depends on timing, or the first cold build). Someone should run the script a few times with the full output kept.

## Checked and found sound

Differential tests against Python (`uuid` module of Python 3.13.18):

- 49 414 UUIDs: nil, max, every single bit set and cleared, and 12 random values for each of the 16 version numbers times all 256 values of byte 8, plus the largest and smallest v1 and v6 times. For each: `Display`, `to_simple`, `to_urn`, `to_upper`, `encode_into`, `Debug`; `parse` in both cases, `parse_bytes`, `FromStr`, `TryFrom`; `parse_lenient` on eight spellings; `as_bytes`, `to_bytes`, `from_slice`, `from_bytes`, `to_u128`, all `From` impls; `version_number`, `variant`, `version` (Python gives `None` for a variant that is not RFC, as xbase does); `gregorian_ticks`, `clock_sequence`, `node`, `unix_millis` for v1 and v7 from Python's own fields, for v6 from a formula written in the probe; `None` for every other version; `is_nil`, `is_max`; `Uuid` to `Ulid` and back. 0 differences.
- Order: for 49 413 neighbouring pairs, `Ord` of `Uuid` equals the order of the `u128`, the bytes, the lower-case text, the simple text, the upper-case text, and of the `Ulid` made from it and its text. 0 differences.
- 200 395 ULIDs against a slow divide-by-32 codec in Python: 0, max, 2^80 − 1, 2^80, 2^48 limits, every single bit set and cleared, every 2^k − 1, 200 000 random. Encode, `parse` both cases, `parse_lenient` with `l`/`I` for 1 and `O`/`o` for 0, `parse_bytes`, time and random parts, `from_parts`, bytes, order against text. 0 differences.

Parsers, against a model written in the probe from the docs (`tests/pz_parse.rs`):

- UUID: 807 919 changed texts built from nine base forms (hyphenated, simple, URN, braces, `URN:UUID:{…}`, braces around 32 digits, `{urn:uuid:…}`, `urn:uuid:` before 32 digits, upper case): every byte value at every position, one byte removed, one added at every position and at the end, pairs of changes at every two positions, and eight characters of 2 to 4 bytes written over, in place of, and before every position. Then 3 001 632 more: lengths 0 to 50 with ten fill bytes, 1 MiB of six fill bytes (also inside braces and after `urn:uuid:`), 3 000 000 random strings of structural pieces, and 1 122 prefix/body/suffix mixes with white space, NUL and stray braces. `parse`, `parse_bytes`, `FromStr`, `TryFrom` and `parse_lenient` gave the model's code and position every time. So: strict mode takes the one 36-byte shape only; the order length, hyphens, digits holds; in lenient mode braces, length, prefix, hyphens, digits holds; positions count the brace or prefix. No panic.
- ULID: 4 481 352 texts: every byte at every position of six base texts, each combined with nine bytes at four other positions; removals, insertions, multi-byte characters; lengths 0 to 50; 1 MiB; 3 000 000 random texts. Order length, first bad character, overflow holds in both modes. `length` and `position` are right every time. No panic.
- Leaks: every distinct `Display`, `Debug`, `{:#}`, report, attribute, context and message of every error above was collected with digits masked: 6 shapes for UUID, 3 for ULID. All are fixed sentences plus `position` or `length`. No input byte appears anywhere.

Generators (`tests/pz_gen.rs`), against a state step written in the probe from proposal 5.3 and 5.4:

- v7: 24 000 000 random steps in 4 000 walks (times 0, 1, 2^48 − 2, 2^48 − 1, 2^48, `u64::MAX`, back by 1 ms and by 5 years, forward; seeds all ones, zero, `0xF7FE`, random). 14 673 278 `Ok`, 7 640 561 `exhausted`, 1 686 161 `too_far`, 786 counter roll-overs. The library gave the model's exact 128 bits or the model's error at every step; every `Ok` was above the one before, as number and as text.
- v7 boundaries: 138 240 steps from every start state in {0, 1, 2, 2^48 − 3, 2^48 − 2, 2^48 − 1} × counter {0, 1, 0x7FE, 0x7FF, 0x800, 0xFFD, 0xFFE, 0xFFF}. Same result. At the last millisecond with a full counter: `xbase.uuid.exhausted` for every later time, state unchanged, repeated calls keep failing the same way; from 2^48 − 2 exactly 2 × 2 049 IDs come before the error.
- v7 bit layout: each of the 80 input bits flipped alone. On a new millisecond the low 11 bits of the first two bytes land in the counter and nowhere else; in the same millisecond those 16 bits change nothing; the last 62 bits land in `rand_b` one to one; the top two bits of the third byte are dropped. No input bit reaches two output bits. `v7_from_parts`: 12 + 62 bits, each time bit in its place. `v4_from_bytes` and `v8_from_bytes` change exactly the six fixed bits (200 000 random values).
- ULID: 24 000 000 random steps (14 728 986 `Ok`, 4 062 450 `exhausted`, 2 522 404 `too_far`, 2 686 160 `invalid_parts`) and 108 864 boundary steps. Exact agreement; every same-or-earlier time gave exactly last + 1 with the time part untouched; no error changed the state; check order time, random, exhausted holds.

Threads (`tests/pz_conc.rs`): 30 runs each of 16, 32 or 64 threads × 20 000 calls, 22 400 000 IDs for `Uuid::v7()` and 22 400 000 for `Ulid::monotonic()`. No duplicate. Each thread's own list increases. With a shared sequence number taken before and after each call: for every call, every ID whose call had returned before this one began is smaller (22 399 954 and 22 399 951 calls had such a predecessor). 2 000 000 `v7()` calls in a row on one thread took 1 780 ms; the time in the last ID was 0 ms ahead of the clock.

Locks, by reading: in both modules the random bytes are read before the lock is taken; inside the lock are one `SystemTime::now`, integer steps and, on an error, building the error. Nothing there can block. A random failure returns before the lock; a clock failure returns before any store; `exhausted` returns before any store.

Formatting (`tests/pz_fmt.rs`): for five values of each type, 27 fixed format strings (width, fill with ASCII, 2-byte, 4-byte and NUL fill characters, all three alignments, precision 0 to 65 535, `#`, `0`) and 2 000 width × precision pairs gave exactly what the same format gives for the text as a `str`. `+` changes nothing; `0` pads with spaces on the right, as for a `str`. `Debug` ignores every flag in both types and nests correctly in `Option` and `Vec` with `{:#?}`. A writer that fails after 0 to 59 bytes gives `Err`, never a panic. Both types behave the same.

Tokens (`tests/pz_token.rs`): lengths 0 to 5, 15 to 17, 31 to 33, 255 to 257, 4 096, 1 MiB, 1 MiB + 1, 1 MiB + 2: right length, right alphabet, decodes back to that many bytes, no padding; the last character has zero spare bits (2 000 draws of 1 and of 2 bytes); every symbol appears at 4 096 bytes. Seventeen huge lengths: all errors (see C5). By reading: the length check comes before the allocation and before the source is touched; the raw bytes are wiped (whole capacity, then `black_box`) on success and when the encoder fails; when the draw fails `fill` has zeroed the buffer. What cannot be seen from a test: that the wipe survives the optimiser, and copies the encoder may have left in registers or on the stack.

Clock (unit test added in the scratch copy): 2^48 − 1 ms plus 999 999 ns is accepted and gives 2^48 − 1; 2^48 ms is `too_far`; 1 ns before 1970 is `before_epoch`; the largest and the smallest `SystemTime` of this platform give `too_far` and `before_epoch`; parts of a millisecond are cut off. The clock errors carry no attribute and no cause. Everything that reads the clock (`Uuid::v7`, `UuidV7Generator::next`, `Ulid::new`, `Ulid::monotonic`, `UlidGenerator::next`) passes these errors on with `?` before any state is written.

Docs: both modules say plainly that an ID is not a secret and point to `random::token`; the UUID module states the in-process promise, that the time can stay behind or run ahead, that nothing holds across programs, and the Windows and wasm behaviour; the ULID module states that the next monotonic ID follows from the last, that order holds inside one running program, and the Windows and wasm behaviour. Missing: `fork` in the ULID docs (C1). The numbers in the docs were recomputed: 2 049 IDs at least per millisecond, year 10889, −12 219 292 800 000 for v1 ticks 0.

Error codes: every code and kind seen in the probes matches the table in proposal 4.4 (`invalid_*` and `overflow` are `InvalidInput`, `invalid_parts` is `InvalidArgument`, both `exhausted` are `Exhausted`, both clock codes are `OutOfRange`). `tests/error_codes.rs` passes. Both modules read random before the clock, so on a platform with no source both fail with `xbase.random.unsupported` first.

The existing test suite passed in the scratch copy.

## Missing tests

1. Parent and child after `fork` (C1).
2. Clock and random failures through `UlidGenerator::next` and `Ulid::monotonic` (C3).
3. A model check of both generators over random step sequences; the present tests are scripted cases.
4. Real-time order across threads (an ID from a call that returned earlier is smaller), for both types. The present thread tests check only "no duplicate" and "each thread's list increases".
5. v7: each input bit reaches at most one output bit, and the first two random bytes are unused in the same-millisecond path.
6. Every byte value at every position of each lenient UUID form (the strict form has it), and text of 1 MiB.
7. `Display` with a precision and with the `+` and `0` flags, for both types, compared with `str`.
8. Tokens of 1 MiB and of lengths just below the overflow limit (`usize::MAX / 4 * 3 + 2` for base64 gives `alloc.failed`, not `too_long`).
9. Clock: 2^48 − 1 ms plus 999 999 ns, and the far ends of `SystemTime`.

## Could not check

- Windows, wasm and other non-Unix targets: read only, nothing run.
- A failing OS random source through the public functions (no seam in an integration test); covered for UUID by the existing unit tests, for ULID by reading only.
- Memory after a wipe.
- `token` with lengths between free memory and what the kernel refuses (C5).
- Q1 and Q2 above.
