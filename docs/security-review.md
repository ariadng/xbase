# Final security review of xbase

Reviewer: S1, an independent agent that built none of this code.
Tree: branch `claude/busy-lovelace-we9qee` at `9746dba`.
How it was run: a scratch copy of the tree, Linux x86-64 (kernel 6.18), rustc 1.97.0, as root. Nothing in the repository was changed except this file. "Ran" means a probe was written and run in the scratch copy; the probes are named `p1` to `p15` (they are not in the repository). The existing suite passed in the scratch copy first: 1 011 tests, 0 failed, 10 ignored.

## 1. Summary and verdict

**Would I ship this as a security-sensitive foundation? Yes, with three conditions.**

1. Fix S3 (a half-written log line swallows the next record), or take the words "exactly one line" out of promise 7 and the log docs until it is fixed. It is a small change.
2. The fork finding of the wave 2 review (C1) must be merged. It is still open in this tree: parent and child gave the same monotonic ULID in 158 of 200 rounds. Another agent is fixing it; I did not see or test that fix.
3. The limits of section 7 go into `docs/security.md`, the README and the crate docs, and the over-claims named in S5 and section 7 are reworded.

| Severity | Count | Which |
|---|---|---|
| critical | 0 | |
| major | 1 | S3 |
| minor | 5 | S1, S2, S4, S5, S6 |

How I use the words: **critical** is a hole an outside party can use against a correct program; **major** breaks a written promise under conditions that do happen; **minor** needs an unusual condition, or is a limit that the documents must state.

What held. No probe got a weak random byte, a byte from a wrong file, or a non-zero buffer after a failure. No decoder accepted a second spelling under a strict preset (251 million decodes), allocated more than its input, or panicked. No secret, marker or decoded key came out of any printing route, and nothing was left in process memory after the wipes at any optimisation level. No control character came out raw for any of the 1 112 064 scalar values in any place of a record or an error, and 40 000 hostile records near every cap were all one valid line. The critical and major findings of the earlier reviews (B1, B2, B3, B4, B9) are fixed for the attack as it was reported; B4 has a remainder (S1). The machine code of `ct::eq` and of the three decoders has no branch on a data byte and no table indexed by data on the success path at optimisation levels 0, 1, 2, 3, `s`, `z` and with fat LTO.

## 2. Findings

### S1 — minor — the fix for B4 (stack overflow when a long cause chain is dropped) does not cover an error wrapped in `Box`, `Arc` or `std::io::Error`, and xbase's own `From<io::Error>` builds such chains

Files: `src/error/mod.rs` (`Drop for Inner`, `with_source`), `src/error/convert.rs` (`From<std::io::Error>`).

What is wrong. The iterative drop and the depth cap of 1 024 work only while each cause is an `xbase::Error` held directly. `Box<Error>` and `Arc<Error>` are themselves `std::error::Error`, and `io::Error::other(error)` holds one; behind any of them the chain is neither counted nor unrolled, and the drop is recursive again. The module text says so for "a foreign error type", but the io case is built by xbase itself: an `io::Read`/`io::Write` adapter that returns `io::Error::other(xbase_error)`, read by a caller that uses `?` into `xbase::Result`, in a retry loop that keeps the last error.

Ran (`probe/src/bin/p1.rs`, thread with a 256 KiB stack, release build):

```
e = Error::new(..).with_source(e)            x 1 000 000   dropped ok   (the B4 fix holds)
e = Error::new(..).with_source(Box::new(e))  x 3 000       stack overflow, SIGABRT
e = Error::new(..).with_source(Arc::new(e))  x 1 000 000   stack overflow, SIGABRT
e = Error::from(io::Error::other(e))         x 3 000       stack overflow, SIGABRT
```

1 000 levels are fine on that stack, 3 000 are not; on the 8 MiB main stack the limit is near 100 000. Each `Error::from(io::Error::other(e))` also copies up to 8 192 bytes of text into the new message, so such a chain costs up to 8 KiB per level.

Fix. In `From<std::io::Error>`, look inside the payload: when `get_ref()` downcasts to `xbase::Error`, take it out with `io::Error::downcast::<Error>()` (stable since 1.79) and keep it as a direct cause, so that the depth cap and the iterative drop apply. In `with_source`, the same can be done for `Box<Error>` and `Arc<Error>` only by special-casing the types; if that is not wanted, name `Box<Error>` and `Arc<Error>` in the "Long chains" paragraph next to `io::Error::other`.

