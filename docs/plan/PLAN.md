# xbase — the plan

Target: `xbase` 2026.11.0. The foundation library of the family: errors, logging, operating-system random numbers, UUID and ULID, and base64, hex and base32. Rust standard library only.

This is the orchestrator's plan. It is written from the architect's proposal, [`proposal.md`](proposal.md), which stays the reference for detail. Where the two differ, this file wins. Section numbers such as "P 5.1" point into the proposal.

## Contents

1. Goals, in order
2. Hard rules
3. Decisions
4. What is in and what is out
5. Architecture
6. Public API, in short
7. Security: the promises and their limits
8. Edge cases
9. Tests and checks
10. Platforms
11. Work packages and waves
12. How the work is run and reviewed
13. Definition of done
14. Open questions, decided
15. Risks

---

## 1. Goals, in order

1. **Security.** No security holes. Where something cannot be made safe, it fails with an error; it never falls back to something weaker.
2. **Edge cases.** Every corner case has a written rule and a test that names it.
3. **Architecture.** Small modules, strict layers, one way to do each thing.
4. **Developer experience.** Short calls for the common case, exact errors, examples on every public item.

When two goals pull apart, the higher one wins. Example: `encode` returns `Result<String>`, not `String`, because a plain `String` would have to panic on a size overflow.

## 2. Hard rules

| Rule | How it is enforced |
|---|---|
| Standard library only. No dependencies, no dev-dependencies, no build script, no proc macros, no cargo features. | Check script: `Cargo.lock` lists one package; forbidden keys in `Cargo.toml`; no `build.rs`. |
| Layer 0 of the family: no use of xtime or any other family library. | Same check. |
| `#![forbid(unsafe_code)]`. | Compiler, and the check script refuses the word. |
| No public function panics, for any input. | Clippy `deny` block (unwrap, expect, panic, indexing, slicing, casts, arithmetic), word bans in the check script, and a never-panic test over every entry point. |
| Edition 2024, Rust 1.85. | `cargo +1.85.0 test` in the release check. |
| No hidden inputs: no environment variable is read, no file is opened except the two random devices, no network, no child process. | Word bans in the check script, each with at most one exempt file. |
| xbase never logs. | Layer rule: only `src/log/` may name `crate::log`. |
| MPL-2.0 header on every `.rs` file. | Check script, byte for byte. |
| Plain words in all documents. | Review. |
| Commits carry no attribution or co-author lines. | Review of `git log` before every push. |

## 3. Decisions

Each row is final for this release. The reasoning and the rejected options are in the proposal.

| Topic | Decision | Detail |
|---|---|---|
| Error type | One struct, `xbase::Error`, one pointer wide, shared by every family library. It holds a kind, a stable text code, a message, context frames, small typed attributes and an optional cause. | P 4 |
| Error codes | Text of the form `library.area.name`, for example `xbase.base64.invalid_char`. Downstream libraries declare their own as plain `const` strings. A malformed code is replaced, never a panic. | P 4.4 |
| Error text | Errors made by xbase carry positions and lengths, never input bytes. `Display` and `Debug` escape control, direction-changing and invisible characters. | P 4.6, 4.7 |
| OS random on Unix | Read `/dev/urandom` through one kept-open handle. **Every call** checks with `fstat` that the handle is still the right character device (major 1, minor 9 on Linux). No random bytes are kept between calls. On failure the caller's buffer is zeroed. | P 5.1 |
| Seeding on Linux | Before first use, read one byte from `/dev/random` (checked as device 1:8), so the kernel pool is known to be seeded. If that cannot be done, random fails. | P 5.1 |
| OS random on Windows and wasm | **Not supported in this release: returns an error.** No std-only route is safe. IDs can still be built from bytes the caller supplies. | P 5.1 |
| Ranges | Bit-mask rejection sampling. No modulo, no userspace generator, a bound on every loop. | P 5.2 |
| UUID | v4 and v7 are generated. v8 from caller bytes. Every UUID can be parsed and inspected. v1, v3, v5, v6 are not generated. | P 5.3 |
| UUID v7 order | RFC 9562 method 1: a 12-bit counter, 62 fresh random bits in every ID, one process-wide state, strictly increasing across threads. Clock going back: keep the last time. Counter full: move the time one millisecond ahead. | P 5.3 |
| ULID | `Ulid::new()` has 80 fresh random bits. `Ulid::monotonic()` follows the spec: same millisecond adds 1, overflow is an error. Strict parsing by default; Crockford's I, L, O reading only in `parse_lenient`. | P 5.4 |
| Encodings | Canonical by default: exact alphabet, exact padding, zero trailing bits, no white space. Lenient behaviour only through named options. Checked length arithmetic, `try_reserve`, buffers zeroed on error. | P 5.5 |
| Codec style | One implementation per encoding, written with no table lookups and no branches on data, so the same code is fit for secrets. | P 5.6 |
| Constant time | `ct::eq` is in. The promise is "written to be constant time and tested for correctness; not proven on machine code". | P 5.6 |
| Secrets | `Secret<T>` is in: `Debug` prints `Secret([redacted])`, no `Display`, always redacted in logs, best-effort wipe on drop with the limits stated. | P 5.9 |
| Logging | Off until the program turns it on. Global logger plus a per-thread scoped logger for tests. Text lines and JSON lines. Every string escaped by one shared escaper. A sink cannot make a log call panic, deadlock or return an error. Size caps on everything. Key-based redaction on by default. | P 5.7 |
| Time | `std::time::SystemTime` only. RFC 3339 UTC text from a small civil-date function inside xbase. | P 5.7 |
| Version | `2026.11.0`, calendar versions as in xtime. | |

