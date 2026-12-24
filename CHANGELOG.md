# Changelog

xbase uses calendar versions: `YEAR.MONTH.PATCH`. Within one calendar year releases only add things; a breaking change can only come with the first release of a new year. An error code, once released, keeps its text and its meaning.

## Planned

- **macOS and Windows, run in CI.** 2026.12.0 is tested on Linux only. The code is type-checked and linted for one macOS, one Windows and one wasm target, but no test run on them stands behind this release.
- **Random numbers on Windows.** Not supported in 2026.12.0: every random function returns an error there. Safe Rust with the standard library alone cannot reach the random source of Windows. The plan is to wait for `std::random` to become stable.

## 2026.12.0

The first release.

### What it is

The foundation library of its family: the other libraries return its error type, log through it, and take their IDs and encodings from it. No dependencies, no build script, no `unsafe`; Rust 1.85, edition 2024.

- **Errors.** `Error`, `ErrorKind`, `Result`, `Context`, `Attr`, `Report`: one error type, one pointer wide, with a kind to branch on, a stable text code (`library.area.name`), a message, context frames, small typed attributes and a cause. Conversions from eleven error types of the standard library. `Display` is one escaped line; `Debug` is the report.
- **Secrets.** `Secret<T>` and `Wipe`: `Debug` prints `Secret([redacted])`, there is no `Display`, a log field is always `[redacted]`, and the buffer is overwritten on drop. `ct::eq` compares without stopping at the first difference.
- **Encodings.** `hex`, `base64` (standard and URL-safe, padded and not), `base32` (RFC 4648, base32hex, Crockford), each with `encode`, `decode`, `encode_into`, `decode_into` and length functions. Canonical by default; lenient behaviour (optional padding, white space, any case) only by name.
- **Random.** `ready`, `fill`, `bytes`, `array`, `u8` to `u128`, `bool`, `f64`, `below`, `between`, `between_i64`, `shuffle`, `choose`, `token`, `token_hex`. Every byte comes from the kernel, or the call fails.
- **IDs.** `Uuid`: versions 4 and 7 are generated, version 8 is built from caller bytes, every version is parsed and inspected. `Ulid`: `new` with 80 fresh random bits, `monotonic` by the rule of the ULID spec. `UuidV7Generator` and `UlidGenerator` for a state of your own, with `next_from_parts` for a clock and bytes of your own.
- **Logging.** `Level`, `LevelFilter`, `Record`, `Field`, `Value`, `ToValue`, the `Sink` trait, `Logger`, a logger for the program and one per thread (`scoped`), six macros, `TextSink`, `JsonSink`, `MemorySink`, key-based redaction, counters for records that were lost. Off until the program turns it on.

No public function panics, for any input.

### What it promises

1. Random bytes come from the kernel, or the call fails. There is no weaker fallback anywhere in the code.
2. A random device that was replaced, or a file handle that was closed and reused, is caught on the next call.
3. No decoder accepts two different texts for the same bytes, unless its name says it is lenient.
4. No parser can be made to panic, read out of bounds, or allocate more than the size of its input.
5. No error made by xbase contains input bytes.
6. A `Secret` never appears in `Debug` output, in an error, or in a log line.
7. One log record is one line, and no record shares a line with another, also when a writer fails part of the way through a line. No control code, terminal escape or direction override passes from data into a log line or an error text.
8. A logging call never panics, never deadlocks and never returns an error to the caller.
9. xbase has no dependencies, no build script and no `unsafe`.

### What it cannot promise

