# xbase

Errors, logging, OS random numbers, UUID and ULID IDs, and base64, hex and base32 encodings for Rust, built on std only.

xbase is the foundation library of a family of libraries (see [Layers](#layers)). The other libraries return its error type, log through it, and take their IDs and encodings from it. It is written for input that is not trusted, and it puts security first: where something cannot be done safely, it returns an error; it never falls back to something weaker.

- **Zero dependencies.** No crates, no build script, no `unsafe`.
- **No panics.** Every function that can fail returns `Result<_, xbase::Error>`.
- **No hidden inputs.** No environment variable is read, no file is opened except the two random devices of the kernel, no network, no child process.
- **Strict by default.** Decoders and parsers accept one spelling. Lenient behaviour has to be asked for by name.

## What is in it

| Area | What |
|---|---|
| Errors | `Error`, `ErrorKind`, `Result`, the `Context` trait, attributes, a report with causes. One error type for the whole family, one pointer wide. |
| Secrets | `Secret<T>` (never printed, wiped when dropped), `ct::eq` (comparison that does not stop at the first difference). |
| Encodings | `hex`, `base64` (standard and URL-safe), `base32` (RFC 4648, base32hex, Crockford). |
| Random | Bytes, integers, ranges, shuffle, choose and tokens, from the kernel or not at all. |
| IDs | `Uuid` (versions 4, 7 and 8; every version can be parsed and inspected) and `Ulid`, with generators that keep IDs in order. |
| Logging | Levels, records with fields, text lines and JSON lines, one logger for the program and one per thread for tests. Off until the program turns it on. |

## Install

```toml
[dependencies]
xbase = "2026.11"
```

Minimum Rust version: 1.85 (edition 2024).

### Versions

xbase uses calendar versions: `YEAR.MONTH.PATCH`. The first release is `2026.11.0`.

- Within one calendar year, releases only add things. `xbase = "2026.11"` is safe to update through all of 2026.
- A breaking change can only come with the first release of a new year.
- An error code, once released, keeps its text and its meaning.
- [`CHANGELOG.md`](CHANGELOG.md) lists what each release holds.

### Platform support

**2026.11.0 is tested on Linux only** (x86-64). The full statement is under [Platforms](#platforms). In short: on macOS and other Unix systems everything is expected to work, but nothing was run there; on Windows everything works by design except operating-system random numbers, which return an error.

## A short tour

Every example below is run by `tests/readme.rs`, which also compares its text with this file.

### Errors

One error type, with a kind to branch on, a stable code for exact identity, a message, context added on the way up, small attributes, and a cause.

```rust
use xbase::{base64, Context, Error, ErrorKind, Result};

fn key_from(text: &str) -> Result<Vec<u8>> {
    base64::decode(text.trim_end()).context("decoding the key")
}

assert_eq!(key_from("Zm9vYmFy\n")?, b"foobar");

let error = key_from("Zm9v!mFy").unwrap_err();
assert!(error.is(ErrorKind::InvalidInput));            // a kind to branch on
assert!(error.has_code("xbase.base64.invalid_char"));  // a code for exact identity
assert_eq!(error.position(), Some(4));                 // where, never what
assert_eq!(
    error.to_string(),
    "decoding the key: a character that is not in the alphabet of this base64 codec"
);
// `{:?}` prints the report: the line, the code, the kind, the attributes, the causes.
assert_eq!(
    format!("{error:?}"),
    "decoding the key: a character that is not in the alphabet of this base64 codec \
     [xbase.base64.invalid_char, invalid_input] position=4"
);

// Errors of the standard library convert with `?` and keep their kind.
let missing = std::fs::read("/no/such/file").context("reading the key file").unwrap_err();
assert!(missing.is(ErrorKind::NotFound));
assert!(missing.find_source::<std::io::Error>().is_some());

// Another library declares its own codes as plain constants. No macro, no new type.
const DEPTH: &str = "xdata.json.depth";
let too_deep = Error::new(ErrorKind::LimitExceeded, DEPTH, "the JSON value is nested too deep")
    .with_attr("depth", 900u32);
assert_eq!(format!("{too_deep:?}"), "the JSON value is nested too deep [xdata.json.depth, limit_exceeded] depth=900");
```

- Errors made by xbase carry positions and lengths, never bytes of the input. A broken key does not end up in a log.
- `Display` and `Debug` escape every control character, every direction override, every invisible character and every space that is not the plain space, so an error text cannot start a new line or drive a terminal, and two different texts do not look the same. The list is fixed in the code and written out in the docs of `xbase::error`; it was taken from Unicode 16.0.
- An error keeps at most 32 context frames, 16 attributes and 1 024 causes; a report shows 32 causes. An error that becomes a cause inside a `Box`, an `Arc` or a `std::io::Error` is taken out of the wrapper, so the cap holds for it too.

### Encodings

```rust
use xbase::{base32, base64, hex};

assert_eq!(base64::encode("foobar")?, "Zm9vYmFy");
assert_eq!(base64::URL_SAFE_NO_PAD.encode([0xfb, 0xff, 0xfe])?, "-__-");
assert_eq!(hex::encode([0xde, 0xad])?, "dead");
assert_eq!(base32::encode("foobar")?, "MZXW6YTBOI======");

// Strict by default: exactly one text for each byte string.
assert!(base64::decode("Zh==").is_err());          // unused bits that are not zero
assert!(base64::decode("Zm9v\nYmFy\n").is_err());  // white space
assert!(base64::decode("Zm9vYg").is_err());        // padding left out
assert!(hex::LOWER.decode("DEAD").is_err());       // the other case

// Lenient only by name.
let pem_body = base64::STANDARD.ignore_whitespace(true).decode("Zm9v\nYmFy\n")?;
assert_eq!(pem_body, b"foobar");
let either = base64::STANDARD.decode_padding(base64::Padding::Optional);
assert_eq!(either.decode("Zm9vYg")?, b"foob");
assert_eq!(hex::decode("DEADbeef")?, [0xde, 0xad, 0xbe, 0xef]);  // `hex::decode` reads both cases
assert_eq!(base32::CROCKFORD.decode("csqpyrk1e8")?, b"foobar");  // so does Crockford, by its rules

// Into a buffer of your own, with no allocation.
let mut buf = [0u8; 16];
assert_eq!(base32::CROCKFORD.encode_into(b"foobar", &mut buf)?, "CSQPYRK1E8");
assert_eq!(hex::display(&[1, 2, 255]).to_string(), "0102ff");
```

- `encode` returns a `Result`: the only ways it can fail are a length that does not fit the address space and memory that is refused. Both come back as errors. See [the limits](#what-xbase-cannot-promise) for what no library can do about memory.
- Crockford's base32 has no padding, and the two Crockford presets never read any, whatever padding rule is asked for.
- When `decode_into` fails, the whole buffer is set to zero, so no half-decoded key stays behind.
- There is one implementation of each codec, written with no table lookup and no branch on the data, so the same code is fit for keys. See [the limits](#what-xbase-cannot-promise).

### Random numbers, tokens and secrets

```rust
use xbase::{ct, random, Secret};

random::ready()?;                    // at start-up: fail early if there is no source
let session = random::token(32)?;    // 32 random bytes as 43 URL-safe characters
assert_eq!(session.len(), 43);
let dice = random::between(1, 6)?;   // both ends included, no modulo bias
assert!((1..=6).contains(&dice));
let mut deck: Vec<u8> = (0..52).collect();
random::shuffle(&mut deck)?;

// A secret does not print, and is wiped when it is dropped (best effort).
let key = Secret::new(random::bytes(32)?);
assert_eq!(format!("{key:?}"), "Secret([redacted])");

// Compare secrets with `ct::eq`, not with `==`.
let presented = key.expose().clone();
assert!(ct::eq(key.expose(), &presented));
```

- Every random byte comes from the kernel (`/dev/urandom`), or the call fails. There is no generator inside the program and no fallback.
- Nothing random is kept between calls. On failure the caller's buffer is all zero.
- Call `random::ready()` before the program enters a chroot or a sandbox: the handle that is open by then keeps working inside.
- IDs are not secrets. For anything that must not be guessed, use `random::token`.

### UUID and ULID

```rust
use xbase::uuid::Version;
use xbase::{Ulid, Uuid};

let a = Uuid::v7()?;
let b = Uuid::v7()?;
assert!(b > a);                            // in order inside one running program
assert!(b.to_string() > a.to_string());    // and the text sorts the same way
assert_eq!(Uuid::v4()?.version(), Some(Version::V4));

let parsed: Uuid = "017f22e2-79b0-7cc3-98c4-dc0c0c07398f".parse()?;
assert_eq!(parsed.version(), Some(Version::V7));
assert_eq!(parsed.unix_millis(), Some(1_645_557_742_000));
assert!(Uuid::parse("017f22e279b07cc398c4dc0c0c07398f").is_err());  // strict: one form
assert_eq!(Uuid::parse_lenient("{017F22E2-79B0-7CC3-98C4-DC0C0C07398F}")?, parsed);

let ulid = Ulid::new()?;                   // 48 bits of time, 80 fresh random bits
assert_eq!(ulid.to_string().len(), 26);
let first = Ulid::monotonic()?;            // each one above the one before
assert!(Ulid::monotonic()? > first);
let read: Ulid = "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse()?;
assert_eq!(read.unix_millis(), 1_469_922_850_259);

// Without a clock or a random source (tests, Windows): you give both.
let fixed = Uuid::v7_from_parts(1_645_557_742_000, [0xAB; 10])?;
assert_eq!(fixed.to_string(), "017f22e2-79b0-7bab-abab-abababababab");
```

- `Uuid::v7` follows RFC 9562 method 1: a 12-bit counter and 62 fresh random bits in every ID. When the clock steps back by up to 10 seconds, the generator keeps the last time it used; nothing waits and nothing fails.
- `Ulid::monotonic` follows the ULID spec: inside one millisecond the next ID is the last one plus 1, so whoever sees one ID knows the next. `Ulid::new` has 80 fresh random bits every time.
- **The order holds inside one running program, except across a correction of the clock by more than 10 seconds backwards.** A clock that reads more than 10 seconds behind the largest reading a generator has seen is taken as a clock that was wrong and has been set right: the generator starts again from that reading with fresh random bits, and the IDs made from then on are below the ones made while the clock was ahead. So one wrong reading of the clock does not decide every later ID of the program.
- What a `fork` does is under [the limits](#what-xbase-cannot-promise).

### Logging

Nothing is written until the program turns logging on. A library that logs through xbase stays silent in a program that never does.

```rust
use xbase::log::{Level, LevelFilter};

// In `main`:
xbase::log::init(LevelFilter::Warn);        // text lines to stderr; `init_json` writes JSON lines
let _flush = xbase::log::flush_guard();     // flushes the logger when `main` ends
xbase::log::set_level(LevelFilter::Info);   // the level can change while the program runs
assert!(xbase::log::enabled(Level::Info));
assert!(!xbase::log::enabled(Level::Debug));
```

A call is a message and then fields. The message is not a format string: data belongs in fields, where it keeps its name and can be hidden by its key. A test gives its own thread a logger with `scoped` and reads the lines back from a `MemorySink`:

```rust
use xbase::log::{Logger, MemorySink};
use xbase::{Error, ErrorKind, Secret};

fn login_failed(user: &str, token: &Secret<String>) {
    xbase::warn!(target: "audit", "login failed", user = user, tries = 3, token = token);
}

// A logger for this thread only, and a sink that keeps the lines.
let sink = MemorySink::text();
let scope = xbase::log::scoped(Logger::new(sink.clone()));
login_failed("alice", &Secret::new(String::from("hunter2")));
xbase::info!(target: "app", "line\nbreak", password = "pw", note = "two words");
xbase::debug!(target: "app", "not written: the level of a new logger is Info");
assert_eq!(
    sink.lines(),
    [
        r#"WARN  audit "login failed" user=alice tries=3 token=[redacted]"#,
        r#"INFO  app "line\nbreak" password=[redacted] note="two words""#,
    ]
);
drop(scope);

// The same records as JSON lines.
let sink = MemorySink::json();
let _scope = xbase::log::scoped(Logger::new(sink.clone()));
let failure = Error::new(ErrorKind::Timeout, "app.db.timeout", "the database did not answer");
xbase::error!(target: "app", "request failed", status = 500, error = failure);
assert_eq!(
    sink.lines(),
    [concat!(
        r#"{"level":"error","target":"app","msg":"request failed","status":500,"#,
        r#""error":{"message":"the database did not answer","code":"app.db.timeout","kind":"timeout","causes":[]}}"#,
    )]
);
```

- **One record is one line, and one record never shares a line with another.** Every string is escaped by one shared escaper; no control code, terminal escape, direction override or invisible character passes from data into a line. When a writer takes a part of a line and then fails (a full pipe, a full disk), the half line stays in the output as a broken line by itself, and the next record begins with a line break.
- **Redaction.** A `Secret` is always written as `[redacted]`. The built-in sinks also hide the value of every field whose key contains one of `password`, `passwd`, `secret`, `token`, `authorization`, `api_key`, `apikey`, `cookie`, `credential`, `private_key`, `session`. Keys and words are compared in lower case with everything but the letters `a` to `z` and the digits taken out, so `privateKey`, `X-Api-Key`, `pass word` and `pass/word` are hidden too. A key longer than 1 024 bytes is hidden without being read. `redact_keys` adds words.
- **A log call returns `()`.** It does not return an error, does not panic and does not wait on itself. A sink that fails or panics is counted in `xbase::log::stats()`.
- **Size limits.** A message is cut at 8 192 bytes, a value at 2 048 (a sink can be told up to 65 536), a key at 64, a line at 65 536; at most 64 fields are written. A field that is too long for what is left of its line never takes the room of a later field: the fields that fit are written first, then the long one, cut to the room that is left, with `…[cut]` after it. A field is lost, and counted in `fields_dropped`, only when the line has no room even for its key and the mark. Put the fields that matter first.
- A real sink with timestamps writes `2026-11-21T15:36:02.123Z WARN  audit "login failed" ...`; the JSON form has a `"ts"` member. Times are UTC.

## The rules

| Rule | How it is kept |
|---|---|
| Standard library only. No dependencies, no dev-dependencies, no build script, no proc macros, no cargo features. | `Cargo.lock` lists one package; the check script reads `Cargo.toml` against a list of allowed lines. |
| No `unsafe`. | `#![forbid(unsafe_code)]`, and the check script refuses the word. |
| No public function panics, for any input. | A clippy `deny` block (unwrap, expect, panic, indexing, slicing, casts, arithmetic), word bans in the check script, and a never-panic test over every entry point (`tests/never_panic.rs`). |
| No hidden inputs. | The check script refuses `env`, `stdin`, `net`, `process`, backtraces, `available_parallelism` and the file-system words in library code, each with at most one named exception. The examples in doc comments, hidden lines included, and the tests are read too: no child program, no socket, no environment variable and no file in a doc example. |
| xbase itself never logs. | A layer rule: only `src/log/` may name the log module. |
| Rust 1.85, edition 2024. | `cargo +1.85.0 test` in the release check. |

What "no public function panics" covers is the code of xbase. Where xbase runs code of the caller (the `Display` or `Drop` of a cause held by an `Error`, a writer, a sink), a panic raised there is caught inside a log call and nowhere else. An `Err` returned by such a `Display` is never turned into a panic.

## Security promises and limits

The threat list, with the design point and the test behind each row, is in [`docs/security.md`](docs/security.md). The records of the independent reviews are in [`docs/review/`](docs/review/), with an index in [`docs/review/README.md`](docs/review/README.md).

### What xbase promises

1. Random bytes come from the kernel, or the call fails. There is no weaker fallback anywhere in the code.
2. A random device that was replaced, or a file handle that was closed and reused, is caught on the next call: the open handle is checked before and after every read.
3. No decoder accepts two different texts for the same bytes, unless its name says it is lenient.
4. No parser can be made to panic, read out of bounds, or allocate more than the size of its input.
5. No error made by xbase contains input bytes.
6. A `Secret` never appears in `Debug` output, in an error, or in a log line.
7. One log record is one line, and no record shares a line with another, also when a writer fails part of the way through a line. No control code, terminal escape or direction override passes from data into a log line or an error text.
8. A logging call never panics, never deadlocks and never returns an error to the caller.
9. xbase has no dependencies, no build script and no `unsafe`.

### What xbase cannot promise

- **Constant time is written into the code, not proven on machine code.** `ct::eq` and the codecs are written so that, for input of a given length, the same instructions run whatever the bytes are. Safe Rust has no way to forbid the compiler from adding a branch, and `black_box` is only a hint. The machine code of `ct::eq` and of the three decoders was read once, for rustc 1.97.0 on x86-64, at optimisation levels 0 to 3, `s` and `z`: no branch on a data byte and no table indexed by data on the success path. On the failure path the time tells where the first bad character is. That says what one compiler did with one version of the source, and nothing about another compiler or target. Lengths, the padding count, where white space sits when it is skipped, and whether the input was valid at all are not hidden.
- **Wiping a secret is best effort.** Copies made before the wipe, by moves or by the allocator, are not reached: a `Vec` that grew and moved, an array that was moved, values in registers or on the stack, swap space, core dumps. `expose().clone()` makes a plain copy that nothing wipes. The compiler is allowed to drop a store to memory that is about to be freed; `black_box` makes that unlikely, not impossible.
- **A secret is wiped when it is dropped, and only then.** It is not wiped when it is never dropped: `mem::forget`, a leaked `Box` or `Arc`, a `static`, `process::exit`, a panic with `panic = "abort"`, a signal that ends the program.
- **`panic = "abort"`.** With it, a panic inside a log sink or inside a `Display` value of the caller cannot be caught by anyone, and ends the program.
- **A caught panic is not silent, and the panic hook is the program's.** Rust runs the panic hook before a panic can be caught, and the default hook writes `thread ... panicked at ...` to stderr. xbase does not replace the hook, because the hook belongs to the whole program. A hook that itself panics ends the program; xbase cannot catch that.
- **A log call waits for as long as its writer waits.** A pipe that nobody reads stops every thread that logs to it. A writer that loops inside `write` holds the log call and the lock of its sink.
- **Any code in the program can change the logger.** `set_logger`, `clear_logger` and `set_level` are open to every library in the program: each can replace or remove the logger of the program or change its level.
- **A sink of your own gets every field as it was given.** Only a `Secret` is hidden from it; a value under a key such as `password` is not, and nothing is escaped or cut. The key list, the escaping and the caps are features of the built-in sinks.
- **After a writer panicked, the next record begins with a line break.** Nobody can say how much a writer wrote before it panicked. When it had written nothing, that gives one empty line.
- **IDs and the clock.** The order of generated IDs holds except across a correction of the clock by more than 10 seconds backwards (see [UUID and ULID](#uuid-and-ulid)). Up to 10 seconds, a generator keeps the largest time it has seen: a `Uuid::v7` carries that time, and every `Ulid::monotonic` in that span is the one before plus 1, with no new random bits. When a generator has made more UUIDs in one millisecond than its counter holds, the time in its UUIDs runs ahead of the clock.
- **`fork`.** IDs are in order inside one running program only. After a `fork`, the child has a copy of the generator's state. The generators note which running program used them last; in a child, the first call of `Uuid::v7`, `Ulid::monotonic` or a generator's `next` does not count on from the copied state: it moves the time 1 millisecond past the copied time (or to the clock, when that is later) and takes fresh random bits. So the first ID of a child is above every ID made before the `fork`, and parent and child do not share it. Between the parent and the child nothing is promised but that their IDs differ in the random bits. The check goes by the process ID and cannot see a child that was given the very ID its parent had (the first program of a new ID space whose parent was the first of its own, or an ID that came round again); make the first ULID of such a child with `Ulid::new`. `next_from_parts` makes no such check: its time and random bits are the caller's. And: **do not `fork` a program with several threads while another thread may be making an ID or reading random numbers.** That thread can hold a lock at the instant of the `fork`, the copy in the child is never unlocked, and the child's next call waits for ever. Nothing in the test suite runs a real `fork`: the rule is tested on a state copied by hand, and was run with a real `fork` once, by hand, in the review.
- **Memory.** A buffer whose size comes from the input is asked for in a way that can fail, and a refusal is the error `xbase.alloc.failed`; a size that overflows is an error too. The error value itself and a few other small pieces of fixed size are allocated in the normal way: a program that cannot get even those is ended by the allocator, as any Rust program is. And on Linux with over-commit, or in a container with a memory limit, an allocation can succeed and the program be killed later, when the memory is written. Put a limit of your own on any length that comes from outside (`random::bytes`, `random::token`).
- **A descriptor reused between the two checks.** Other code in the same program that closes the descriptor of the random device, lets another file take its number during a read, and puts the device back before the second check, is not caught, and the bytes of that read came from the other file. When the second check does refuse a read, the read has already happened: it may have taken bytes out of a pipe or a socket of that other code. Only a program that closes descriptors it does not own can get there; nothing outside the program can.
- **A named pipe in the place of a random device.** On Linux and Android, on the architectures where xbase knows the flag for certain, the devices are opened without waiting and a pipe is refused at once. On every other system a pipe put there by someone with the right to change `/dev` makes the call hang. Bytes from a pipe are never returned.
- **Systems other than Linux and Android** have no fixed device number to compare with. The first handle is taken on trust as "a character device"; every later one must be the same device.
- **Long log lines can interleave.** A line longer than `PIPE_BUF` (4 096 bytes on Linux) written to a pipe or a file that another process also writes to can be mixed with that process's output. Inside one program a sink writes one line at a time.
- **The message of a log record is not searched for secrets,** and neither is the text of a value. A field is hidden by its key or by its type, never by what its value prints: a struct logged with `debug()` or `display()` shows every one of its members, also one named `password`. Keys that the word list does not know are shown (`pwd`, `pass`, `auth`, `bearer`, `key`, `jwt`, `signature` and others), and so are keys spelled with look-alike letters.
- **A line has a fixed size.** With the default caps the first 20 fields of a record always fit whole. A record with more and larger fields fills the line: a field that is too long is then cut, and fields that find no room at all are lost (counted in `fields_dropped`).
- **The escape set is a fixed list.** It holds every control, format and invisible character and every space but the plain one, as of Unicode 16.0. A character of that kind that a later version of Unicode adds is not escaped until the list is brought up to date. Private-use characters, unassigned code points, combining marks and letters that look like other letters are written as they are.
- **Code of the caller inside an error.** A cause's `Display` or `Drop` that panics is not caught outside a log call: the panic passes through `{:?}`, `report()`, the conversion with `?`, or the drop. An error wrapped in a type that xbase does not know (a wrapper of your own, a wrapper around a wrapper such as `Box<Box<Error>>`) is outside the cap of 1 024 causes and is dropped by recursion; some thousands of levels of such wrapping overflow a small stack.
- **Descriptors 0, 1 and 2.** In a program that is not started by the Rust runtime (a library loaded by a C program) and whose standard descriptors are closed, the kept handle of the random source can get the number 0, 1 or 2, and a sink on "standard error" would then write to it. A Rust program does not get there: the runtime puts `/dev/null` on the three numbers before `main`.
- **`random::array::<N>()` puts `N` bytes on the stack.** A very large `N` (fixed when the program is compiled, never by input) can overflow the stack, which ends the program. Use `random::bytes` or `random::fill` for large sizes.
- **Nothing was run on macOS, the BSDs, Android, Windows or wasm,** on a 32-bit target, on a Linux kernel before 5.6, or at real early boot. See below.

## Platforms

**2026.11.0 is tested on Linux only** (x86-64, glibc, kernel 6.18 on the build machine).

| Platform | Errors, encodings, `Secret`, `ct`, UUID and ULID parsing and `*_from_parts` | Logging | OS random; `Uuid::v4`, `Uuid::v7`, `Ulid::new`, `Ulid::monotonic`, `random::*` | Status |
|---|---|---|---|---|
| Linux, Android | works | works | works: `/dev/urandom`, checked as character device 1:9; `/dev/random` read once for seeding | **Linux: tested.** Android: same code, not tested. Kernels before 5.6: the first call may wait for entropy; not tested. Only x86-64 was run; the device-number check is the same on all Linux architectures by kernel design, but was not run elsewhere. |
| macOS, iOS, FreeBSD, OpenBSD, NetBSD, other Unix | works by design | works by design | by design: `/dev/urandom`, checked as a character device, and as the same device as the first time it was opened (device numbers are not compared with fixed values, they differ by system); no seeding gate (these systems block until seeded, or seed at boot) | **Not tested.** Type-checked and linted for `aarch64-apple-darwin`. |
| Windows | works by design | works by design (stderr, stdout, any `Write`) | **Not supported: every call returns `Err` with code `xbase.random.unsupported`.** It fails closed; nothing weaker is used. IDs can be built from caller-supplied bytes. | **Not tested.** Type-checked and linted for `x86_64-pc-windows-msvc`. |
| wasm32 (`unknown-unknown`, WASI), other non-Unix | pure code works by design | `SystemTime::now` may be unavailable or panic inside std on `wasm32-unknown-unknown`; there a record carries 1970-01-01 as its time and the clock is not read; generators with `next_from_parts` avoid the clock too | not supported: `Err(xbase.random.unsupported)` | **Not tested, not a target of this release.** Type-checked and linted for `wasm32-unknown-unknown` only. |

- "Works by design" means the code has no platform-specific part there and compiles for the target; no test run stands behind it.
- The one known place where std itself may panic outside xbase's control is `SystemTime::now()` on targets without a clock (`wasm32-unknown-unknown`). The no-panic promise is made for Linux, macOS and Windows.
- On Linux, the flag that opens a device without waiting (`O_NONBLOCK`) has a value per architecture. Only x86-64 was run. The values for MIPS and SPARC were written from memory of the kernel headers and were not run or compared; for the other listed architectures the common value of the kernel's generic header is used.
- Safe Rust with the standard library alone has no way to reach the random source of Windows. Support there waits for `std::random` to become stable.

## Layers

xbase is part of a family of owned libraries, with [xtime](https://github.com/ariadng/xtime). Every library in the family sits on a layer. A library may depend only on layers below it, never on its own layer or a higher one.

| Layer | Libraries | May use |
|---|---|---|
| 0 | `xbase`, `xtime` | The standard library only |
| 1 | `xdata`, `xtext`, `xnum` | Layer 0 |
| 2 | `xwire`, `xterminal` | Layers 0 and 1 |
| 3 | `xartificial` | Layers 0 to 2 |

- Test-only dependencies follow the same rule.
- If two libraries on one layer need the same thing, it moves to a lower layer.

**xbase is on layer 0. It has no dependencies, and must never get one.** That includes xtime, which shares the layer. A time-based ID only needs the current time in milliseconds, and the standard library gives that.

## Checks

```sh
bash tools/check.sh             # build, tests, docs, clippy, fmt, Rust 1.85.0, three other targets, rule checks
bash tools/check.sh --release   # the same, plus: no stubs, every catalogue item named in a test, the self-test
```

`tools/check-selftest.sh` applies each known way around a rule to a copy of the sources and requires the script to refuse it. What the script enforces is listed in [`docs/security.md`](docs/security.md), section 6. The edge-case catalogue is section 7 of [`docs/plan/proposal.md`](docs/plan/proposal.md), with the items added later in [`docs/plan/catalogue-additions.md`](docs/plan/catalogue-additions.md). How the library was reviewed, and what was not verified, is in [`docs/review/README.md`](docs/review/README.md).

## Licence

Mozilla Public License 2.0 (`MPL-2.0`). See [`LICENSE`](LICENSE). You can use xbase in any program, open or closed; if you change xbase's own files and distribute the result, you publish those files under the same licence. xbase bundles no data and no code of others.
