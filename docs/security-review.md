# Final security review of xbase

Reviewer: S1, an independent agent that built none of this code.
Tree: branch `claude/busy-lovelace-we9qee` at `9746dba`.
How it was run: a scratch copy of the tree, Linux x86-64 (kernel 6.18), rustc 1.97.0. Nothing in the repository was changed except this file. "Ran" means a probe was written and run in the scratch copy.

**Status: work in progress. Findings are written here as soon as each is confirmed. Sections 1 and 3 to 8 are filled in at the end.**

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