- Constant time (`ct::eq`, the codecs) is written into the code, not proven on machine code. Safe Rust has no way to forbid the compiler from adding a branch. The machine code was read once, for rustc 1.97.0 on x86-64, at optimisation levels 0 to 3, `s` and `z`: no branch on a data byte and no table indexed by data on the success path. On the failure path the time tells where the first bad character is.
- Wiping a secret is best effort. Copies made before the wipe, by moves or by the allocator, are not reached. A secret that is never dropped (`mem::forget`, a leak, a `static`, `process::exit`, `panic = "abort"`, a signal) is never wiped.
- With `panic = "abort"`, a panic inside a log sink cannot be caught. Without it, a caught panic still runs the panic hook of the program; a hook that itself panics ends the program.
- Outside a log call, a panic in code of the caller (the `Display` or `Drop` of the cause of an error) is not caught: it passes through `{:?}`, `report()`, the conversion with `?` and the drop.
- An error wrapped in a type xbase does not know (a wrapper of your own, `Box<Box<Error>>`) and used as a cause is outside the cap of 1 024 causes and is dropped by recursion. `Box<Error>`, `Arc<Error>`, `Arc<dyn Error + Send + Sync>` and `io::Error` are taken apart, so the cap holds for them.
- **The order of generated IDs holds inside one running program, except across a correction of the clock by more than 10 seconds backwards.** A clock that reads more than 10 seconds behind the largest reading a generator has seen starts the generator again from that reading with fresh random bits. Up to 10 seconds, the generator keeps its time, and every monotonic ULID in that span is the one before plus 1.
- After a `fork` the generators do not continue the copied state: the first ID of a child has the copied time plus 1 millisecond (or the clock, when later) and fresh random bits, and is above every ID made before the `fork`. The check goes by the process ID and cannot see a child that was given the very ID its parent had. `next_from_parts` makes no check. Forking a program with several threads while another thread makes an ID or reads random numbers can leave a lock held in the child for ever.
- A buffer whose size comes from the input is asked for in a way that can fail, and a refusal is an error. The error value itself is allocated in the normal way; a program with no memory left at all is ended by the allocator. On Linux with memory over-commit, an allocation can succeed and the program be killed later.
- Other code in the same process that closes the descriptor of the random device and lets another file take its number during a read, between the two checks, is not caught.
- In a program that is not started by the Rust runtime and whose standard descriptors are closed, the kept handle of the random source can get the number 0, 1 or 2.
- A named pipe in the place of a random device makes the call hang on systems where xbase does not know the no-wait flag (everything but Linux and Android). It never returns bytes from a pipe.
- When a writer takes a part of a log line and then fails, the half line stays in the output as a broken line by itself; the next record begins with a line break. After a writer that panicked, the next record begins with a line break too.
- A log call waits for as long as its writer waits. Any code in the program can replace or remove the logger or change its level. A sink of your own gets every field as it was given: only a `Secret` is hidden from it.
- A log line longer than `PIPE_BUF` can interleave with the output of another process.
- The message of a log record is not searched for secrets, and neither is the text of a `display()` or `debug()` value. Redaction goes by the key of a field and by the `Secret` type. A key longer than 1 024 bytes is hidden without being read.
- With more than 20 large fields in one record, a field that is too long is cut to the room that is left, and fields that find no room at all are left out of the line (counted in `fields_dropped`).
- The escape set is a fixed list, taken from Unicode 16.0: every control, format and invisible character and every space but the plain one. A character of that kind added by a later version of Unicode is not escaped until the list is brought up to date.

All of them, with the reason for each, are in [`docs/security.md`](docs/security.md), section 5.

### Platform support

**2026.12.0 is tested on Linux only** (x86-64, glibc, kernel 6.18 on the build machine).

| Platform | Errors, encodings, `Secret`, `ct`, UUID and ULID parsing and `*_from_parts` | Logging | OS random; `Uuid::v4`, `Uuid::v7`, `Ulid::new`, `Ulid::monotonic`, `random::*` | Status |
|---|---|---|---|---|
| Linux, Android | works | works | works: `/dev/urandom`, checked as character device 1:9; `/dev/random` read once for seeding | **Linux: tested.** Android: same code, not tested. Kernels before 5.6: the first call may wait for entropy; not tested. Only x86-64 was run; the device-number check is the same on all Linux architectures by kernel design, but was not run elsewhere. |
| macOS, iOS, FreeBSD, OpenBSD, NetBSD, other Unix | works by design | works by design | by design: `/dev/urandom`, checked as a character device, and as the same device as the first time it was opened (device numbers are not compared with fixed values, they differ by system); no seeding gate (these systems block until seeded, or seed at boot) | **Not tested.** Type-checked and linted for `aarch64-apple-darwin`. |
| Windows | works by design | works by design (stderr, stdout, any `Write`) | **Not supported: every call returns `Err` with code `xbase.random.unsupported`.** It fails closed; nothing weaker is used. IDs can be built from caller-supplied bytes. | **Not tested.** Type-checked and linted for `x86_64-pc-windows-msvc`. |
| wasm32 (`unknown-unknown`, WASI), other non-Unix | pure code works by design | `SystemTime::now` may be unavailable or panic inside std on `wasm32-unknown-unknown`; there a record carries 1970-01-01 as its time and the clock is not read; generators with `next_from_parts` avoid the clock too | not supported: `Err(xbase.random.unsupported)` | **Not tested, not a target of this release.** Type-checked and linted for `wasm32-unknown-unknown` only. |

"Works by design" means the code has no platform-specific part there and compiles for the target; no test run stands behind it. The no-panic promise is made for Linux, macOS and Windows; on `wasm32-unknown-unknown` std itself may panic when a clock is read.

### What was verified

All of it on Linux x86-64, with rustc 1.97.0 and with rustc 1.85.0.

