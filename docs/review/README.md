# How xbase 2026.11.0 was reviewed

The release was renumbered from 2026.11.0 to 2026.12.0 on 2026-12-24, because it slipped into December. Only the version number changed; the library code is the code that was reviewed. The records here keep the number they were written with.

An index of the review records in this directory, for a reader who wants to know what was looked at, what was found, what was done about it, and what nobody checked.

Every number here was taken from the record it points to, or measured on the final tree.

## Contents

1. The process
2. The rounds
3. Findings by severity
4. What was fixed
5. What is an accepted limit
6. What was not verified
7. The state at the end

---

## 1. The process

The library was built in work packages, each by one agent, in waves. After each wave an independent reviewer went over it: an agent that had built none of the code it read. A reviewer read its scope against the plan ([`../plan/PLAN.md`](../plan/PLAN.md)) and the proposal, wrote probes of its own in a scratch copy, ran them, and wrote down what it ran and what it saw. A reviewer changed nothing in the repository but its own record.

The findings then went to a fix agent. The rule for a fix: it is closed only by a test that fails on the old code and passes on the new. Where a finding could not be fixed, it became a limit that the documents state.

Severity, as the final security review defines it: **critical** is a hole an outside party can use against a correct program; **major** breaks a written promise under conditions that do happen; **minor** needs an unusual condition, or is a limit that the documents must state.

## 2. The rounds

| Round | Record | Reviewer's scope | Fix record |
|---|---|---|---|
| Wave 1, reviewer 1 | [`wave1-errors-logging.md`](wave1-errors-logging.md) | Errors, the shared helpers (escaper, civil date, clock), logging, the check script | [`wave1-fixes-errors-logging.md`](wave1-fixes-errors-logging.md) |
| Wave 1, reviewer 2 | [`wave1-encodings-random.md`](wave1-encodings-random.md) | Hex, base64, base32, the random source, `ct`, `Secret`; the machine code of `ct::eq` and the codecs | [`wave1-fixes-encodings-random.md`](wave1-fixes-encodings-random.md) |
| Wave 2 | [`wave2-ids.md`](wave2-ids.md) | UUID, ULID, tokens, the clock | [`wave2-fixes-ids.md`](wave2-fixes-ids.md) |
| Final security review | [`../security-review.md`](../security-review.md) | The whole library against the nine promises and the thirty threats of the plan; every earlier critical and major finding attacked again; machine code at seven optimisation settings; the system calls of a program that uses every module | [`final-fixes.md`](final-fixes.md) |
| Edge-case audit | [`edge-case-audit.md`](edge-case-audit.md) | Every item of the edge-case catalogue: is the test that names it a real test? 333 small changes were put into the code, one at a time, to see whether a test catches each. 38 cases the catalogue did not have. 120 400 000 hostile inputs. | [`final-fixes.md`](final-fixes.md) |

## 3. Findings by severity

| Round | Critical | Major | Minor | Other |
|---|---|---|---|---|
| Wave 1, errors and logging | 1 | 4 | 9 | 15 ways around the check script; 14 missing tests |
| Wave 1, encodings and random | 0 | 0 | 7 (2 of them questions, not confirmed by a run) | |
| Wave 2, IDs | 1 | 0 | 4 | 2 questions |
| Final security review | 0 | 1 | 5 | 12 limits to document; 6 sentences that said too much |
| Edge-case audit | 0 | 0 | 7 | 12 weak tests; 4 changes to the code that no test saw; 22 missing tests |
| **All** | **2** | **5** | **32** | |

The two critical findings:

- **B1 (wave 1).** A sink returned an error whose cause panicked when dropped; the panic got out of the log call. Fixed: everything that code of the caller made is dropped inside the caught region.
- **C1 (wave 2).** After a `fork`, parent and child returned the same monotonic ULID (170 of 300 rounds in the reviewer's run). Fixed: the generator state notes the running program, and a child does not count on from the copied state.

The five major findings: B2 and B3 (a `Display` of a foreign error that returns `Err` made a conversion and a report panic), B4 (dropping a long cause chain overflowed the stack), B9 (data in early log fields pushed later fields out of a line), and S3 (a half-written log line swallowed the next record).

What the audit's table says about the tests, before the last round: of 264 catalogue items, 209 were shown strong by a change to the code that the named test caught, 43 were judged strong by reading, 12 were weak, none was wrong. Of 328 changes that counted, the tests that name the item caught 315; 9 more were caught by another test; 4 were caught by no test.

## 4. What was fixed

Every finding of every round has an entry in its fix record, with the test that proves the fix.

- **Wave 1, errors and logging:** all 14 findings fixed; all 15 ways around the check script closed, each with cases in the self-test of the script.
- **Wave 1, encodings and random:** A1, A2, A4, A5 and A7 fixed in code or in the documents; A3 (a descriptor reused between the two checks) and A6 (`array::<N>()` on the stack) are stated limits.
- **Wave 2:** C1 to C5 fixed (C5, a sentence in the docs of `token`, was finished for `random::bytes` in the last round). Of the two questions, one became a stated limit (a `fork` while another thread holds a lock) and one (a single unexplained failure of the check script in the reviewer's run) was not seen again.
- **Final security review:** S1 to S6 fixed. S1 keeps a limit (wrapper types xbase does not know).
- **Edge-case audit:** D1, D2, D4, D5, D6 and D7 fixed in code. D3 (a cause whose `Display` panics) is a documented rule and a test, by the orchestrator's ruling. The 12 weak tests were made stronger, and each was shown to fail on the audit's change. The 4 changes that no test saw are caught now. The 22 missing tests were written.

Two things were changed twice. The escape set was widened after wave 1 and widened again after the audit, which also reversed an earlier ruling (variation selectors are escaped now). And the first ULID of a `fork` child: the wave 2 fix started it again from the clock, which could put it below the IDs made before the `fork` (112 of 300 rounds in the fix agent's run); the last round gave it the step of UUID v7, which keeps the order.

In the last round 27 fixes were put to the proof in the same way the audit worked: the fix was taken out again, or the audit's change was put in, and the named test was run and seen to fail. The table is section 8 of [`final-fixes.md`](final-fixes.md).

## 5. What is an accepted limit

The full list, with the reason for each, is section 5 of [`../security.md`](../security.md) (L1 to L23). In short:

- **Constant time** is written into the code, not proven on machine code. The machine code was read for one compiler on one target.
- **Wiping a secret** is best effort; a secret that is never dropped is never wiped.
- **`panic = "abort"`** cannot be caught; a caught panic still runs the program's panic hook; outside a log call a panic in code of the caller is not caught.
- **`fork`:** order holds inside one running program; the check goes by the process ID; a `fork` with several threads can leave a lock held in the child.
- **IDs and the clock:** the order holds except across a correction of the clock by more than 10 seconds backwards.
- **Memory:** a refusal is an error, but the error value itself needs a little memory, and over-commit can kill a program later.
- **The random source:** a descriptor reused between the two checks by code of the same program; a named pipe in the place of a device on systems without a known no-wait flag; systems without fixed device numbers take the first handle on trust.
- **Logging:** a half-written line stays; a writer that waits holds the call; long lines can mix with another program's output; redaction goes by key and type, not by content; a sink of your own gets fields as given; a line has a fixed size.
- **Errors:** a wrapper type xbase does not know is outside the cap on causes.
- **The escape set** is a fixed list from Unicode 16.0.

## 6. What was not verified

No record claims any of these. They are listed in the changelog, in `../security.md` (section 7) and here.

| Not verified | What stands in its place |
|---|---|
| **Any platform but Linux x86-64** (glibc, kernel 6.18). macOS, the BSDs, Android, Windows, wasm: nothing was run. | The library is type-checked and linted for one macOS, one Windows and one wasm target. |
| **32-bit targets.** | The length arithmetic was run with a 64-bit `usize` only. |
| **Linux kernels before 5.6.** | The documents say what is expected: the first call may wait; it cannot return weak bytes. |
| **Early boot,** a kernel that is not yet seeded. | The seeding step was run on a booted kernel; the reviews showed that it cannot be skipped when `/dev/random` is wrong or missing. |
| **The values of `O_NONBLOCK` for MIPS and SPARC** (`0o200`, `0x4000`), written from memory of the kernel headers; the generic value for the other listed architectures was run on x86-64 only. | A wrong value would make the open fail or wait; it cannot make xbase return bytes that are not from the device. |
| **A real `fork` inside the test suite.** Safe Rust cannot call `fork`. | The rule is tested on generator states copied by hand. A real `fork` was run by hand, outside the repository, by the wave 2 reviewer and by the wave 2 fix agent (300 rounds each). The final form of the ULID step was not run with a real `fork`. |
| **A change of the real system clock.** | The rule for a corrected clock is tested through the state step with a given clock. In the orchestrator's final review the public calls `Uuid::v7()` and `Ulid::monotonic()` were also run against a moved clock (section 8). The clock of the machine itself was not set. |
| **A real descriptor-reuse test through the public API inside the suite.** | Injected handles in unit tests; a real reuse was run by hand in two reviews. The race of a descriptor swapped twice during one read was never produced. |
| **`panic = "abort"`.** | Nothing was run with it. |
| **Timing.** No timing was measured. | The machine code was read: rustc 1.97.0, x86-64, optimisation levels 0 to 3, `s`, `z` and fat LTO; base32 and hex at levels 2 and 3 by a scan, not line by line. Not for Rust 1.85.0, not for another target. |
| **Memory after a wipe, in full.** | One test reads a wiped buffer through `/proc/self/mem` (Linux); the security review read the process memory after drops at every optimisation level. Registers, swap and core dumps cannot be checked this way. |
| **A program whose standard descriptors are closed and that is not started by the Rust runtime** (a library loaded by a C program). | A Rust program in that state was run and is a test. |
| **Lines longer than `PIPE_BUF` mixing between two programs.** | Not reproduced; it follows from how pipes work. |
| **The escape set against the Unicode data files.** | The four copies of the set are compared with each other for every scalar value. The ranges were written from the Unicode 16.0 lists, without the network. In the orchestrator's final review the set was compared with the Unicode 15.1 tables of Python: every control, format and separator character except the plain space is in it. The 16.0 data files were not used. |
| **43 catalogue items** were judged strong by the audit by reading, not by a change to the code. | They have tests with assertions. |
| **Clippy on Rust 1.85.0.** | Clippy runs on the current toolchain and reads `rust-version`; the 1.85.0 toolchain builds and runs the tests. |
| **One ULID test value** (`01ARYZ6S41` for the time 1 469 918 176 385) is computed, not compared with the reference implementation. | |

## 7. The state at the end

Measured on the final tree, Linux x86-64:

| What | Number |
|---|---|
| Tests run by `cargo test` (rustc 1.97.0 and 1.85.0) | 1 127: 229 unit tests, 620 integration tests in 31 files, 278 documentation examples |
| Slow tests, run in a release build | 10, all passed |
| Runs of the whole suite in a row | 20, all passed |
| Catalogue items, each named in a test | 303: the 231 of the proposal and 72 added ([`../plan/catalogue-additions.md`](../plan/catalogue-additions.md)) |
| Cases in the self-test of the check script | 265 |
| Dependencies | 0 |
| `unsafe` blocks | 0 |
| Entries in the list of lint allowances | 2 (the method name `next` on the two generators) |

What differs from the plan, and why, is in [`../plan/deviations.md`](../plan/deviations.md).

## 8. The orchestrator's final review

After the last fix round was merged, the orchestrator read every line of library code outside the test modules (about 5 800 lines without comments, all 46 files under `src/`), in this order: the random source, `ct`, the log guard, both ID generators, `Secret`; the helpers, the three codecs and the rest of `random`; errors, UUID and ULID; the escaper, the log module and the line writer.

What was looked for: a path that returns random bytes without the two checks of the device; a buffer left filled after an error; a branch or a table lookup on a data byte in a codec; arithmetic that can wrap into a wrong length; a lock held while code of the caller runs outside the log guard; a recursion whose depth an input sets; a place where input bytes reach an error text or a log line without the escaper; a decoder that takes two texts for one value.

**Result: no finding.** Nothing was changed in the code after this read.

Two checks were added to what the rounds above did:

- The escape set was compared with the Unicode 15.1 tables that come with Python: every control, format, line separator, paragraph separator and space separator character except U+0020 is in the set (see section 6).
- **A moved clock, through the public calls.** A scratch program outside the repository called `Uuid::v7()` and `Ulid::monotonic()` while a small preloaded C library added an offset to what `clock_gettime` returns for the real-time clock. All 11 checks passed: 5 seconds back keeps the order and the old time; 1 hour back makes both generators take the corrected clock, and the order holds again from there; a clock one year ahead that is then set right brings both back to the real time (they do not stay in the future); 100 000 more IDs of each kind were all in order.
- **A real `fork` was not run.** Two scratch programs for the final ULID step (500 rounds, both generators) were written outside the repository: one that calls `fork` from Rust, one that calls it from Python around a small wrapper library with no `unsafe`. The permission rules of the build environment refused to run both. The entry in section 6 stands as it is: the final step is tested on copied states only. The owner of the project was asked and accepted this as a stated limit of 2026.11.0 (2026-11-23).

The full release check (`bash tools/check.sh --release`) was run on the merged tree and ended with `check.sh: all checks passed`; the suite ran 1 127 tests with 0 failures.