### S2 — minor — the redaction check reads the whole key of a field, with no cap, at about 2 MB per second

File: `src/log/redact.rs`, `folded_contains` (lines 82 to 105), called from `src/log/line.rs`, `write_field` (`options.redact.hides(field.key())`).

What is wrong. Every other text of a record is cut at a cap before work is spent on it (a 8 MB message, target or value costs about a millisecond). The key is the exception: the line shows 64 bytes of it, but the redaction check walks all of it, for each of the 11 default words, and it is slow: about 0.5 microseconds per byte of key. A key is `&str`, not `&'static str` (`Field::new(key, value)`), so a program that logs the names it was sent (HTTP headers, query parameters, JSON members) as field keys hands this cost to the sender.

Ran (`probe/src/bin/p7.rs log`, release build, `MemorySink::json()`):

```
log: 64 Str values of 8 MB each, 8 MB message and target      1.2 ms
log: one field, key 'A' x 8 MB                             3 956 ms
log: one field, key 'passwor' x 1.1 M                      3 948 ms
log: one field, key '_' x 8 MB                               942 ms
log: 64 fields, each with the 8 MB key                   237 123 ms
```

So an 8 KiB key costs about 4 ms and 64 of them about a quarter of a second of processor time per record and per sink; the cost is linear in the key, not quadratic. Memory is not affected (peak 49 MB above start, for the test data).

Fix. Give the key a cap for this check too, on the safe side: a key longer than, say, 1 024 bytes is hidden without being read. And make the scan cheap: fold the key once into a small buffer on the stack (it is at most 1 024 bytes then) and search that, or skip the scan at a position whose folded first character is not the first character of any word.

### S3 — major — after a write that fails part of the way, the next record is glued to the half line: one line then holds two records

Files: `src/log/line.rs`, `write_record` and `write_all_bounded` (lines 867 to 911); the promise in `src/log/mod.rs` lines 88 to 89 ("so that one record is always exactly one line"), in `src/log/line.rs` lines 10 to 11, and promise 7 of the plan.

What is wrong. A sink hands one line to its writer. When the writer takes a part of the line and then fails (a pipe or socket in non-blocking mode that is full, a full disk, any error after a short write), the half line stays in the output without its line break, the record is counted in `write_errors`, and nothing is remembered. The next record is written right after the half line. A reader of the output sees one line that begins as the first record and ends as the second. In a text line the second record sits inside whatever quoted value the first was cut in; in a JSON line the whole line is not valid JSON, so both records are lost to a parser, also the second one, which was written without any error. Who fills the first record (a long user agent, a long path) and can raise the load on the log pipe decides nothing about the text, but does get the record that follows his own swallowed.

Ran, with a writer that takes 20 bytes and then answers `WouldBlock` once (`probe/src/bin/p10.rs torn`):

```
records logged: 3; lines in the output: 2
  | INFO  web "request" WARN  audit "login failed" user=mallory
  | INFO  web "third"
records logged: 3; lines in the output: 2
  | {"level":"info","tar{"level":"warn","target":"audit","msg":"login failed","user":"mallory"}
  | {"level":"info","target":"web","msg":"third"}
```

Ran, with the real `log::init` sink on a real pipe (`scratchpad/nb.py`: stderr of the probe is a pipe whose write end is in non-blocking mode, the reader is slow, 2 000 records):

```
records of 1.5 KiB (below PIPE_BUF): whole lines 94, lines that are not one whole record 0, write_errors 1906
records of 6 KiB  (above PIPE_BUF): whole lines 29, lines that are not one whole record 84,
                                    lines that hold the head of two or more records 83, write_errors 1888
```

Lines up to `PIPE_BUF` are written whole or not at all, so the damage needs lines above 4 096 bytes on a pipe (three or four long values), or a writer of another kind.

Fix. Remember, next to the writer and under the same lock, that the last write ended inside a line (some bytes were taken, then an error; also after a writer that panicked). Begin the next write with a line break. The half line is then one broken line by itself, and every later record starts at the start of a line again. Add a test with a writer that fails in the middle. Until then the sentence in `log/mod.rs` and promise 7 need the words "as long as the writer takes whole lines".

### S4 — minor — one wrong reading of the clock, far ahead, changes every later ID of the program, with no bound

Files: `src/uuid/v7.rs` (`advance`), `src/ulid/monotonic.rs` (`next_from_parts`); the docs in `src/uuid/mod.rs` lines 49 to 54 and `src/ulid/mod.rs` lines 42 to 46.