## 4. What is in and what is out

**In:** `Error`, `ErrorKind`, `Result`, `Context`, `Attr`, `Report`; `Secret`, `Wipe`, `ct::eq`; `hex`, `base64`, `base32` (RFC 4648, base32hex, Crockford); `random` (bytes, integers, ranges, shuffle, choose, tokens); `Uuid`, `UuidV7Generator`; `Ulid`, `UlidGenerator`; `log` (levels, records, fields, sinks, global and scoped logger, six macros, text, JSON and memory sinks).

**Out, with the reason in one line each:**

| Left out | Reason |
|---|---|
| A userspace random generator, seeding, a process-wide "set random source" hook | A second source is a second thing to get wrong; a hook lets any dependency weaken the whole process. |
| Random on Windows | Needs `unsafe`. |
| UUID v1, v3, v5, v6 generation | Need hashes or a node ID; they are parsed and inspected. |
| Hashes, HMAC, encryption | Not foundation work. |
| Streaming encoders | More state for little gain; `*_into` works in chunks. |
| Log colours, files, rotation, async sinks | xbase opens no files and writes no escape codes. A program passes any `Write`. |
| Bound logger fields, spans | Later; the record types leave room. |
| Backtraces in errors | Read environment variables and print paths. |
| Error macros (`bail!`, `ensure!`) | `return Err(...)` is clear enough. |
| Reading `RUST_LOG`, `NO_COLOR` or any environment variable | Hidden inputs. |

Full list: P 1.2.

## 5. Architecture

### 5.1 Layers inside the crate

A module may use only modules on a strictly lower layer. The check script fails on anything else.

| Layer | Modules | May use |
|---|---|---|
| 0 | `error`, `limits`, `util` | std (these three may use each other) |
| 1 | `ct`, `secret`, `padding` | 0 |
| 2 | `hex`, `base64`, `base32` | 0, 1 |
| 3 | `random`, `log` | 0 to 2 |
| 4 | `uuid`, `ulid` | 0 to 3, except `log` |

Extra rules: `log` does not use `random`. No module outside `log` names `crate::log`.

### 5.2 Words allowed in one place only

| Word | Only in |
|---|---|
| `std::fs` | `src/random/os_unix.rs` |
| `SystemTime` | `src/util/clock.rs`, `src/log/` |
| `catch_unwind` | `src/log/guard.rs` |
| `black_box` | `src/ct.rs`, `src/secret.rs` |
| `stderr`, `stdout` | `src/log/text.rs`, `src/log/json.rs` |
| `env`, `process`, `net`, `sleep`, `println`, `eprintln`, `dbg`, `Instant`, `RandomState`, `DefaultHasher` | nowhere in library code |

### 5.3 Files

The file list is P 2.1 and is fixed, with `error/`, `util/`, `random/`, `uuid/`, `ulid/` and `log/` as directories. No package may add a source file without the orchestrator.

### 5.4 Caps