- **Tests.** `cargo test` runs 1 127 tests (229 unit tests, 620 integration tests in 31 files, 278 documentation examples) and 10 more that are marked slow and run by hand in a release build (`cargo test --release -- --ignored`). The whole suite was run 20 times in a row.
- **The edge-case catalogue.** Each of the 231 numbered items of the plan has a test that names it. 72 more items were added while the library was built, reviewed and audited; they are listed, each with its input and its required result, in [`docs/plan/catalogue-additions.md`](docs/plan/catalogue-additions.md). The check script reads both lists and counts all 303.
- **Every public entry point with hostile input.** `tests/never_panic.rs` has a row for each of the 181 public functions and methods, the 6 macros and the hand-written trait impls, and drives each with random, mutated, empty, oversized and non-UTF-8 input. `tests/api_surface.rs` pins the list, and fails when the sources declare something that is not on it.
- **No input in errors, no secret in output.** `tests/no_leak.rs` puts marker bytes at every position of the input of every parser and decoder (28 base64 and 78 base32 option sets, the three hex presets, seven UUID and five ULID entry points, the two level parsers) and searches every surface of every error; a `Secret` goes through every field route of both log formats.
- **Three independent reviews, a final security review and an edge-case audit,** by agents that built none of the code they read: 2 critical, 5 major and 32 minor findings, 15 ways around the check script, and from the audit 12 weak tests, 4 changes to the code that no test saw, and 22 missing tests. Every one is closed by a test that fails on the old code, or is a stated limit. The audit put 333 small changes into the code, one at a time, to see whether the tests catch them; the tests that were found weak were made stronger and each was shown to fail on its change. The records, with an index, are in [`docs/review/`](docs/review/README.md).
- **The machine code.** `ct::eq`, the three decoders and the three encoders were built in release mode for x86-64 with rustc 1.97.0 and read by hand, twice. No branch on a data byte and no table indexed by data was found. This is a look at one compiler, not a proof.
- **Test vectors, compared with the official texts** on 2026-11-22: the 28 vectors of RFC 4648 section 10 (base64, base32, base32hex, base16); the ten UUIDs of RFC 9562 (appendix A.1 to A.6, B.1, B.2, and the nil and max UUIDs of sections 5.9 and 5.10); the alphabet, the example `01ARZ3NDEKTSV4RRFFQ69G5FAV`, the monotonic example (`01BX5ZZKBKACTAV9WEVGEMMVRZ`, then `...VS0`) and the largest ULID of the ULID spec. Each is in a test.
- **The check script.** `tools/check.sh --release`: build, tests, docs with warnings denied, clippy with warnings denied on four targets, formatting, Rust 1.85.0, and every rule of the plan; and its self-test, which applies each known way around a rule to a copy of the sources (265 cases). The script also reads the code inside doc examples, hidden lines included, and the tests.
- **Other implementations,** by the reviewers and outside the test suite: the codecs against Python's `base64`; 49 414 UUIDs and 200 395 ULIDs against Python's `uuid` module and a slow Crockford codec; both generators against a model over 24 000 000 random steps each; a real `fork`, by hand, before and after the fix.

### What was not verified

- **Any platform but Linux x86-64.** macOS, the BSDs, Android, Windows and wasm were not run. Three targets are type-checked and linted.
- **32-bit targets.** The length arithmetic was run with a 64-bit `usize` only.
- **Linux kernels before 5.6,** and **real early boot**: the seeding step was run on a booted 6.18 kernel only.
- **The values of `O_NONBLOCK` for MIPS and SPARC** (`0o200` and `0x4000`) were written from memory of the kernel headers and were neither run nor compared with the headers. For the other architectures on the list (32-bit x86, ARM, AArch64, RISC-V, s390x, PowerPC, LoongArch) the value of the kernel's generic header is used; only x86-64 was run. A wrong value on one of them would make the open fail or wait; it cannot make xbase return bytes that are not from the device.
- **Machine code for another compiler, target or optimisation level.**
- **`panic = "abort"`:** the documents were read, nothing was run with it.
- **Lines longer than `PIPE_BUF` mixing between two processes** was not reproduced.
- **The race between the two checks of the random device** (other code that closes and reuses the descriptor during a read) was not produced in a run; it follows from reading the code.
- **A real `fork` inside the test suite.** Safe Rust cannot call `fork`. The rule is tested on a generator state copied by hand; the first form of the fix was run with a real `fork` once, by hand, in the review. The final form (the first ULID of a child is above the IDs before the `fork`) was tested on the copied state only.
- **Memory after a wipe, in full.** One test reads a wiped buffer through `/proc/self/mem` while the test still owns it, in debug and release builds on Linux: all zeros. That a buffer which is freed right after the wipe was zeroed, and that no copy was made earlier, cannot be seen from a test.
- **The system clock itself was not changed.** The rule for a corrected clock was tested through `next_from_parts` and the inner step with a given clock, which is the code the real calls run.
- **One ULID test value is computed, not taken from the spec:** the time 1 469 918 176 385 with the text `01ARYZ6S41`. It is said to be used by the tests of the reference implementation; that was not checked.
- **Clippy on Rust 1.85.0.** Clippy runs on the current toolchain and reads `rust-version` from `Cargo.toml`; the 1.85.0 toolchain builds and runs the tests.

### Licence

Mozilla Public License 2.0 (`MPL-2.0`). xbase can be used in any program, open or closed; changes to xbase's own files are published under the same licence when distributed. No data and no code of others is bundled.