What is wrong. Both generators keep the largest time they ever saw and never go below it. That is what keeps the order, and the docs say the time "stays behind until the clock has caught up". What the docs do not say is that there is no limit to this. A clock that is far ahead for one single call (a bad time source at boot, a virtual machine that resumes, a wrong manual setting that is corrected a second later) decides every ID made afterwards, until the program is started again or the real clock passes that time:

- `Uuid::v7`: all later UUIDs carry the wrong time, moving ahead one millisecond per 2 049 IDs. If the one wrong reading was at the last millisecond a UUID can hold, the generator returns `xbase.uuid.exhausted` for ever after 2 049 more IDs.
- `Ulid::monotonic`: every later ULID is the one before plus 1. No fresh random bit enters an ID for as long as the real clock is behind, which can be years. The docs say the next monotonic ULID follows from the last "inside one millisecond, or when the clock went back"; a reader does not take from that that one bad reading makes all IDs of the program a plain counter. (After a `fork` both programs then count the same numbers; see wave 2, C1.)

Ran (`probe/src/bin/p11.rs`, through `next_from_parts`, which is the same step function that `Uuid::v7()` and `Ulid::monotonic()` call; the system clock of the shared machine was not touched):

```
v7: one reading of the clock at 2^48-1 ms, then the right time again: 2049 IDs, then Some("xbase.uuid.exhausted") for every later call
v7: clock one year ahead once, then right: the next ID carries 1831536000000 ms (clock says 1800000000000); still increasing: true
ulid monotonic: clock one year ahead once, then right: 01N9R0TZ000000000000000C1S 01N9R0TZ000000000000000C1T 01N9R0TZ000000000000000C1V (each is the one before plus 1: true)
```

Fix. Decide and write down a bound. For example: when the clock is behind the kept time by more than a fixed span (10 seconds is far above any counter run-ahead and any normal clock step), return an error of its own (`xbase.uuid.clock_went_back`, `xbase.ulid.clock_went_back`) and leave the choice to the caller, with a documented `reset` on the generators; or, at the least, say in the docs of `Uuid::v7`, `Ulid::monotonic` and both generators that the effect of one wrong reading lasts until the real clock has passed it, and that a monotonic ULID has no random bits in that whole time.

### S5 — minor — "never a crash" is said for refused memory, but the error value itself is allocated in the normal way

Files: the module text of `src/hex.rs` (lines 27 to 28), `src/base64.rs` and `src/base32.rs` (lines 37 to 38): "memory that is refused is an error (`xbase.alloc.failed`), never a crash"; `src/random/token.rs` line 31: "The call does not stop the program for any length" (this is C5 of the wave 2 review, still in the text); `src/error/mod.rs` (`Error::new`: `Box::new`), `src/random/os_unix.rs` (`open_and_keep`: `Arc::new`).

What is true. Every buffer whose size comes from the input is asked for with `try_reserve`, and a refusal comes back as `Err`. Ran under `ulimit -v` (`probe/src/bin/p7.rs alloc`): `random::bytes(10^12)`, `token(10^8)`, `token_hex(10^8)` and, with 175 MB already taken, `base64::decode` of 1 MB and `random::bytes(1 MB)` all returned `xbase.alloc.failed`; a log call in the same state returned and lost nothing; `random::u64()` and `Uuid::v7()` still worked.

What is not true as written. The error that reports the refusal is itself a small allocation made in the normal way (160 bytes for the error, more for its attribute), and so is the kept handle of the random source (24 bytes). When not even that is there, the program ends. Ran (`probe/src/bin/p13.rs`, `ulimit -v 150000`, memory used up to the last 16-byte block):

```
base64::decode(1 MB of text):  memory allocation of 160 bytes failed   (SIGABRT)
random::u64(), first call:     memory allocation of 24 bytes failed    (SIGABRT)
```

A program in that state ends at its next allocation of any kind, so this is a limit to state and not a hole. But the three module texts and `token` say more than the code can do.

Fix (wording): "A buffer whose size comes from the input is asked for in a way that can fail, and a refusal is the error `xbase.alloc.failed`. The error value itself and a few other small, fixed-size pieces are allocated in the normal way; a program that cannot get even those is ended by the allocator, as any Rust program is." And in `token` and `bytes`: "fails with an error when the memory is refused" (the wording C5 asked for), plus the overcommit sentence that `util/alloc.rs` already has.