Every cap is a named constant in `src/limits.rs`.

| Cap | Value |
|---|---|
| Context frames per error | 32 |
| Attributes per error | 16 |
| Cause chain walked | 32 |
| `echo` of input | 120 characters |
| Error code length | 64 bytes |
| Log message | 8 192 bytes |
| Log value | 2 048 bytes by default, at most 65 536 |
| Log fields per record | 64 |
| Log line | 65 536 bytes |
| Log key | 64 bytes |
| `MemorySink` lines | 10 000 |
| Interrupted reads retried in a row | 1 024 |
| Rejection-sampling refills | 64 |

## 6. Public API, in short

The full sketch with every signature is P 3 and is frozen once the foundation package merges.

```rust
use xbase::{base64, hex, random, Context, Error, ErrorKind, Result, Secret, Ulid, Uuid};

// Errors: one type, context, kinds to branch on, codes for exact identity.
fn load(path: &str) -> Result<Vec<u8>> {
    let text = std::fs::read_to_string(path).context("reading the key file")?;
    base64::decode(text.trim_end()).context("decoding the key")
}

// Encodings: strict by default, lenient by name.
assert_eq!(base64::encode("foobar")?, "Zm9vYmFy");
assert!(base64::decode("Zh==").is_err());                 // non-zero trailing bits
let body = base64::STANDARD.ignore_whitespace(true).decode("Zm9v\nYmFy\n")?;
assert_eq!(hex::decode("DEADbeef")?, [0xde, 0xad, 0xbe, 0xef]);

// Random, tokens, secrets.
random::ready()?;                                         // fail early at start-up
let session = random::token(32)?;                         // 43 characters, 256 bits
let dice = random::between(1, 6)?;
let key = Secret::new(random::bytes(32)?);
assert_eq!(format!("{key:?}"), "Secret([redacted])");

// IDs.
let a = Uuid::v7()?;
let b = Uuid::v7()?;
assert!(b > a);
let u = Ulid::new()?;

// Logging: off until turned on; fields, not format strings.
xbase::log::init(xbase::log::LevelFilter::Info);
xbase::info!("listening", port = 8080);
xbase::error!("request failed", error = err, token = key); // token prints [redacted]
```

Naming follows xtime: `snake_case`, `from_*` to build, `to_*` to convert, `parse` for text in, `Result<T, Error>` for everything that can fail, `kind()` on the error.

## 7. Security: the promises and their limits

The threat list, T1 to T30, is P 6. Each threat has a design point that closes it and a test that proves the design point. The security review at the end tries to break each one.

**What xbase promises**

1. Random bytes come from the kernel, or the call fails. There is no weaker fallback anywhere in the code.
2. A random device that was replaced, or a file handle that was closed and reused, is caught on the next call.
3. No decoder accepts two different texts for the same bytes, unless its name says it is lenient.
4. No parser can be made to panic, read out of bounds, or allocate more than the size of its input.
5. No error made by xbase contains input bytes.
6. A `Secret` never appears in `Debug` output, in an error, or in a log line.
7. One log record is exactly one line. No control code, terminal escape or direction override passes from data into a log line or an error text.
8. A logging call never panics, never deadlocks and never returns an error to the caller.
9. xbase has no dependencies, no build script and no `unsafe`.

**What xbase says plainly it cannot promise**

- Constant time is written into the code, not proven on machine code. Safe Rust has no way to forbid the compiler from adding a branch.
- Wiping a secret is best effort. Copies made before the wipe, by moves or by the allocator, are not reached.
- With `panic = "abort"`, a panic inside a user's log sink cannot be caught.
- On Linux with memory overcommit, an allocation can succeed and the process be killed later.
- Nothing was run on macOS or Windows.

These limits go into `docs/security.md`, the README and the crate documentation in the same words.

## 8. Edge cases

The catalogue is P 7: a numbered list per module of concrete inputs and the required result.

| Area | Prefix | Proposal section |
|---|---|---|
| Errors | E | 7.1 |
| `ct` and `Secret` | S | 7.2 |
| Hex | H | 7.3 |
| Base64 | B | 7.4 |
| Base32 | C | 7.5 |
| Random | R | 7.6 |
| UUID | U | 7.7 |
| ULID | L | 7.8 |
| Logging | G | 7.9 |

Rules for the catalogue:

- Every item gets at least one test with a comment that names it (`// B8`). The check script counts that every ID of the catalogue appears in the tests.
- An agent that finds a case the catalogue missed adds a test, gives it the next free number, and reports it. The orchestrator adds it to the catalogue.
- Where an item turns out to be wrong, the agent stops and reports; it does not quietly change the rule.

## 9. Tests and checks

| Kind | What |
|---|---|
| Official vectors | RFC 4648 section 10 for hex, base32, base32hex and base64; RFC 9562 appendix values; the ULID spec examples (P 8.1 to 8.3). Vectors written from memory are marked and compared with the spec text where the network allows. |
| Catalogue tests | One or more per numbered item (section 8). |
| Property tests | A tiny generator in `tests/common`, no dependency: round trips for every codec and preset, canonical-only acceptance over all short texts, order and uniqueness of IDs, text and binary forms agree (P 8.4). |
| Statistics that cannot flake | Counts with thresholds so wide that a false failure is less likely than about 2^-64 (P 8.5). |
| Injected faults | Fake readers and handles for the random source: short reads, interrupts, end of file, wrong device. Injected clocks: 0, the 48-bit limit, one past it, stepping back. |
| Never-panic | Random, mutated, oversized and non-UTF-8 input into every public entry point. |
| No-leak | Marker bytes fed to every parser; every error text, `Debug` text and attribute is searched for them. |
| Log output | Every escaped code point in message, key, value, target and error text; each JSON line is parsed by a small checker that also refuses duplicate keys. |
| API surface | A list of every public item; the test fails when the surface changes without the list. |
| Doc tests | An example on every public item. |
| `tools/check.sh` | Build, test, docs with warnings denied, clippy with warnings denied, fmt, Rust 1.85.0 build and test, type checks for Windows, macOS and wasm, and every rule of section 2 and 5. A self-test proves the script catches each known way around a rule (P 8.6). |

## 10. Platforms

| Platform | Pure code (errors, encodings, parsing, secrets) | Logging | OS random and ID generation | Status |
|---|---|---|---|---|
| Linux | works | works | works | **Tested** (x86-64) |
| macOS, BSD, other Unix | by design | by design | by design: `/dev/urandom`, checked as a character device | Type-checked, not run |
| Windows | by design | by design | **returns an error**; IDs from caller bytes work | Type-checked, not run |
| wasm | by design | without timestamps | returns an error | Type-checked, not a target |

"By design" means the code has no platform-specific part there and compiles for the target. No test run stands behind it. The full statement is P 9 and is copied into the README and the changelog.

## 11. Work packages and waves

Each package owns its files. No two packages touch the same file. The exact file lists are P 10.3.

| Wave | Package | Delivers | Needs |
|---|---|---|---|
| 0 | **F0 Foundation** | The whole `error` module, `limits`, `util` (escape, civil date, clock, alphabets, allocation), `ct`, `Secret`, `Padding`, crate attributes, the check script and its self-test, the shared test helpers, and every other source file as a stub with its final signatures | nothing |
| 1 | **E1 Hex and Base64** | `hex`, `base64` | F0 |
| 1 | **E2 Base32** | `base32`, base32hex, Crockford | F0 |
| 1 | **R1 Random** | the OS source, ranges, shuffle, choose | F0 |
| 1 | **G1 Log core** | levels, values, records, `Logger`, global and scoped logger, guards, macros | F0 |
| 1 | **G2 Log sinks** | line builder, caps, redaction, text, JSON and memory sinks | F0 |
| 2 | **U1 UUID** | `uuid` | F0, R1, E1 |
| 2 | **U2 ULID and tokens** | `ulid`, `random::token`, `random::token_hex` | F0, R1, E1 |
| 3 | **H1 Hardening and documents** | never-panic, no-leak, API surface and README tests; README, changelog, `docs/security.md` | all |
| 3 | **S1 Security review** | an audit against the threat list by an agent that built nothing, including a look at the machine code of `ct::eq` and one codec | all |
| 4 | Orchestrator | final review, fixes, release checks, report | all |

Frozen after F0 merges: every public signature of P 3 and the internal signatures listed in P 10.2. A package that needs one changed stops and asks.

## 12. How the work is run and reviewed

