# Changelog

xbase uses calendar versions: `YEAR.MONTH.PATCH`. Within one calendar year releases only add things; a breaking change can only come with the first release of a new year. An error code, once released, keeps its text and its meaning.

## Planned

- **macOS and Windows, run in CI.** 2026.11.0 is tested on Linux only. The code is type-checked and linted for one macOS, one Windows and one wasm target, but no test run on them stands behind this release.
- **Random numbers on Windows.** Not supported in 2026.11.0: every random function returns an error there. Safe Rust with the standard library alone cannot reach the random source of Windows. The plan is to wait for `std::random` to become stable.

## 2026.11.0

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
7. One log record is exactly one line. No control code, terminal escape or direction override passes from data into a log line or an error text.
8. A logging call never panics, never deadlocks and never returns an error to the caller.
9. xbase has no dependencies, no build script and no `unsafe`.

### What it cannot promise

- Constant time (`ct::eq`, the codecs) is written into the code, not proven on machine code. Safe Rust has no way to forbid the compiler from adding a branch.
- Wiping a secret is best effort. Copies made before the wipe, by moves or by the allocator, are not reached.
- With `panic = "abort"`, a panic inside a log sink cannot be caught. Without it, a caught panic still prints through Rust's default panic hook.
- Outside a log call, a panic in code of the caller (the `Display` or `Drop` of the cause of an error) is not caught.
- IDs are in order inside one running program only. After a `fork` the generators do not continue the copied state, and the first ULID of a child can be below the IDs made before the `fork`. Forking a program with several threads while another thread makes an ID or reads random numbers can leave a lock held in the child for ever.
- On Linux with memory over-commit, an allocation can succeed and the program be killed later.
- Other code in the same process that closes the descriptor of the random device and lets another file take its number during a read, between the two checks, is not caught.
- A named pipe in the place of a random device makes the call hang on systems where xbase does not know the no-wait flag (everything but Linux and Android). It never returns bytes from a pipe.
- A log line longer than `PIPE_BUF` can interleave with the output of another process.
- The message of a log record is not searched for secrets, and neither is the text of a `display()` or `debug()` value. Redaction goes by the key of a field and by the `Secret` type.
- With more than 20 large fields in one record, later fields can be left out of the line (counted in `fields_dropped`).

All of them, with the reason for each, are in [`docs/security.md`](docs/security.md), section 5.

### Platform support

**2026.11.0 is tested on Linux only** (x86-64, glibc, kernel 6.18 on the build machine).

| Platform | Errors, encodings, `Secret`, `ct`, UUID and ULID parsing and `*_from_parts` | Logging | OS random; `Uuid::v4`, `Uuid::v7`, `Ulid::new`, `Ulid::monotonic`, `random::*` | Status |
|---|---|---|---|---|
| Linux, Android | works | works | works: `/dev/urandom`, checked as character device 1:9; `/dev/random` read once for seeding | **Linux: tested.** Android: same code, not tested. Kernels before 5.6: the first call may wait for entropy; not tested. Only x86-64 was run; the device-number check is the same on all Linux architectures by kernel design, but was not run elsewhere. |
| macOS, iOS, FreeBSD, OpenBSD, NetBSD, other Unix | works by design | works by design | by design: `/dev/urandom`, checked as a character device, and as the same device as the first time it was opened (device numbers are not compared with fixed values, they differ by system); no seeding gate (these systems block until seeded, or seed at boot) | **Not tested.** Type-checked and linted for `aarch64-apple-darwin`. |
| Windows | works by design | works by design (stderr, stdout, any `Write`) | **Not supported: every call returns `Err` with code `xbase.random.unsupported`.** It fails closed; nothing weaker is used. IDs can be built from caller-supplied bytes. | **Not tested.** Type-checked and linted for `x86_64-pc-windows-msvc`. |
| wasm32 (`unknown-unknown`, WASI), other non-Unix | pure code works by design | `SystemTime::now` may be unavailable or panic inside std on `wasm32-unknown-unknown`; there a record carries 1970-01-01 as its time and the clock is not read; generators with `next_from_parts` avoid the clock too | not supported: `Err(xbase.random.unsupported)` | **Not tested, not a target of this release.** Type-checked and linted for `wasm32-unknown-unknown` only. |

"Works by design" means the code has no platform-specific part there and compiles for the target; no test run stands behind it. The no-panic promise is made for Linux, macOS and Windows; on `wasm32-unknown-unknown` std itself may panic when a clock is read.

### What was verified

All of it on Linux x86-64, with rustc 1.97.0 and with rustc 1.85.0.

- **Tests.** At the time of writing `cargo test` runs 1 060 tests (203 unit tests, 585 integration tests in 30 files, 272 documentation examples) and 10 more that are marked slow and run by hand. The count will change with the last fix package of the ID code.
- **The edge-case catalogue.** Each of the 231 numbered items of the plan has a test that names it, and the check script counts them. 33 more items were added while the library was built (E25 to E31, G56 to G71, U39 to U45, L23 to L25); they are listed in [`docs/plan/deviations.md`](docs/plan/deviations.md).
- **Every public entry point with hostile input.** `tests/never_panic.rs` has a row for each of the 181 public functions and methods, the 6 macros and the hand-written trait impls, and drives each with random, mutated, empty, oversized and non-UTF-8 input. `tests/api_surface.rs` pins the list, and fails when the sources declare something that is not on it.
- **No input in errors, no secret in output.** `tests/no_leak.rs` puts marker bytes at every position of the input of every parser and decoder (28 base64 and 78 base32 option sets, the three hex presets, seven UUID and five ULID entry points, the two level parsers) and searches every surface of every error; a `Secret` goes through every field route of both log formats.
- **Three independent reviews,** by agents that built none of the code they read: 2 critical, 4 major and 20 minor findings and 15 ways around the check script. Every one is closed by a test that fails on the old code, or is a stated limit. The records are in [`docs/review/`](docs/review/).
- **The machine code.** `ct::eq`, the three decoders and the three encoders were built in release mode for x86-64 with rustc 1.97.0 and read by hand, twice. No branch on a data byte and no table indexed by data was found. This is a look at one compiler, not a proof.
- **Test vectors, compared with the official texts** on 2026-11-22: the 28 vectors of RFC 4648 section 10 (base64, base32, base32hex, base16); the ten UUIDs of RFC 9562 (appendix A.1 to A.6, B.1, B.2, and the nil and max UUIDs of sections 5.9 and 5.10); the alphabet, the example `01ARZ3NDEKTSV4RRFFQ69G5FAV`, the monotonic example (`01BX5ZZKBKACTAV9WEVGEMMVRZ`, then `...VS0`) and the largest ULID of the ULID spec. Each is in a test.
- **The check script.** `tools/check.sh --release`: build, tests, docs with warnings denied, clippy with warnings denied on four targets, formatting, Rust 1.85.0, and every rule of the plan; and its self-test, which applies each known way around a rule to a copy of the sources.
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
- **Memory after a wipe.** That the zeros survive the optimiser cannot be seen from a test.
- **One ULID test value is computed, not taken from the spec:** the time 1 469 918 176 385 with the text `01ARYZ6S41`. It is said to be used by the tests of the reference implementation; that was not checked.
- **Clippy on Rust 1.85.0.** Clippy runs on the current toolchain and reads `rust-version` from `Cargo.toml`; the 1.85.0 toolchain builds and runs the tests.

### Licence

Mozilla Public License 2.0 (`MPL-2.0`). xbase can be used in any program, open or closed; changes to xbase's own files are published under the same licence when distributed. No data and no code of others is bundled.