### S6 — minor — three things the check script does not see: a backtrace (reads environment variables), `available_parallelism` (opens files), and code in doc examples

File: `tools/check.sh` (the word rules, and `library_code`, which drops every comment line).

Ran. One scratch copy with all three changes, then the whole `tools/check.sh` (build, tests, doc, clippy, fmt, Rust 1.85.0, the other targets, the rules). Result: `check.sh: all checks passed`, exit 0.

1. In `Error::new`: `let _ = std::backtrace::Backtrace::capture();`. This reads `RUST_BACKTRACE` and `RUST_LIB_BACKTRACE`. The plan leaves backtraces out for exactly that reason ("read environment variables and print paths"), and the rule "no environment variable is read" is enforced by the word `env` only.
2. In `random::ready`: `let _ = std::thread::available_parallelism();`. On Linux this opens files under `/sys/fs/cgroup` and `/proc`. The rule "no file is opened except the two random devices" is enforced by the words `fs`, `Path` and their relatives only. (`std::thread::spawn` in library code passes the rules too; it was stopped only by an unrelated clippy lint on my empty loop.)
3. In the doc example of `VERSION` in `src/lib.rs`, one hidden line (`# ` in front, so the rendered documentation does not show it) that starts a child program, reads `HOME`, opens a TCP connection and writes a file. `cargo test` ran it: the file was there afterwards. Doc examples are comments to the script, and they are run by everyone who runs the tests. The same holds for code in `tests/`. None of this is in the built library, so no promise about the library is broken; it is a way into the machines of the people who build and test it.

Still caught after the fix round (ran one each, rules only): an `unsafe` block, `std::env::var`, a `[dependencies]` table, `build.rs`, a call into `crate::log` from `util`, `unwrap()`, a file without the header, a plain `#[allow(clippy::..)]`, `println!`, `proc-macro = true`, an `include` key, `clippy.toml`, `.cargo/config.toml`, `rust-toolchain.toml`. The self-test passed in the scratch copy: 213 cases.

Fix. Add `backtrace`, `Backtrace`, `available_parallelism` to the words allowed nowhere, and decide about `thread` (the library needs `thread_local!` only). For doc examples and `tests/`: run the "nowhere" word list (`process`, `net`, `Command`, `env` and the rest) over `///` and `//!` lines and over `tests/` as well, with the few exemptions the tests need written down.

## 3. Promise by promise, threat by threat

### The nine promises

| # | Promise | Result | Probe |
|---|---|---|---|
| 1 | Random bytes come from the kernel, or the call fails | **held** | `p4` in a mount namespace: `/dev/urandom` as a regular file, as `/dev/zero`, as a named pipe, as `/dev/random`; `/dev/random` as a pipe, a regular file, as `/dev/urandom`; an empty `/dev`; `/dev` with only `urandom`. Every one of eleven entry points returned an error, the buffer was all zero, no call hung, no descriptor was left open. No file descriptor free on the first call: error; later calls with a kept handle: work |
| 2 | A replaced device or a reused handle is caught on the next call | **held, with the stated limit** (a swap during one read by code of the same program) | `p5`: kept descriptor closed and its number taken by a file of `A`: 0 of 1 000 buffers held `A`, the file was not read and not closed. `/dev/zero` put over the descriptor with `dup2`: 0 all-zero buffers in 1 000. Cost as documented: one descriptor per event (200 events, 200 descriptors) |
| 3 | No decoder accepts two texts for the same bytes unless named lenient | **held** | `p12`: every text of 0 to 3 bytes over all 256 values and 6 million random texts, 11 strict presets, 251 273 099 decodes, 4 477 402 accepted, 0 that the encoder would not write. 1 767 217 changed ID texts accepted by the strict UUID and ULID parsers, all canonical apart from letter case |
| 4 | No parser panics, reads out of bounds, or allocates more than its input | **held, with the limit of S5** | `p12` (no panic, output never larger than input), `p7` (64 MB inputs: 160 to 2 800 MB/s for the codecs, constant time for UUID, ULID, level and `echo` past the length check), `p7 alloc` and `p13` under `ulimit -v` |
| 5 | No error made by xbase contains input bytes | **held** | `p2`: 98 errors from every decoder and parser fed a marker text; no marker, hex of it, base64 of it or decimal list of it in `Display`, `Debug`, `{:#?}`, report, attributes, chain or log lines |
| 6 | A `Secret` never appears in `Debug`, an error or a log line | **held** | `p2`: `Secret<String>`, `<Vec<u8>>`, `<[u8; N]>`, `<Box<[u8]>>`, plain, behind `&`, in `Option`, in a derived `Debug` struct, in messages, frames and attributes, through both sinks and both memory sinks, by `Field::new` and by the macros; 164 121 bytes of output, marker not found |
| 7 | One record is one line; no control code, escape or direction override passes | **broken for "one line" when a write fails part of the way (S3); held for escaping** | `p8` with an outside checker in Python: all 1 112 064 scalar values in target, message, two keys, six kinds of value, three kinds of error, and in `Display`, `Debug`, `{:#?}`, report and `echo` of an error: 0 bad lines, every JSON line reads back what was given. `p9`: 20 000 hostile records near every cap, both forms: 0 bad lines, none over 65 536 bytes |
| 8 | A log call never panics, never deadlocks, never returns an error | **held, with limits** (a writer that blocks; a panic hook that panics; `panic = "abort"`) | `p1` (B1, B5 again), `p10` (a panicking sink called from a `Drop` while the thread unwinds; a panic hook that logs; a thread-local destructor that logs and opens a scope), `p14` (64 logging threads against 4 that swap, clear, set levels, flush and re-init for 5 seconds: 169 million calls, all came back, fast level right afterwards). A panic hook that itself panics ends the program at the first sink panic (ran: "thread panicked while processing panic. aborting") |
| 9 | No dependencies, no build script, no `unsafe` | **held** | `Cargo.lock` has one package; no `build.rs`; `#![forbid(unsafe_code)]`; no `include!`, no `env!` but `CARGO_PKG_VERSION` in library code (`CARGO_MANIFEST_DIR` is used in unit tests of `os_unix.rs` only) |