1. **One agent per package**, each a Fable subagent, each in its own git worktree on its own branch, started from the merged state of the wave before.
2. **Each agent gets:** this plan, the proposal, its package entry, the exact files it owns, and the rules of section 2. It edits only its own files.
3. **Each agent must finish with:** `cargo test` green, `tools/check.sh` green (stubs of other packages reported, not failing), its work committed on its branch with no attribution lines, and a short report: what was built, what was not, any catalogue item it found wrong or missing, anything it needed outside its files.
4. **After each wave the orchestrator** merges the branches, runs the full check, reads the report of each package and the code of the risky parts, and sends an independent reviewer agent over the wave. The reviewer built nothing in that wave; it reads every line against the plan and tries to break it.
5. **Findings** go back to a fix agent for the files concerned. A finding is closed only by a test that fails before the fix and passes after it.
6. **The orchestrator is the last reviewer.** Nothing is called done on an agent's word: the checks are re-run on the merged tree.
7. **Records.** `docs/review/` holds one file per wave with the findings and what was done about each. `docs/plan/deviations.md` lists every place where the result differs from this plan, with the reason.

## 13. Definition of done

1. Every public item of P 3 has a real body. The stub count is 0.
2. `tools/check.sh --release` passes on Linux with nothing "NOT RUN": build, tests, docs, clippy, fmt, Rust 1.85.0 build and test, the three type checks, every rule check, and the self-test.
3. `Cargo.lock` lists one package. No `build.rs`. No `unsafe`. The clippy allowance list is empty, or every line has a written reason.
4. Every numbered catalogue item has a test that names it, and the check script confirms it.
5. Every official vector is in a test.
6. Every public function has a doc example that runs, and an entry in the never-panic test.
7. The security review is done. Every confirmed finding is fixed, or listed as an accepted limit in `docs/security.md`.
8. The README, crate documentation and changelog carry the platform statement and the limits of section 7.
9. Every wave was reviewed by an independent agent and by the orchestrator, and the records are in `docs/review/`.
10. The work is pushed, with no attribution lines in any commit.
11. The CTO report is published.

## 14. Open questions, decided

The owner is not available, so the orchestrator decides. All twelve follow the architect's recommendation.

| # | Question | Decision |
|---|---|---|
| 1 | `encode` returns `Result<String>` or `String`? | `Result<String>`. The no-panic rule decides it. `hex::display` covers printing without a `Result`. |
| 2 | Linux has `/dev/urandom` but no `/dev/random`? | Fail closed. The error says exactly what is missing. |
| 3 | Logging default: off, or warnings to stderr? | Off. A library must not write to a program's screen unasked. |
| 4 | Random on Windows? | Not supported in this release. Later: wait for `std::random` to become stable. |
| 5 | Backtraces or source locations in errors? | No. Context frames say where, in words. |
| 6 | Bound fields on a logger? | Not in this release. |
| 7 | `hex::decode` reads both cases? | Yes. `hex::LOWER` and `hex::UPPER` read one. |
| 8 | Key-based log redaction on by default, matching by "contains"? | Yes to both. Hiding too much is the safe side. |
| 9 | `Uuid::v7()` monotonic or stateless? | Monotonic. The stateless form is `v7_from_parts`. |
| 10 | Require Rust 1.85.0 and the three extra targets for the release check? | Yes. |
| 11 | A `Padding::Optional` decode mode? | Yes, as a named option only. Off in every preset. |
| 12 | Version? | `2026.11.0`. |

## 15. Risks

| Risk | What is done about it |
|---|---|
| The `/dev/random` gate was not run on kernels before 5.6 or at real early boot. | Documented. On such kernels the first call may wait; it cannot return weak bytes. |
| A sandbox with `/dev/urandom` but no `/dev/random` gets an error. | Documented, with `random::ready()` to call before entering a sandbox. |
| Constant-time code may be compiled into branches. | The security review reads the machine code on this compiler; the documents state the limit. |
| RFC 9562 and ULID example strings were written from memory. | Recomputed for consistency; compared with the spec text where the network allows; any that could not be compared are named in the changelog. |
| macOS and Windows are not run. | Type-checked for both. Stated in every document. Planned for a later release, as for xtime. |
| A panic inside a user's sink under `panic = "abort"`. | Cannot be caught by any library. Documented. |
| Parallel agents drift from the frozen signatures. | F0 lands every signature first; the API surface test fails on any change. |