### Threats T1 to T30

| # | Result | How |
|---|---|---|
| T1 | held; not run on an unseeded kernel | read; `p4` shows the gate cannot be skipped when `/dev/random` is wrong or missing |
| T2 | held | `p4` |
| T3 | held | `p5` |
| T4 | held | `p4`; read: no fallback in `src/random/` |
| T5 | held | read; `p3`: no raw bytes of a token in memory after the call |
| T6 | not re-run; unit tests and the wave 1 review cover it; code unchanged in that part | suite |
| T7 | held as designed | `p4 exhaust-first` |
| T8 | held for v4, v7, `Ulid::new`; **limit: S4** for the monotonic ULID | `p11` |
| T9 | **broken for the monotonic ULID after `fork` in this tree** (wave 2 C1, fix under way elsewhere); held across threads | `p11`: same ULID in 158 of 200 rounds, same v7 UUID in 0. `p14`: 64 threads from a cold start, 1 280 000 of each, all distinct, each thread's list increasing |
| T10 | held, no panic or wrap; **limit: S4** | `p11`, `p15` (log time stamps at 1970, 1 ns before, year 10000, far future, far past: well formed, clamped) |
| T11 | held | `p12` |
| T12 | held, with S5 | `p7`, `p13` |
| T13 | held | `p12` |
| T14 | held as far as the machine code read here goes | section 5 |
| T15 | held | `p2`, `p3` (buffer zero after every error, also for a buffer that is too small) |
| T16 | held | `p2` |
| T17 | held | `p2`; `strace` and symbols: the library writes nowhere but through a sink |
| T18 | held, but see S3 | `p8`, `p9` |
| T19 | held | `p8` |
| T20 | held | `p8`, `p9` (Python `json.loads`, strict, duplicate keys refused, NaN refused) |
| T21 | held for memory; **S2** for time spent on a long key | `p7 log` |
| T22 | held | `p10`, `p14` |
| T23 | held, limits as in promise 8 | `p1`, `p10` |
| T24 | held in the library; the script that enforces it has gaps (S6) | undefined symbols of the built library name no `getenv`; S6 |
| T25 | held | section 6 |
| T26 | held | compiler |
| T27 | held for frames, attributes and direct causes; **S1** for causes behind `Box`, `Arc`, `io::Error` | `p1`, `p15` (100 000 frames and attributes: 32 and 16 kept) |
| T28 | held | `p15` |
| T29 | held at every optimisation level tried | `p3` |
| T30 | held | `p12` |

## 4. Verification of earlier fixes

Each original attack was run again on the current code.

| Finding | Result |
|---|---|
| B1 (critical): a sink error whose drop panics | fixed. `Logger::log` and `Logger::flush`: no panic got out, `sink_panics` counted 2 |
| B2: `Error::from(io::Error)` with a failing `Display` | fixed, no panic |
| B3: `{:?}` and `report()` with a failing cause | fixed, no panic |
| B4: drop of a long chain | fixed for `with_source(error)` (1 000 000 levels on a 256 KiB stack). **Not** for an error behind `Box`, `Arc` or `io::Error::other`: S1 |
| B5: writer that is always interrupted | fixed, both sinks and flush came back |
| B6: forged report line | fixed: `"m [x.y, internal] position=1" [a.b, other] a_1_b=2`; a foreign cause with brackets and a line break is quoted and escaped |
| B9: later fields pushed out | fixed: 18 hostile headers of 2 048 control characters and a hostile message, `user` and `ip` present in both forms (lines of 45 K bytes) |
| B10: caller type named `str` | fixed (test in the suite passes; not re-written by me) |
| B11: `privateKey` | fixed. Still shown, as documented: `pwd`, `auth`, `access_key`, a zero-width space inside the word, Cyrillic and full-width look-alikes |
| A1: a handle that is not the kept one | unit tests of the fix pass; through the public API the real descriptor reuse of `p5` leaves the foreign file open and unread |
| A2: `Debug` of `hex::Display` | fixed: no data in it (`p2`) |
| A3: wording of the check | reworded in `random/mod.rs` and `os_unix.rs`; true as written |
| A4: other Unix systems | unit tests pass on Linux in the "no numbers" mode; nothing run on such a system |
| C1 (wave 2, critical): `fork` | **still open in this tree**, see the verdict |
| C5 (wave 2): wording of `token` | still open: S5 |

The same class, looked for elsewhere. Values of user code that are dropped: all inside `guard::contain` in the log path; outside logging it is the caller's panic, as documented. `Display`/`Debug` of foreign values: `foreign_text` (capped, handles `Err`) and the capped log writer are the only two places; no `to_string()` or `format!` on a foreign value is left in library code. Recursion: only the drop of S1. Loops: every one has a bound (interrupt counters, 32 causes, 2 048 tries, key renaming) except the key scan of S2, which is bounded only by the key. Locks: `GLOBAL`, the scope list, the sink mutex, the two generator mutexes and the handle slot; user code runs under the sink mutex only (the writer), every poison is recovered. Allocations in library code that do not go through `try_reserve` are all of fixed or capped size (listed by a search; S5 names the two that matter).

## 5. Machine code

Built with `cargo rustc --release --lib -- --emit asm -C opt-level=N -C codegen-units=1` for N = 0, 1, 2, 3, `s`, `z`, and a caller crate with fat LTO. rustc 1.97.0, x86-64, default target features. This says what this compiler did with this source and nothing about another compiler or target.

- **`ct::eq`, read by hand at every level.** Branches: the two lengths at the top, then loop counters only. Level 3 and 2: three loops (32 bytes with `pxor`/`por`, 4 bytes, 1 byte). Level 1: 4-byte and 1-byte loops. `s` and `z`: one byte loop (`xorb`, `orb`, `incq`, `cmpq`, `jne`). Level 0: calls to the iterator, `bitxor` and `black_box`, one branch on "iterator ended". The folded byte is stored to the stack, then one `cmpb $0` and `sete`. No table.
- **`Secret::eq_ct` and `ct::eq` inlined into a caller with fat LTO** (also against a constant and for fixed 32-byte arrays): the same loops, or straight-line `pxor`/`por` for a fixed length; `black_box` store and one compare at the end. No early exit.
- **`Base64::decode_text`, read by hand at levels 3 and 1**, after the change of check order. Inner loop: the byte goes through `lea`, `sub`, `or`, `shr $8`, `not`, `neg`, `and`. Branches in the loop: end of text; the `ignore_whitespace` setting; with it on, `cmpq $32` and `btq` on the byte (white space, public by the docs); group counter `cmpl $4`; end of the output buffer after each of three bytes. The "bad" flag is tested once after the loop; `shape_error` and the plain second pass are behind it.
- **`Hex::decode_text`, read by hand at level `s`**: the loop calls `Hex::value_of` (no conditional jump in it at any level) twice per byte pair and ends on a counter; a second loop over what has no room; then `testb %bpl, %bpl` on the flag; only behind it `cmpb $10`, `cmpb $6`, `cmpb $5` on data. At levels 2 and 3 the same compares are at the end of the function behind the flag test (found by a scan, levels 2 and 3 not read line by line).
- **`Base32::decode_text`**: scanned at every level, loop read in the source. Compares with constants in the function: `$32` (white space), `$5`, `$6` (group and tail sizes). At `s` and `z` it calls `symbol_value`, whose only branches are the ends of the two span lists.
- **Level 0**: nothing is inlined, so the helpers can be judged one by one. `mask_in_range`, `mask_eq`, `Hex::value_of`, `Base64::value_of`, `Base64::symbol_of`, `digit_of`: no conditional jump. `mask_of` and `Base32::fold` branch on a setting. `put` branches on "buffer full".
- No jump table and no load from a table indexed by a data byte in any of these functions at any level. The scan is a script of mine (compare of a small constant followed by a jump; indirect jumps; indexed loads from constants) and can miss a shape I did not think of.

**The wipes** (`p3`, reading `/proc/self/mem` after the call), at levels 0, 1, 2, 3, `s`, `z` and with fat LTO, the same at each: after dropping a `Secret<Vec<u8>>`, `Secret<String>`, `Secret<Box<[u8]>>`: 0 copies. `Secret<[u8; 48]>`: 0 copies, but 1 at level 0 (the copy made by the move into `Secret::new`: the stated limit). A `Secret<Vec<u8>>` that grew past its capacity: 1 copy (the stated limit). Raw bytes of `token` and `token_hex` after the call, 100 rounds: 0. Decoded bytes of a key after a decode that failed at its last character, for hex, base64, base32, `trailing_bits`, `decode_into` and a too-small buffer: 0. A control (a plain `Vec`) left 1 copy, so the method sees what it should.

What is wiped, and when: the value inside a `Secret` when it is dropped (full capacity for `Vec<u8>` and `String`); the 256-byte draw buffer of `below`, `between`, `shuffle`, `choose` at the end of the call and again on drop; the one byte of the seeding gate; the raw bytes behind a token before `token` returns; the output of every failed decode. Not wiped: the temporary array inside `u8()` to `u128()`, `array()` and the 10 or 16 random bytes of an ID (returned to the caller); the line buffer of a log record (it holds no `Secret`); values in registers.

## 6. What the `strace` run opened

`strace -f -e trace=openat,open,connect,socket,socketpair,bind,execve,clone,clone3,fork,vfork` on `pall`, a probe that calls every module (random of every kind, tokens, both ID types and generators, the three codecs, errors, both global sinks on stderr, both sinks on stdout, a scoped logger, flush):

```
execve("./target/release/pall")
openat("/etc/ld.so.cache")                     the loader
openat("/lib/x86_64-linux-gnu/libgcc_s.so.1")  the loader
openat("/lib/x86_64-linux-gnu/libc.so.6")      the loader
openat("/proc/self/maps")                      the Rust runtime, before main (stack guard)
openat("/dev/random", O_RDONLY|O_NONBLOCK|O_CLOEXEC)
openat("/dev/random", O_RDONLY|O_CLOEXEC)
openat("/dev/urandom", O_RDONLY|O_NONBLOCK|O_CLOEXEC)
```

No socket, no connect, no second `execve`, no new thread or process. The undefined symbols of the built library name no `getenv`, no socket call and no `exec`; from std it reaches `stdio`, thread-locals, `catch_unwind` and `abort` (the last from std's own generic code).

`cargo package --list` would ship 95 files: the sources, `tests/`, `tools/`, `LICENSE`, `README.md`, and all of `docs/` (the plan, the proposal, every review record, this file). No scratch file, probe or secret. The plan and the review records describe attacks in detail; whether they belong in the published crate is for the owner (an `exclude` key would need a place on the allowed list of the check script).

Small things seen on the way: `src/limits.rs` line 9 still carries `#![allow(dead_code)] // SKELETON: remove when every package has landed`; with the line taken out the crate builds with no warning, so it can go.

## 7. Limits that must be documented for users

Suggested wording, to stand next to the five limits of PLAN.md section 7.

1. **Logging, a writer that fails in the middle** (until S3 is fixed): "A record is one line as long as the writer takes whole lines. When a writer takes a part of a line and then fails, the half line stays, and the next record is written right after it."
2. **Logging, a writer that waits**: already said in `log/mod.rs`. Add to the security document: "A log call waits for as long as its writer waits. A pipe that nobody reads stops every thread that logs."
3. **Logging, the panic hook**: "A caught panic still runs the panic hook of the program. A hook that itself panics ends the program; xbase cannot catch that."
4. **Logging, who may change the logger**: "Any code in the program can replace or remove the logger of the program or change its level (`set_logger`, `clear_logger`, `set_level`). A sink that is not one of the built-in ones gets every field as it was given: only a `Secret` is hidden from it, a value under a key such as `password` is not."
5. **Logging, long keys** (until S2 is fixed): "The key of a field is read whole. Do not use text from outside as a key without a limit on its length."
6. **Secrets**: "A `Secret` is wiped when it is dropped. It is not wiped when it is never dropped: `mem::forget`, a leaked `Box` or `Arc`, a `static`, `process::exit`, a panic with `panic = "abort"`, a signal that ends the program."
7. **Errors**: "An error wrapped in `Box`, `Arc` or `std::io::Error::other` and used as a cause is outside the cap of 1 024 causes and is dropped by recursion; some thousands of levels of such wrapping overflow a small stack." (S1)
8. **IDs and the clock**: "The generators never go below the largest time they have seen. One reading of a clock that is far ahead is kept until the real clock has passed it or the program is started again. In that time every monotonic ULID is the one before plus 1 and holds no new random bits." (S4)
9. **IDs and `fork`**: the wording of wave 2, C1, if the fix does not remove the limit.
10. **Memory**: the wording of S5.
11. **Random source and descriptors 0, 1, 2** (a question, see section 8): "In a program that is not started by the Rust runtime (a library loaded by a C program) and whose standard descriptors are closed, the kept handle of the random source can get the number 0, 1 or 2."
12. **Constant time**: `docs/security.md` can add what was read: "The machine code of `ct::eq` and of the three decoders was read once, for rustc 1.97.0 on x86-64, at optimisation levels 0 to 3, `s` and `z`: no branch on a data byte and no table indexed by data on the success path. On the failure path the time tells where the first bad character is."

Over-claims in doc comments, with the exact sentence:

| Where | Sentence | Why it says too much |
|---|---|---|
| `src/log/mod.rs` 88–89 | "The built-in sinks also escape every string, so that one record is always exactly one line" | S3 |
| `src/log/text.rs` 129–130 (and the same in `json.rs`) | "A writer that fails, or memory that is refused, drops the record" | a writer that fails after a short write leaves half the record in the output |
| `src/hex.rs` 27–28, `src/base64.rs`, `src/base32.rs` 37–38 | "memory that is refused is an error (`xbase.alloc.failed`), never a crash" | S5 |
| `src/random/token.rs` 31 | "The call does not stop the program for any length." | S5, and memory overcommit |
| `src/ulid/mod.rs` 42–46, `src/uuid/mod.rs` 49–52 | "when the clock went back" / "stays behind until the clock has caught up" | true, but gives no hint that one bad reading can last for the life of the program (S4) |
| proposal section 6, row T9 | "fork children differ in the random bits" | false for the monotonic ULID in this tree |

Every other security statement I read in `src/` (the random source and what its check can and cannot catch, the wipe limits, the constant-time paragraph, the escape set, what redaction does not do, the foreign-code section of `error`) is true as written, as far as my probes go.

## 8. What I could not check

- macOS, the BSDs, Android, Windows, wasm, 32-bit targets, other architectures: nothing was run. The values of `O_NONBLOCK` for architectures other than x86-64 were not run.
- A kernel that is not yet seeded, and kernels before 5.6.
- The system clock itself was not changed (the machine is shared); S4 and T10 were run through `next_from_parts` and the `clock` option of the sinks.
- The race of A3 (a descriptor swapped twice during one read) was not produced.
- The fork fix and the hardening tests that other agents are writing: not seen.
- A program whose descriptors 0, 1, 2 are closed and that is not started by the Rust runtime. In a Rust binary std puts `/dev/null` on them before `main` (ran: the random handle got number 3, the stderr sink wrote to `/dev/null`, no error). **Question:** in a `cdylib` loaded by another runtime this does not happen; the handle to `/dev/urandom` could then be descriptor 2 and `log::init` would write to it (the write fails, the device is read-only). Not run.
- Timing was not measured; the machine code was read. Base32 and hex at levels 2 and 3 were scanned by a script and not read line by line.
- Memory after a wipe was checked in this process layout and allocator (glibc) only; registers, swap and core dumps cannot be checked this way.
- Rust 1.85.0 was not used for the machine-code reading.
- `tools/check.sh --release` as a whole was not run by me; the plain `tools/check.sh` and the self-test (213 cases) were, in scratch copies.
