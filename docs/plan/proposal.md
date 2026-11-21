# xbase — architecture and implementation proposal

Status: proposal for the orchestrator. Target: `xbase` 2026.11.0 (CalVer `YEAR.MONTH.PATCH`; if the release slips into December it is `2026.12.0`).
xbase is layer 0 of the library family: errors, logging, OS random numbers, UUID and ULID, and base64, hex and base32. Standard library only.

Facts checked on the build machine while writing this (they shape several decisions):

| Fact | Value | How it was checked |
|---|---|---|
| Toolchain | rustc and cargo 1.97.0; clippy 0.1.97; rustfmt 1.9.0 | `rustc --version` |
| MSRV toolchain | `1.85.0` could be installed with rustup (rustc only, no clippy component) | `rustup toolchain install 1.85.0`; the probe below compiled and ran on it |
| `/dev/urandom`, `/dev/random` | character devices, `rdev` `0x109` (major 1, minor 9) and `0x108` (1, 8); kernel 6.18 | `File::open` + `metadata()` + `FileTypeExt::is_char_device()` + `MetadataExt::rdev()`, all safe std |
| A regular file | `is_char_device()` is false, `rdev` is 0 | same probe on `/etc/hostname` |
| Reading through a shared handle | `Read` is implemented for `&File`, so an `Arc<File>` can be read from many threads with no lock | probe |
| One `read` of 64 MiB from `/dev/urandom` | returned all 64 MiB here; the code must still loop, because the kernel may return less | probe |
| Cost on this machine | read 16 bytes: about 300 ns. `fstat`: about 220 ns. open + read + close: about 1 050 ns | probe, 100 000 rounds each |
| 1 byte from `/dev/random` | returns at once on a booted system (2 µs) | probe |
| `std::random` | **unstable** (feature `random`, issue 130703) on 1.97; not usable | compile error E0658 |
| `unsafe extern` block with `safe fn` | **rejected** by `#![forbid(unsafe_code)]` ("usage of an `unsafe extern` block") | compile error |
| `SystemTime` before 1970 | `duration_since(UNIX_EPOCH)` gives `Err`, and `err.duration()` is the distance | probe |
| `Vec::try_reserve_exact` | gives `Err` for sizes above `isize::MAX` and for 64 TiB; no panic, no abort | probe |
| `Box`-based error type | `size_of::<Error>()` = 8, `Result<(), Error>` = 8, `Result<u64, Error>` = 16 | probe |
| `f64` text | `{:?}` gives `1e300`, `0.1`, `1e16`, `-0.0`, `NaN`, `inf`; `{}` gives 301 digits for `1e300` | probe |
| Wiping a `String` | `mem::take(s).into_bytes()` keeps the same buffer; `clear()` + `resize(capacity, 0)` does not move it | probe (pointer compared) |
| Cross-target type check | `cargo check --target x86_64-pc-windows-msvc`, `aarch64-apple-darwin`, `wasm32-unknown-unknown` all work with no linker | probe crate with `cfg(unix)` code |
| Test vectors | RFC 4648 §10, RFC 9562 appendix A and B values, ULID examples: checked with Python's `base64` and `uuid` modules and a 20-line Crockford script | see section 8 |

Not checked (no machine, no network spec access): behaviour on macOS, Windows, BSD, and Linux kernels older than 5.6. These are marked in the text.

## Contents

- 0. Decisions at a glance
- 1. Scope
- 2. Module layout and layering
- 3. Public API sketch
- 4. Error design
- 5. Decisions for the hard problems
- 6. Threat list
- 7. Edge-case catalogue
- 8. Test plan and check script
- 9. Platform statement
- 10. Work packages
- 11. Definition of done
- 12. Open questions

---

## 0. Decisions at a glance

| Topic | Decision |
|---|---|
| Dependencies | None. No crates, no dev-dependencies, no build script, no proc macros, no cargo features. `Cargo.lock` lists one package. |
| Unsafe, panics | `#![forbid(unsafe_code)]`. No public function panics. The same clippy `deny` block as xtime. |
| Error type | One struct, `xbase::Error`, one pointer wide. It holds a kind, a stable text code, a message, context frames, small typed attributes and an optional cause. All family libraries return this one type. |
| Error text | Errors made by xbase never repeat the input. `Display` escapes control and direction-changing characters. |
| OS random | Unix: read `/dev/urandom` through a kept-open handle that is checked to be the right character device **on every call**. Linux: one byte is read from `/dev/random` once per process first, so the kernel pool is known to be seeded. No buffer of random bytes is kept between calls. |
| Windows random | **Not supported in this release: returns `Err`.** No std-only route is safe. IDs can still be built from bytes the caller supplies. |
| Ranges | Bit-mask rejection sampling. No modulo, no multiply tricks, no userspace generator. |
| UUID | v4 and v7 are generated. Any UUID can be parsed and inspected (versions 1 to 8, variant, time, node). v3 and v5 are not generated (they need MD5 and SHA-1, which are out of scope). |
| UUID v7 order | RFC 9562 method 1: a 12-bit counter in `rand_a`, seeded with 11 random bits each new millisecond; 62 fresh random bits in every ID. One process-wide generator, so IDs from all threads strictly increase. Clock going back: keep the last time. Counter full: move the time one millisecond ahead. |
| ULID | `Ulid::new()` uses 80 fresh random bits. `Ulid::monotonic()` follows the spec: same millisecond adds 1; overflow of the 80 bits is an error. |
| Encodings | Strict and canonical by default: exact alphabet, exact padding, zero trailing bits, no white space. Lenient behaviour only through named options. One implementation per encoding, written without table lookups or branches on data, so it is also the one to use for secrets. |
| Encode result | `Result<String>`. Encoding can fail only on size overflow or failed allocation, but the "no panic" rule leaves no other honest choice. `hex::display` gives a `Display` adapter with no `Result`. |
| Constant time | `ct::eq` is in scope. The promise is "written to be constant time, tested for correctness, **not** proven on machine code". |
| Secrets | `Secret<T>` is in scope: `Debug` prints `[redacted]`, there is no `Display`, logging prints `[redacted]`, and `Drop` overwrites the buffer as well as safe Rust can. |
| Logging | Off until the program turns it on. Global logger behind `RwLock` plus one atomic for the level; per-thread scoped logger for tests. Text lines and JSON lines. Every string is escaped. Sinks cannot make a log call panic, block on itself, or return an error to the caller. |
| Time | `std::time::SystemTime` only. RFC 3339 UTC text is made by a small civil-date function inside xbase. |
| Environment, files, network | xbase reads **no** environment variable, opens **no** file except `/dev/urandom` and `/dev/random`, and never touches the network or starts a process. The check script enforces each. |
| Platforms | Linux: tested. macOS and other Unix: designed for, type-checked, not tested. Windows: everything except OS random works by design; type-checked, not tested. |
| Work split | Foundation (serial), then eight packages in three waves with disjoint files (section 10). |

---

## 1. Scope

### 1.1 In scope

| Area | What |
|---|---|
| Errors | `Error`, `ErrorKind`, `Result`, the `Context` trait for `Result`, `Attr`, `Report`, `echo`, code rules, conversions from std errors. |
| Logging | `Level`, `LevelFilter`, `Record`, `Field`, `Value`, `ToValue`, the `Sink` trait, `Logger`, the global and the scoped logger, six macros, `TextSink`, `JsonSink`, `MemorySink`, key-based redaction, counters for dropped records. |
| Random | `fill`, `bytes`, `array`, `u8` to `u128`, `bool`, `f64`, `below`, `between`, `between_i64`, `shuffle`, `choose`, `token`, `token_hex`, `ready`. |
| IDs | `Uuid` (v4, v7, v8 from caller bytes; parse and inspect all), `UuidV7Generator`, `Ulid`, `UlidGenerator`. |
| Encodings | `hex`, `base64` (standard and URL-safe, padded and unpadded), `base32` (RFC 4648, base32hex, Crockford), each with `encode`, `decode`, `encode_into`, `decode_into` and length functions. |
| Secrets | `Secret<T>`, `Wipe`, `ct::eq`. |

### 1.2 Out of scope, with reasons

| Left out | Reason |
|---|---|
| A userspace random generator (ChaCha, xoshiro), seeding, reproducible streams | A second source of random numbers is a second thing to get wrong (fork, clone, state leaks). The OS is the only source. Tests that need fixed bytes pass them in. |
| A hook to replace the random source for the whole process | Any dependency could install a weak source. IDs take caller bytes instead (`v4_from_bytes`, `v7_from_parts`, `Ulid::from_parts`). |
| Random on Windows | Needs FFI, which needs `unsafe`. See 5.1. |
| UUID v1, v3, v5, v6 generation | v3 and v5 need MD5 and SHA-1; hashes belong in a later library. v1 and v6 need a MAC address or node ID and are replaced by v7. They are parsed and inspected. |
| Microsoft mixed-endian GUID bytes | Not in RFC 9562 wire format; add if `xwire` needs it. |
| Hash functions, HMAC, key derivation, encryption | Not foundation work. `ct::eq` is the only crypto-adjacent piece, because comparing tokens is always needed next to random tokens and is easy to get wrong. |
| Streaming encoders and decoders (`Read`/`Write` adapters) | More state and more edge cases for little gain in this release. `encode_into` and `decode_into` let a caller work in chunks on 3-byte, 5-byte or 4-character, 8-character borders. |
| Base64 MIME line wrapping on output, base32 Crockford check symbols and hyphens, base58, base85, z-base-32 | Not asked for. White space can be skipped on input by option, which covers PEM-like input. |
| Log colours, terminal detection | That is `xterminal`'s work. A sink never writes an escape sequence. |
| Log files, rotation, network sinks, async sinks | xbase opens no files. `TextSink::new` and `JsonSink::new` take any `Write`, so a program passes its own file. |
| Fields bound to a logger (`logger.with(...)`), spans, file and line in records | Needs owned values and more API. Listed as open question 12.6. |
| Backtraces and source locations in errors | `Backtrace::capture` reads environment variables and can leak paths. Listed as open question 12.5. |
| Reading any environment variable (`NO_COLOR`, `LOG_LEVEL`, `RUST_LOG`) | Hidden inputs are a security and test problem. The program decides and calls `log::set_level`. |
| Error macros (`bail!`, `ensure!`) | `return Err(Error::new(..))` is clear enough; fewer macros to keep stable. |
| serde or any trait from outside std | No dependencies. |

---

## 2. Module layout and layering

### 2.1 Files

```
src/
  lib.rs                 crate docs, attributes, module list, re-exports
  limits.rs              every cap, as pub(crate) constants (public ones re-exported where documented)
  error/
    mod.rs               Error, Result, constructors, accessors, Display, Debug, std::error::Error
    kind.rs              ErrorKind
    attr.rs              Attr
    context.rs           Context trait for Result
    convert.rs           From<std error types>
    report.rs            Report, Chain
    code.rs              is_valid_code, the code table of xbase
  util/
    mod.rs               stub(), small integer helpers
    escape.rs            the one "is this character unsafe to print" rule and the text and JSON escapers
    civil.rs             days to year-month-day, RFC 3339 writer
    clock.rs             the only reader of SystemTime
    alphabet.rs          Crockford and hex tables, branch-free value mapping helpers
    alloc.rs             try_reserve helpers that return Error
  ct.rs                  ct::eq
  secret.rs              Secret<T>, Wipe
  padding.rs             the Padding enum (private module; re-exported by base64 and base32)
  hex.rs
  base64.rs
  base32.rs
  random/
    mod.rs               public functions
    os.rs                picks the platform file
    os_unix.rs           the only user of std::fs
    os_unsupported.rs    returns Err
    uniform.rs           Draws (stack buffer for one call), below, between
    seq.rs               shuffle, choose
    token.rs             token, token_hex
  uuid/
    mod.rs               Uuid, constants, conversions, traits
    parse.rs             strict and lenient parsing
    fmt.rs               Display, Debug, simple and URN text
    inspect.rs           Version, Variant, time, node, clock sequence
    v7.rs                UuidV7Generator and the process-wide state
  ulid/
    mod.rs               Ulid, constants, conversions, traits
    codec.rs             26-character encode and decode
    monotonic.rs         UlidGenerator and the process-wide state
  log/
    mod.rs               module docs, re-exports
    level.rs             Level, LevelFilter
    value.rs             Value, ToValue, Field, display(), debug()
    record.rs            Record
    logger.rs            Logger, Sink trait
    global.rs            global logger, level atomic, counters, flush, FlushGuard
    scope.rs             per-thread scoped logger
    guard.rs             re-entrancy flag and the one catch_unwind
    macros.rs            log!, trace!, debug!, info!, warn!, error!
    line.rs              capped line buffer, key cleaning, duplicate-key rule
    redact.rs            key-based redaction
    text.rs              TextSink
    json.rs              JsonSink
    memory.rs            MemorySink
tests/                   one or more files per area (section 10)
tools/
  check.sh               rule checks (section 8.6)
  check-selftest.sh      proves check.sh catches each known way around it
  clippy-allow.txt       reviewed list of lint allowances
docs/
  plan/proposal.md       this file
  plan/PLAN.md           the orchestrator's plan (written from this)
  security.md            threat list and promises, for users
```

### 2.2 Layers

A module may use only modules on a **strictly lower** layer. Files inside one module directory may use each other.

| Layer | Modules | May use |
|---|---|---|
| 0 | `error`, `limits`, `util` | std only (`error` and `util` use `limits`; `util` uses `error`; `error` uses `util::escape` — these three form the base and may use each other) |
| 1 | `ct`, `secret`, `padding` | 0 |
| 2 | `hex`, `base64`, `base32` | 0, 1 |
| 3 | `random`, `log` | 0, 1, 2 |
| 4 | `uuid`, `ulid` | 0 to 3, **except `log`** |

Extra rules:

- No module but `log` itself names `crate::log`. xbase never logs. (This removes log re-entrancy from inside xbase and removes any chance that xbase logs a secret.)
- `log` does not use `random`.
- `std::fs` appears only in `src/random/os_unix.rs`. `SystemTime` appears only in `src/util/clock.rs` and `src/log/` (records carry a time; the sinks take a clock function). `catch_unwind` appears only in `src/log/guard.rs`. `black_box` appears only in `src/ct.rs` and `src/secret.rs`. `stderr` and `stdout` appear only in `src/log/text.rs` and `src/log/json.rs`.
- `std::env`, `std::process`, `std::net`, `std::thread::sleep`, `println`, `eprintln`, `dbg` appear nowhere in library code.

### 2.3 What the check script enforces

`tools/check.sh` reads every `crate::<module>` in library code, maps the file and the target to a layer with a `layer_of` table (as xtime does), and **fails** on any reference that is not strictly downward (the three layer-0 modules are exempt among themselves). In xtime this check only reports; here it is a hard failure, because this design needs no upward reference. The word rules of the list above are `check_absent` lines with a path exemption each.

---

## 3. Public API sketch

Naming follows xtime: `snake_case`, `from_*` to build, `to_*` to convert, `parse` for text in, `Result<T, Error>` for everything that can fail, types re-exported at the crate root, a `kind()` on the error. Every public item gets a doc comment with a tested example.

Crate root:

```rust
pub use error::{Attr, Context, Error, ErrorKind, Report, Result};
pub use secret::{Secret, Wipe};
pub use uuid::Uuid;
pub use ulid::Ulid;
pub mod error;   // echo, is_valid_code, codes
pub mod ct;
pub mod hex;
pub mod base64;
pub mod base32;
pub mod random;
pub mod uuid;    // Version, Variant, UuidV7Generator
pub mod ulid;    // UlidGenerator
pub mod log;
pub const VERSION: &str;   // the package version, as xtime has
// macros at the root: log!, trace!, debug!, info!, warn!, error!
```

### 3.1 `error` (full design in section 4)

```rust
pub type Result<T, E = Error> = core::result::Result<T, E>;

#[derive(Clone)]
pub struct Error(/* Box<Inner> */);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    InvalidInput, InvalidArgument, OutOfRange, LimitExceeded, NotFound, AlreadyExists,
    PermissionDenied, Unsupported, Unavailable, Timeout, Io, Exhausted, OutOfMemory,
    Cancelled, Internal, Other,
}
impl ErrorKind { pub const fn as_str(self) -> &'static str; }   // "invalid_input", ...
impl fmt::Display for ErrorKind                                // same text

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Attr { U64(u64), I64(i64), Bool(bool), Str(Cow<'static, str>) }
// From<u8|u16|u32|u64|usize>, From<i8..i64|isize>, From<bool>, From<&'static str>, From<String>

impl Error {
    pub fn new(kind: ErrorKind, code: &'static str, message: impl Into<Cow<'static, str>>) -> Error;
    // one short constructor per common kind:
    pub fn invalid_input(code: &'static str, message: impl Into<Cow<'static, str>>) -> Error;
    pub fn invalid_argument(code: &'static str, message: impl Into<Cow<'static, str>>) -> Error;
    pub fn out_of_range(code: &'static str, message: impl Into<Cow<'static, str>>) -> Error;
    pub fn unsupported(code: &'static str, message: impl Into<Cow<'static, str>>) -> Error;
    pub fn internal(code: &'static str, message: impl Into<Cow<'static, str>>) -> Error;

    pub fn kind(&self) -> ErrorKind;
    pub fn code(&self) -> &'static str;
    pub fn message(&self) -> &str;
    pub fn is(&self, kind: ErrorKind) -> bool;
    pub fn has_code(&self, code: &str) -> bool;

    #[must_use] pub fn context(self, context: impl Into<Cow<'static, str>>) -> Error;
    #[must_use] pub fn with_source(self, source: impl std::error::Error + Send + Sync + 'static) -> Error;
    #[must_use] pub fn with_attr(self, key: &'static str, value: impl Into<Attr>) -> Error;

    pub fn contexts(&self) -> impl Iterator<Item = &str>;      // outermost first
    pub fn attr(&self, key: &str) -> Option<&Attr>;
    pub fn attrs(&self) -> impl Iterator<Item = (&'static str, &Attr)>;
    pub fn position(&self) -> Option<u64>;                     // attr "position" when it is a U64
    pub fn chain(&self) -> Chain<'_>;                          // this error, then each cause; at most 32 steps
    pub fn root_cause(&self) -> &(dyn std::error::Error + 'static);
    pub fn find_source<T: std::error::Error + 'static>(&self) -> Option<&T>;
    pub fn report(&self) -> Report<'_>;                        // Display: many lines, with causes
}
impl fmt::Display for Error          // one line: "ctx2: ctx1: message"
impl fmt::Debug for Error            // the report (what `fn main() -> Result<()>` prints)
impl std::error::Error for Error     // source()
impl From<std::io::Error | std::fmt::Error | std::str::Utf8Error | std::string::FromUtf8Error
        | std::num::ParseIntError | std::num::ParseFloatError | std::num::TryFromIntError
        | std::time::SystemTimeError | std::char::ParseCharError | std::net::AddrParseError
        | std::collections::TryReserveError> for Error

pub trait Context<T> {                                  // implemented for Result<T, E: Into<Error>>
    fn context(self, context: impl Into<Cow<'static, str>>) -> Result<T>;
    fn with_context<C: Into<Cow<'static, str>>>(self, f: impl FnOnce() -> C) -> Result<T>;
}

pub fn echo(input: &str) -> String;        // at most 120 characters, escaped; for input that is NOT secret
pub fn is_valid_code(code: &str) -> bool;  // for the unit tests of downstream libraries
```

Usage:

```rust
use xbase::{Context, Error, ErrorKind, Result};

fn load(path: &str) -> Result<Vec<u8>> {
    let text = std::fs::read_to_string(path).context("reading the key file")?;   // io::Error -> Error
    xbase::base64::decode(text.trim_end()).context("decoding the key")
}

match load("/etc/app/key") {
    Err(e) if e.is(ErrorKind::NotFound) => { /* first run */ }
    Err(e) if e.has_code("xbase.base64.invalid_char") => eprintln!("bad key at byte {:?}", e.position()),
    Err(e) => return Err(e),
    Ok(key) => { /* ... */ }
}

// A downstream library makes its own errors with its own codes. No macro, no new type.
const DEPTH: &str = "xdata.json.depth";
fn too_deep(depth: usize) -> Error {
    Error::new(ErrorKind::LimitExceeded, DEPTH, "the JSON value is nested too deep").with_attr("depth", depth)
}
```

### 3.2 `ct` and `secret`

```rust
pub mod ct {
    /// True when both slices have the same length and the same bytes.
    /// The time depends on the lengths only, as far as safe Rust can make it so.
    pub fn eq(a: &[u8], b: &[u8]) -> bool;
}

pub trait Wipe { fn wipe(&mut self); }
// impl Wipe for Vec<u8>, String, Box<[u8]>, [u8; N], u8, u16, u32, u64, u128

pub struct Secret<T: Wipe>(/* T */);
impl<T: Wipe> Secret<T> {
    pub fn new(value: T) -> Secret<T>;
    pub fn expose(&self) -> &T;
    pub fn expose_mut(&mut self) -> &mut T;
}
impl<T: Wipe + AsRef<[u8]>> Secret<T> { pub fn eq_ct(&self, other: &Secret<T>) -> bool; }
impl<T: Wipe> From<T> for Secret<T>
impl<T: Wipe + Clone> Clone for Secret<T>
impl<T: Wipe> fmt::Debug for Secret<T>      // always exactly `Secret([redacted])`
impl<T: Wipe> Drop for Secret<T>            // calls wipe()
// Deliberately NOT implemented: Display, PartialEq, Eq, Hash, PartialOrd, Default, Deref.
```

```rust
use xbase::{ct, Secret};
let key = Secret::new(xbase::random::bytes(32)?);
assert_eq!(format!("{key:?}"), "Secret([redacted])");
if !ct::eq(key.expose(), &presented) { /* reject */ }
```

### 3.3 `hex`, `base64`, `base32`

All three have the same shape: a small `Copy` settings type with `const` presets and `const` option methods, plus module-level shortcuts for the most common preset.

```rust
pub mod hex {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Hex { /* private */ }
    pub const LOWER: Hex;      // writes a-f; reads a-f only
    pub const UPPER: Hex;      // writes A-F; reads A-F only
    pub const ANY_CASE: Hex;   // writes a-f; reads both, mixed too
    impl Hex {
        pub fn encode(&self, data: impl AsRef<[u8]>) -> Result<String>;
        pub fn encode_into<'a>(&self, data: &[u8], out: &'a mut [u8]) -> Result<&'a str>;
        pub fn decode(&self, text: impl AsRef<[u8]>) -> Result<Vec<u8>>;
        pub fn decode_into<'a>(&self, text: &[u8], out: &'a mut [u8]) -> Result<&'a [u8]>;
    }
    pub fn encode(data: impl AsRef<[u8]>) -> Result<String>;        // LOWER
    pub fn encode_upper(data: impl AsRef<[u8]>) -> Result<String>;  // UPPER
    pub fn decode(text: impl AsRef<[u8]>) -> Result<Vec<u8>>;       // ANY_CASE
    pub fn encoded_len(data_len: usize) -> Result<usize>;           // Err on overflow
    pub fn decoded_len(text_len: usize) -> Result<usize>;           // Err on odd length
    pub fn display(data: &[u8]) -> Display<'_>;                     // impl fmt::Display, lower case, no allocation
}

pub mod base64 {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Base64 { /* private */ }
    pub use crate::padding::Padding;
    // #[derive(Debug, Clone, Copy, PartialEq, Eq)] #[non_exhaustive]
    // pub enum Padding { Required, Forbidden, Optional }
    pub const STANDARD: Base64;          // A-Z a-z 0-9 + /   padding written and required
    pub const STANDARD_NO_PAD: Base64;   //                   padding not written and forbidden
    pub const URL_SAFE: Base64;          // A-Z a-z 0-9 - _   padding written and required
    pub const URL_SAFE_NO_PAD: Base64;   //                   padding not written and forbidden
    impl Base64 {
        #[must_use] pub const fn decode_padding(self, padding: Padding) -> Base64;
        #[must_use] pub const fn ignore_whitespace(self, yes: bool) -> Base64;  // space, tab, CR, LF on decode
        pub fn encode(&self, data: impl AsRef<[u8]>) -> Result<String>;
        pub fn encode_into<'a>(&self, data: &[u8], out: &'a mut [u8]) -> Result<&'a str>;
        pub fn encoded_len(&self, data_len: usize) -> Result<usize>;
        pub fn decode(&self, text: impl AsRef<[u8]>) -> Result<Vec<u8>>;
        pub fn decode_into<'a>(&self, text: &[u8], out: &'a mut [u8]) -> Result<&'a [u8]>;
        pub fn decoded_len_max(&self, text_len: usize) -> usize;   // enough room for any valid text of that length
    }
    pub fn encode(data: impl AsRef<[u8]>) -> Result<String>;   // STANDARD
    pub fn decode(text: impl AsRef<[u8]>) -> Result<Vec<u8>>;  // STANDARD
}

pub mod base32 {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Base32 { /* private */ }
    pub use crate::padding::Padding;     // the same type as base64::Padding
    pub const STANDARD: Base32;          // A-Z 2-7, padded, upper case only
    pub const STANDARD_NO_PAD: Base32;
    pub const HEX: Base32;               // 0-9 A-V ("base32hex"), padded, upper case only
    pub const HEX_NO_PAD: Base32;
    pub const CROCKFORD: Base32;         // 0-9 A-Z without I L O U; no padding; reads both cases, I and L as 1, O as 0
    pub const CROCKFORD_STRICT: Base32;  // reads the 32 upper-case symbols only
    impl Base32 {
        #[must_use] pub const fn decode_padding(self, padding: Padding) -> Base32;
        #[must_use] pub const fn ignore_case(self, yes: bool) -> Base32;
        #[must_use] pub const fn ignore_whitespace(self, yes: bool) -> Base32;
        // encode, encode_into, encoded_len, decode, decode_into, decoded_len_max: as Base64
    }
    pub fn encode(data: impl AsRef<[u8]>) -> Result<String>;   // STANDARD
    pub fn decode(text: impl AsRef<[u8]>) -> Result<Vec<u8>>;  // STANDARD
}
```

```rust
use xbase::{base32, base64, hex};
assert_eq!(base64::encode("foobar")?, "Zm9vYmFy");
assert_eq!(base64::URL_SAFE_NO_PAD.encode([0xfb, 0xff, 0xfe])?, "-__-");
assert_eq!(hex::decode("DEADbeef")?, [0xde, 0xad, 0xbe, 0xef]);
assert!(hex::LOWER.decode("DEADbeef").is_err());                     // canonical form only
assert!(base64::decode("Zh==").is_err());                            // non-zero trailing bits
let pem_body = base64::STANDARD.ignore_whitespace(true).decode("Zm9v\nYmFy\n")?;
let mut buf = [0u8; 16];
let text: &str = base32::CROCKFORD.encode_into(b"foobar", &mut buf)?; // "CSQPYRK1E8"
```

Rules that hold for all three:

- `encode` output is ASCII. `decode` of `encode(x)` is `x` for every `x` and every preset.
- With no lenient option set, `decode` accepts exactly one text for each byte string (canonical), except `hex::ANY_CASE` and `base32::CROCKFORD`, whose names and docs say they read more than one spelling.
- `decode_into` and `encode_into` return the written part of `out`. On any error the whole of `out` is set to zero, so no half-decoded secret stays in a caller's buffer.
- Errors carry the code, and for a bad character its byte position as the attribute `position`. They never carry the character or any other input.
- Order of checks, so tests are exact: (1) length rules that need no scan, (2) the first bad character, lowest position first, (3) padding, (4) trailing bits.

### 3.4 `random`

```rust
pub mod random {
    pub fn ready() -> Result<()>;                         // open and check the source now (call before a sandbox or chroot)
    pub fn fill(buf: &mut [u8]) -> Result<()>;
    pub fn bytes(len: usize) -> Result<Vec<u8>>;
    pub fn array<const N: usize>() -> Result<[u8; N]>;
    pub fn u8() -> Result<u8>;   pub fn u16() -> Result<u16>;  pub fn u32() -> Result<u32>;
    pub fn u64() -> Result<u64>; pub fn u128() -> Result<u128>;
    pub fn bool() -> Result<bool>;
    pub fn f64() -> Result<f64>;                          // uniform in [0, 1), 53 random bits
    pub fn below(end: u64) -> Result<u64>;                // uniform in [0, end); end == 0 is an error
    pub fn between(low: u64, high: u64) -> Result<u64>;   // uniform in [low, high], both ends included
    pub fn between_i64(low: i64, high: i64) -> Result<i64>;
    pub fn shuffle<T>(items: &mut [T]) -> Result<()>;     // Fisher-Yates
    pub fn choose<T>(items: &[T]) -> Result<Option<&T>>;  // None for an empty slice
    pub fn token(bytes: usize) -> Result<String>;         // that many random bytes as URL-safe base64, no padding
    pub fn token_hex(bytes: usize) -> Result<String>;     // lower-case hex
}
```

```rust
use xbase::random;
random::ready()?;                         // at start-up: fail early if the OS source is missing
let session = random::token(32)?;         // 43 characters, 256 bits
let dice = random::between(1, 6)?;
let mut deck: Vec<u8> = (0..52).collect();
random::shuffle(&mut deck)?;
```

### 3.5 `uuid`

```rust
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Uuid(/* [u8; 16] */);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Version { V1 = 1, V2 = 2, V3 = 3, V4 = 4, V5 = 5, V6 = 6, V7 = 7, V8 = 8 }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Variant { Ncs, Rfc, Microsoft, Future }

impl Uuid {
    pub const NIL: Uuid;                                   // all zero
    pub const MAX: Uuid;                                   // all one

    pub fn v4() -> Result<Uuid>;
    pub fn v7() -> Result<Uuid>;                           // strictly increasing inside this process
    pub const fn v4_from_bytes(random: [u8; 16]) -> Uuid;  // sets version and variant bits
    pub fn v7_from_parts(unix_millis: u64, random: [u8; 10]) -> Result<Uuid>;  // Err above 2^48 - 1
    pub const fn v8_from_bytes(custom: [u8; 16]) -> Uuid;  // sets version and variant bits

    pub const fn from_bytes(bytes: [u8; 16]) -> Uuid;      // as is, any version
    pub fn from_slice(bytes: &[u8]) -> Result<Uuid>;       // length must be 16
    pub const fn from_u128(value: u128) -> Uuid;           // big-endian
    pub const fn as_bytes(&self) -> &[u8; 16];
    pub const fn to_bytes(self) -> [u8; 16];
    pub const fn to_u128(self) -> u128;

    pub fn parse(text: &str) -> Result<Uuid>;              // 8-4-4-4-12 only, either case
    pub fn parse_lenient(text: &str) -> Result<Uuid>;      // also 32 hex digits, "urn:uuid:" form, "{...}" form
    pub fn parse_bytes(text: &[u8]) -> Result<Uuid>;       // as parse, for text that is not known to be UTF-8

    pub fn version(&self) -> Option<Version>;              // None unless variant is Rfc and the nibble is 1..=8
    pub const fn version_number(&self) -> u8;              // the raw nibble, 0..=15
    pub const fn variant(&self) -> Variant;
    pub fn is_nil(&self) -> bool;
    pub fn is_max(&self) -> bool;
    pub fn unix_millis(&self) -> Option<i64>;              // v7; and v1, v6 (rounded down; can be negative)
    pub fn gregorian_ticks(&self) -> Option<u64>;          // v1, v6: 100 ns steps since 1582-10-15
    pub fn clock_sequence(&self) -> Option<u16>;           // v1, v6: 14 bits
    pub fn node(&self) -> Option<[u8; 6]>;                 // v1, v6

    pub fn to_simple(&self) -> String;                     // 32 lower-case hex digits
    pub fn to_urn(&self) -> String;                        // "urn:uuid:..."
    pub fn to_upper(&self) -> String;                      // 8-4-4-4-12, upper case
    pub fn encode_into<'a>(&self, out: &'a mut [u8; 36]) -> &'a str;
}
impl fmt::Display for Uuid      // 8-4-4-4-12, lower case (RFC 9562 output form)
impl fmt::Debug for Uuid        // Uuid(0190...-...)
impl FromStr for Uuid           // parse
impl From<[u8; 16]> for Uuid; impl From<Uuid> for [u8; 16]; impl From<u128> for Uuid; impl From<Uuid> for u128
impl TryFrom<&[u8]> for Uuid; impl TryFrom<&str> for Uuid; impl AsRef<[u8]> for Uuid; impl Default for Uuid /* NIL */

pub struct UuidV7Generator { /* last time, counter */ }
impl UuidV7Generator {
    pub const fn new() -> UuidV7Generator;
    pub fn next(&mut self) -> Result<Uuid>;                                    // clock and OS random
    pub fn next_from_parts(&mut self, unix_millis: u64, random: [u8; 10]) -> Result<Uuid>;  // caller's clock and bytes
}
```

```rust
use xbase::{uuid::Version, Uuid};
let id = Uuid::v7()?;
let next = Uuid::v7()?;
assert!(next > id);                                   // also as text: the hex forms sort the same way
let parsed: Uuid = "017f22e2-79b0-7cc3-98c4-dc0c0c07398f".parse()?;
assert_eq!(parsed.version(), Some(Version::V7));
assert_eq!(parsed.unix_millis(), Some(1_645_557_742_000));
```

### 3.6 `ulid`

```rust
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ulid(/* u128 */);

impl Ulid {
    pub const MIN: Ulid;                                   // 00000000000000000000000000
    pub const MAX: Ulid;                                   // 7ZZZZZZZZZZZZZZZZZZZZZZZZZ
    pub const MAX_UNIX_MILLIS: u64;                        // 2^48 - 1

    pub fn new() -> Result<Ulid>;                          // now, and 80 fresh random bits
    pub fn monotonic() -> Result<Ulid>;                    // strictly increasing inside this process
    pub fn from_parts(unix_millis: u64, random: u128) -> Result<Ulid>;  // Err if millis >= 2^48 or random >= 2^80
    pub const fn from_u128(value: u128) -> Ulid;
    pub const fn from_bytes(bytes: [u8; 16]) -> Ulid;      // big-endian
    pub const fn to_u128(self) -> u128;
    pub const fn to_bytes(self) -> [u8; 16];
    pub const fn unix_millis(self) -> u64;
    pub const fn random(self) -> u128;                     // the low 80 bits

    pub fn parse(text: &str) -> Result<Ulid>;              // 26 characters, either case; I L O U are errors
    pub fn parse_lenient(text: &str) -> Result<Ulid>;      // Crockford: also I, i, L, l as 1 and O, o as 0
    pub fn parse_bytes(text: &[u8]) -> Result<Ulid>;
    pub fn encode_into<'a>(&self, out: &'a mut [u8; 26]) -> &'a str;
}
impl fmt::Display for Ulid      // 26 upper-case characters
impl fmt::Debug for Ulid        // Ulid(01ARZ3NDEKTSV4RRFFQ69G5FAV)
impl FromStr for Ulid           // parse
impl From<Ulid> for Uuid; impl From<Uuid> for Ulid     // the same 128 bits
impl From<u128> for Ulid; impl From<Ulid> for u128; impl From<[u8; 16]> for Ulid; impl From<Ulid> for [u8; 16]
impl TryFrom<&str> for Ulid; impl Default for Ulid /* MIN */

pub struct UlidGenerator { /* last time, last random */ }
impl UlidGenerator {
    pub const fn new() -> UlidGenerator;
    pub fn next(&mut self) -> Result<Ulid>;
    pub fn next_from_parts(&mut self, unix_millis: u64, random: u128) -> Result<Ulid>;
}
```

### 3.7 `log`

```rust
pub mod log {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub enum Level { Trace = 1, Debug = 2, Info = 3, Warn = 4, Error = 5 }
    impl Level { pub const fn as_str(self) -> &'static str; }       // "TRACE" ... "ERROR"
    impl FromStr for Level; impl fmt::Display for Level             // parse ignores ASCII case

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub enum LevelFilter { Trace = 1, Debug = 2, Info = 3, Warn = 4, Error = 5, Off = 6 }
    impl From<Level> for LevelFilter; impl FromStr for LevelFilter  // also "off"

    #[non_exhaustive]
    pub enum Value<'a> {
        Null, Bool(bool), I64(i64), U64(u64), F64(f64), Str(&'a str), Bytes(&'a [u8]),
        Display(&'a dyn fmt::Display), Debug(&'a dyn fmt::Debug),
        Error(&'a (dyn std::error::Error + 'static)), Redacted,
    }
    pub trait ToValue { fn to_value(&self) -> Value<'_>; }
    // impl ToValue for bool, i8..i64, isize, u8..u64, usize, f32, f64, char (as Display), str, String,
    //   Cow<str>, Option<T: ToValue> (None is Null), &T, crate::Error (Value::Error),
    //   Secret<T> (always Value::Redacted), Value<'_>, DisplayValue, DebugValue
    pub fn display<T: fmt::Display>(value: &T) -> DisplayValue<'_>;   // any Display type as a field
    pub fn debug<T: fmt::Debug>(value: &T) -> DebugValue<'_>;
    pub fn redacted() -> Value<'static>;

    pub struct Field<'a> { /* key: &'a str, value: Value<'a> */ }
    impl<'a> Field<'a> { pub fn new(key: &'a str, value: Value<'a>) -> Field<'a>; pub fn key(&self) -> &str; pub fn value(&self) -> &Value<'a>; }

    pub struct Record<'a> { /* private */ }
    impl<'a> Record<'a> {
        pub fn level(&self) -> Level;
        pub fn target(&self) -> &str;
        pub fn message(&self) -> &dyn fmt::Display;
        pub fn fields(&self) -> &[Field<'a>];
        pub fn time(&self) -> std::time::SystemTime;
    }

    pub trait Sink: Send + Sync {
        fn write(&self, record: &Record<'_>) -> crate::Result<()>;
        fn flush(&self) -> crate::Result<()> { Ok(()) }
    }

    #[derive(Clone)]
    pub struct Logger { /* Arc: sink, level */ }
    impl Logger {
        pub fn new(sink: impl Sink + 'static) -> Logger;                // level Info
        #[must_use] pub fn with_level(self, level: LevelFilter) -> Logger;
        pub fn level(&self) -> LevelFilter;
        pub fn set_level(&self, level: LevelFilter);
        pub fn enabled(&self, level: Level) -> bool;
        pub fn log(&self, level: Level, target: &str, message: &dyn fmt::Display, fields: &[Field<'_>]);
        pub fn flush(&self);
    }

    // process-wide
    pub fn init(level: LevelFilter);                 // text lines to stderr; replaces any earlier logger
    pub fn init_json(level: LevelFilter);            // JSON lines to stderr
    pub fn set_logger(logger: Logger) -> Option<Logger>;   // returns the one it replaced
    pub fn clear_logger() -> Option<Logger>;
    pub fn logger() -> Option<Logger>;
    pub fn set_level(level: LevelFilter);
    pub fn level() -> LevelFilter;
    pub fn enabled(level: Level) -> bool;            // one atomic load; what the macros call first
    pub fn flush();
    pub fn flush_guard() -> FlushGuard;              // flushes when dropped; hold it in main
    pub fn stats() -> Stats;                         // records dropped, write errors, sink panics
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub struct Stats { pub reentrant_dropped: u64, pub write_errors: u64, pub sink_panics: u64 }

    // this thread only (tests)
    pub fn scoped(logger: Logger) -> ScopeGuard;     // restores the earlier state when dropped; may nest

    // sinks
    pub struct TextSink { /* ... */ }
    pub struct JsonSink { /* ... */ }
    // both:
    //   pub fn stderr() -> Self;   pub fn stdout() -> Self;
    //   pub fn new(writer: impl std::io::Write + Send + 'static) -> Self;
    //   #[must_use] pub fn timestamps(self, yes: bool) -> Self;                       // default true
    //   #[must_use] pub fn clock(self, now: fn() -> std::time::SystemTime) -> Self;   // for tests
    //   #[must_use] pub fn redact_keys(self, keys: &[&str]) -> Self;                  // adds to the default list
    //   #[must_use] pub fn default_redaction(self, yes: bool) -> Self;                // default true
    //   #[must_use] pub fn max_value_bytes(self, max: usize) -> Self;                 // default 2 048, at most 65 536
    #[derive(Clone)]
    pub struct MemorySink { /* Arc<Mutex<Vec<String>>> */ }
    // pub fn text() -> MemorySink;  pub fn json() -> MemorySink;  (no timestamps, so output is stable)
    // pub fn lines(&self) -> Vec<String>;  pub fn clear(&self);  it keeps at most 10 000 lines, oldest dropped
}

// macros, exported at the crate root
xbase::info!("listening", port = 8080, addr = xbase::log::display(&addr));
xbase::warn!(target: "audit", "login failed", user = name, tries = 3);
xbase::error!("request failed", error = err, token = session_token /* a Secret: prints [redacted] */);
xbase::debug!(format_args!("took {} ms", elapsed));     // any Display value can be the message
xbase::log!(xbase::log::Level::Info, "message", key = 1);
```

Macro grammar: `[target: <expr>,] <message expr> [, <ident> = <expr>]* [,]`. The message is any `impl Display`. The value expressions are evaluated only when `log::enabled(level)` is true. The default target is `module_path!()`.

Output of one record:

```
text:  2026-11-21T15:36:02.123Z WARN  audit "login failed" user=alice tries=3 note="two words"
json:  {"ts":"2026-11-21T15:36:02.123Z","level":"warn","target":"audit","msg":"login failed","user":"alice","tries":3,"note":"two words"}
```

A test in a downstream library:

```rust
let sink = xbase::log::MemorySink::json();
let _scope = xbase::log::scoped(xbase::log::Logger::new(sink.clone()));
code_under_test();
assert_eq!(sink.lines(), [r#"{"level":"info","target":"mylib","msg":"done","count":2}"#]);
```

---

## 4. Error design

### 4.1 What xtime did, what to keep, what to change

xtime's `Error` is a `#[non_exhaustive]` enum with one variant per failure, a payload-free `ErrorKind`, `reason()` and `explanation()` strings, `Clone + PartialEq`, no cause, and an `echo()` helper that cuts input to 120 escaped characters.

| | Decision | Why |
|---|---|---|
| Keep | `Result<T>` alias; `kind()` returning a small `Copy`, `#[non_exhaustive]` enum; `Result` everywhere, never a panic; the 120-character `echo` with escaping; messages in plain lower-case words | Same family feel; these worked. |
| Change | A struct, not an enum of domain variants | Six libraries must share it. An enum would need a variant for every failure of every library inside xbase, or one enum per library and conversions at every border. A struct with `kind` + `code` needs neither. |
| Change | A stable text **code** next to the kind | Kinds are few and generic (what a caller branches on). Codes are many and exact (what logs, tests and metrics key on). A downstream library adds codes without touching xbase. |
| Change | Context frames and a cause (`source()`) | "decoding the key: reading the key file: No such file" is what a user needs. xtime had no I/O chain to report. |
| Change | Boxed, one pointer wide | xtime's enum carries `String`s inline and is large; every `Result` pays for it. Errors are the rare path, so one allocation there is the better trade. |
| Change | No `PartialEq` | A cause is a `dyn Error`, which cannot be compared. Tests compare `kind()` and `code()`. |
| Change | No input echo by default | xbase decodes keys and tokens. See 4.6. |

xtime keeps its own `Error`; it will not depend on xbase. A library that uses both can `impl`-free convert with `.map_err(|e| Error::new(ErrorKind::InvalidInput, "mylib.time", e.to_string()))`, or keep the xtime error as the cause with `with_source` (xtime's `Error` is `Send + Sync + 'static` and implements `std::error::Error`).

### 4.2 Shape

```rust
pub struct Error(Box<Inner>);

struct Inner {
    kind: ErrorKind,
    code: &'static str,
    message: Cow<'static, str>,
    context: Vec<Cow<'static, str>>,          // innermost first; printed outermost first
    context_dropped: u32,                     // frames past the cap
    attrs: Vec<(&'static str, Attr)>,
    source: Option<Arc<dyn std::error::Error + Send + Sync + 'static>>,
}
```

- `Error` is `Send + Sync + 'static + Clone`. A compile-time test asserts it. The cause is in an `Arc` so that `Clone` is possible and cheap.
- Size: 8 bytes on 64-bit. `Result<(), Error>` is 8 bytes (checked with a probe; a test asserts `size_of::<Error>() == size_of::<usize>()`).
- Static messages cost no string allocation (`Cow::Borrowed`).

### 4.3 Kinds

Generic, few, stable. `as_str()` gives the machine name.

| Kind | `as_str` | Meaning |
|---|---|---|
| `InvalidInput` | `invalid_input` | Data from outside is malformed (bad base64, bad UUID text). |
| `InvalidArgument` | `invalid_argument` | The caller passed a wrong parameter (empty range, buffer too small). |
| `OutOfRange` | `out_of_range` | A number is outside what can be represented (time past the 48-bit limit). |
| `LimitExceeded` | `limit_exceeded` | A documented cap was hit (size overflow, too many fields). |
| `NotFound` | `not_found` | |
| `AlreadyExists` | `already_exists` | |
| `PermissionDenied` | `permission_denied` | |
| `Unsupported` | `unsupported` | Not available on this platform or in this build. |
| `Unavailable` | `unavailable` | A needed resource cannot be used now (random source missing). |
| `Timeout` | `timeout` | |
| `Io` | `io` | Any other I/O failure. |
| `Exhausted` | `exhausted` | A counter or ID space ran out. |
| `OutOfMemory` | `out_of_memory` | An allocation was refused. |
| `Cancelled` | `cancelled` | |
| `Internal` | `internal` | A bug in the library; a state that should not be reachable. Replaces `unreachable!`. |
| `Other` | `other` | |

The enum is `#[non_exhaustive]`. Kinds are only added, and only in xbase.

### 4.4 Codes

- A code is a `&'static str` of the form `<library>.<area>.<name>`: two or more parts joined by `.`, each part `[a-z][a-z0-9_]*`, 64 bytes at most. Example: `xbase.base64.invalid_char`.
- The first part is the library name. xbase owns `xbase.` and `std.`. Each family library owns its own name.
- Codes are stable: once released, a code keeps its meaning. A new failure gets a new code. The full list is in the docs of each module and in one table test (`tests/error_codes.rs`) that fails when a code changes.
- **How downstream libraries define their own errors without proc macros:** they declare `pub const` strings and call `Error::new(kind, CODE, message)`. Nothing else. Their test suite calls `xbase::error::is_valid_code` on each constant.
- `Error::new` cannot panic on a bad code, and a silent bad code would break log parsers. So `new` checks the code (one pass over at most 64 bytes). A bad code is replaced by `xbase.error.bad_code`, and the given text is kept, escaped, as the attribute `bad_code`.

xbase's codes:

| Code | Kind | When |
|---|---|---|
| `xbase.error.bad_code` | as given | A code that breaks the rules was passed to `Error::new`. |
| `xbase.alloc.failed` | `OutOfMemory` | `try_reserve` failed. |
| `xbase.encoding.too_long` | `LimitExceeded` | A length computation overflowed `usize`. |
| `xbase.encoding.buffer_too_small` | `InvalidArgument` | `*_into` got an output buffer that is too short. Attributes `needed`, `got`. |
| `xbase.hex.odd_length` | `InvalidInput` | |
| `xbase.hex.invalid_char` | `InvalidInput` | Attribute `position`. |
| `xbase.base64.invalid_length` | `InvalidInput` | Length that no valid text has. |
| `xbase.base64.invalid_char` | `InvalidInput` | Attribute `position`. Also white space when not allowed, and `=` in a wrong place. |
| `xbase.base64.invalid_padding` | `InvalidInput` | Missing, extra or forbidden padding. |
| `xbase.base64.trailing_bits` | `InvalidInput` | Unused bits of the last character are not zero. |
| `xbase.base32.invalid_length`, `.invalid_char`, `.invalid_padding`, `.trailing_bits` | `InvalidInput` | As base64. |
| `xbase.random.unsupported` | `Unsupported` | No OS source on this platform (Windows, wasm). |
| `xbase.random.unavailable` | `Unavailable` | The device cannot be opened. Cause: the `io::Error`. |
| `xbase.random.not_a_device` | `Unavailable` | The opened file is not the expected character device. |
| `xbase.random.read_failed` | `Unavailable` | A read failed or returned end of file. |
| `xbase.random.empty_range` | `InvalidArgument` | `below(0)`, or `between` with `low > high`. |
| `xbase.clock.before_epoch` | `OutOfRange` | The system clock is before 1970. |
| `xbase.clock.too_far` | `OutOfRange` | The time does not fit 48 bits of milliseconds. |
| `xbase.uuid.invalid_length` | `InvalidInput` | |
| `xbase.uuid.invalid_char` | `InvalidInput` | Attribute `position`. |
| `xbase.uuid.invalid_format` | `InvalidInput` | A hyphen is missing or misplaced; bad prefix or braces in the lenient form. |
| `xbase.uuid.exhausted` | `Exhausted` | v7 counter overflow at the largest time value. |
| `xbase.ulid.invalid_length` | `InvalidInput` | |
| `xbase.ulid.invalid_char` | `InvalidInput` | Attribute `position`. |
| `xbase.ulid.overflow` | `InvalidInput` | First character above `7`. |
| `xbase.ulid.invalid_parts` | `InvalidArgument` | `from_parts` with random of 2^80 or more. |
| `xbase.ulid.exhausted` | `Exhausted` | Monotonic overflow of the 80 random bits. |
| `xbase.log.invalid_level` | `InvalidInput` | `Level::from_str` on unknown text. |
| `xbase.internal` | `Internal` | A check that should never fail did fail. |
| `std.io` | from the `io::ErrorKind` | Converted `std::io::Error`. |
| `std.fmt`, `std.utf8`, `std.parse_int`, `std.parse_float`, `std.parse_char`, `std.int_conversion`, `std.time`, `std.addr_parse` | `InvalidInput` (`std.fmt`: `Other`; `std.time`: `OutOfRange`) | Converted std errors. |
| `std.alloc` | `OutOfMemory` | Converted `TryReserveError`. |

### 4.5 Conversions

- `From<std::io::Error>`: kind from the `io::ErrorKind` (`NotFound`, `PermissionDenied`, `AlreadyExists`, `TimedOut` → `Timeout`, `OutOfMemory`, `Unsupported`, `InvalidInput` → `InvalidArgument`, `InvalidData` → `InvalidInput`, `Interrupted` and the rest → `Io`); code `std.io`; message is the `io::Error`'s `Display`; the `io::Error` is kept as the cause.
- `From<FromUtf8Error>` keeps only its `Utf8Error` as the cause. `FromUtf8Error` owns the bad bytes, which could be a secret; they are dropped.
- The other std errors: message is their `Display`, and they are kept as the cause.
- There is no blanket `From<E: std::error::Error>`: `Error` implements `std::error::Error` itself (so it works with `Box<dyn Error>` and with other error libraries), and Rust allows only one of the two. Downstream libraries may write `impl From<TheirLocalType> for xbase::Error`; the orphan rule allows that.
- `Context` is implemented for `Result<T, E> where E: Into<Error>`, so `.context("...")` both converts and adds a frame.

### 4.6 `Display`, `Debug`, `Report`

- `Display` (`{}`): one line, no line break, never ends in a full stop: context frames outermost first, then the message, joined by `": "`. Example: `decoding the key: invalid base64 character`. The cause is **not** printed (std convention: the reporter walks `source()`). If frames were dropped at the cap: `... (N more)`.
- `Debug` (`{:?}` and `{:#?}`): the report. This is what `fn main() -> Result<()>` and a failed `unwrap()` in a test print, so it must be readable:

  ```
  decoding the key: invalid base64 character [xbase.base64.invalid_char, invalid_input] position=5
  caused by: ...
  caused by: ...
  ```

- `Report` (`error.report()`): the same text as `Debug`, as a `Display` value, for programs that print errors themselves.
- Every string that goes out through these three is passed through `util::escape`: control characters, DEL, C1 controls, direction-changing and invisible characters become `\n`, `\t`, `\u{202e}` and so on. A message can therefore never start a new line in a terminal or a log file, and cannot reorder what a reader sees. The stored `message()` is returned unchanged.
- The cause chain is walked for at most 32 steps (a `source()` loop in foreign code cannot hang the report).

### 4.7 Not leaking secrets

1. Errors made by xbase carry positions, lengths and counts, **never input bytes**. `decode` of a broken key says "invalid base64 character" and `position=17`, not which character. This is a rule of the review checklist and of a test that feeds marker bytes into every parser and searches every error text, `Debug` text and attribute for them.
2. `echo` exists for downstream libraries with input that is not secret (a file name, a JSON key). It cuts to 120 characters and escapes. Its doc says when not to use it.
3. `Secret<T>` has no `Display`, and its `Debug` is fixed text, so it cannot leak through `format!("{:?}", ...)` into a message or a context frame.
4. Converted std errors may carry text from the OS (`io::Error` often has none; paths are added by the caller in context). `FromUtf8Error`'s bytes are dropped.

### 4.8 Caps

| Cap | Value | Past the cap |
|---|---|---|
| Context frames per error | 32 | The frame is dropped and counted. (A retry loop that adds a frame each round cannot grow without bound.) |
| Attributes per error | 16 | Dropped. Setting a key again replaces the old value. |
| Cause chain walked | 32 | Stops. |
| `echo` | 120 characters | Cut. |

Message length is not capped at creation (it is the caller's own text); the log sinks cap what they print.

---

## 5. Decisions for the hard problems

### 5.1 OS randomness with std only and no unsafe

**Decision.**

1. **Unix (Linux, Android, macOS, BSD):** read `/dev/urandom` with `std::fs::File`.
2. **One handle, kept open.** The first use opens the device and stores `Arc<File>` in a `static RwLock<Option<Arc<File>>>`. A call takes the read lock, clones the `Arc`, drops the lock, and reads through `&File`. No lock is held during a read. A poisoned lock is recovered (`PoisonError::into_inner`); the state is only an `Option<Arc<File>>` and cannot be half-written.
3. **The handle is checked on every call**, not only when opened: `file.metadata()` (an `fstat` on the descriptor, so there is no path race), then `file_type().is_char_device()`, and on Linux and Android also `rdev()` decoded to major 1, minor 9. If the check fails, the handle is dropped, the device is opened and checked once more, and if that fails the call returns `Err(xbase.random.not_a_device)`.
4. **Linux and Android seeding gate.** Before the first read from `/dev/urandom` in a process, open `/dev/random`, check it is a character device with major 1, minor 8, and read one byte. On kernels 5.6 and later that read blocks only until the kernel generator has been seeded, then never again. A process-wide `AtomicBool` records success. If `/dev/random` cannot be opened or fails its check, the call **fails** (`xbase.random.unavailable`). See open question 12.2.
5. **Reads.** Loop until the buffer is full. `ErrorKind::Interrupted` is retried (at most 1 024 times in a row, then `Err`). `Ok(0)` (end of file) is an error: a real random device never ends. Any other error is `Err(xbase.random.read_failed)` with the `io::Error` as cause.
6. **No buffer between calls.** Every public call reads fresh bytes from the kernel. Inside one call (`shuffle`, `below`) a stack buffer of 256 bytes may hold bytes for that call only; it is overwritten with zeros before the function returns.
7. **On failure the caller's buffer is set to zero.** A half-filled buffer must not look like a key.
8. **Windows, wasm and anything else that is not `cfg(unix)`: `Err(xbase.random.unsupported)`.** Fail closed.

**Reasoning, point by point.**

- *Early boot on Linux.* `/dev/urandom` never blocks, and on an old or badly seeded system it can hand out predictable bytes before the pool is ready. The `getrandom` system call fixes this but needs libc or `unsafe`. The std-only fix is the one-byte read from `/dev/random`, the same idea the `getrandom` crate uses as its fallback. Cost: one open, one `fstat`, one read, once per process. Unverified here: on kernels before 5.6, `/dev/random` can also block later when the entropy estimate is low, so the first random call of a process may wait. That is slow, not unsafe. It is documented.
- *Missing `/dev` (chroot, small containers).* The open fails and the call returns `Err`. There is no fallback, because every fallback is weaker. `random::ready()` lets a program open the handle before it enters a chroot or sandbox; the kept handle then keeps working.
- *File descriptor exhaustion.* With a kept handle, only the very first call can fail for lack of descriptors (it returns `Err` and the next call tries again). An attacker who exhausts descriptors later cannot stop ID generation. Opening on every call (measured: 1 050 ns against 520 ns for check + read) would fail under exhaustion every time.
- *Why check the handle every time.* A kept descriptor has one known danger: other code in the process closes "all" descriptors (daemon code, `close_range`), and the number is then reused by another file. Reading "random" bytes from a log file or a socket would be a disaster. The per-call `fstat` (220 ns here) catches it: the reused descriptor is not character device 1:9. If it happens to be another handle to `/dev/urandom`, that is harmless.
- *A `/dev/urandom` that is not the real device.* Std **can** check the file type: `std::os::unix::fs::FileTypeExt::is_char_device` and `MetadataExt::rdev` are safe and stable (confirmed by the probe: `0x109` for urandom, false and 0 for a regular file). This catches a chroot where someone copied a regular file to `dev/urandom`, a FIFO, or a link to another file. It cannot catch root creating a different device node with the same numbers; root can do anything anyway.
- *Short reads and EINTR.* Handled by the loop. Linux returns up to 32 MiB minus one per call for large reads and can return less after a signal.
- *Buffering, fork safety, secrets in memory.* No state means: nothing to duplicate on `fork`, nothing to wipe, nothing to leak in a core dump except what the caller holds. The price is a system call per request (about 0.5 µs here). ID generation at 1 to 2 million per second per thread is enough for a foundation library; a program that needs more can draw one large `fill` and cut it up itself.
- *Windows.* Analysed honestly, every std-only route fails:
  - `std::random` is unstable (checked).
  - `RandomState`/`DefaultHasher`: the keys come from the OS once per thread and are then only incremented; the output is SipHash-1-3, which is not designed, reviewed or promised as a random generator, and std says it may change. Using it for keys and tokens would be exactly the "weak randomness" the rules forbid.
  - Declaring `ProcessPrng` or `BCryptGenRandom` needs an `unsafe extern` block, which `forbid(unsafe_code)` rejects (checked), and the buffer pointer makes the call unsafe in any case.
  - There is no file-like random device on Windows that `File::open` + `read` can use.
  - Starting a system program to get bytes is slow, depends on `PATH`, and trusts another executable.
  - Timing jitter or addresses are not random numbers.
  So Windows returns `Err(Unsupported)` from every function that needs OS random (`random::*`, `Uuid::v4`, `Uuid::v7`, `Ulid::new`, `Ulid::monotonic`, generators' `next`). Everything else works. A Windows program can still make IDs by passing its own random bytes to `Uuid::v4_from_bytes`, `Uuid::v7_from_parts`, `Ulid::from_parts` and the generators' `next_from_parts`.

**Rejected.**

| Option | Why not |
|---|---|
| Open, read and close on every call | Fails under descriptor exhaustion; twice as slow; no gain once the handle is checked per call. |
| Keep the handle and trust it | Reused descriptor numbers (see above). |
| A userspace generator seeded once from the OS | Fork and clone safety, state in memory, reseeding policy: a whole class of bugs for speed xbase does not need. |
| `/dev/random` for everything | Can block for long on old kernels. |
| Fall back to time, addresses or `RandomState` when the device is missing | Weak randomness handed out silently. Never. |
| A process-wide "set random source" hook (would help Windows) | Lets any dependency downgrade security for the whole process. |

### 5.2 Uniform integers, and the scope of the random API

**Decision.** `below(end)` uses bit-mask rejection: take the smallest mask `2^k - 1` that covers `end - 1`, draw 64 bits, keep the low `k` bits, accept the value if it is below `end`, otherwise draw again. Each try succeeds with probability above one half. Tries are taken from a 256-byte stack buffer filled from the OS; at most 64 refills (2 048 tries) are made, after which the call returns `Err(xbase.internal)`. The chance of that is below 2^-2048; the bound exists because every loop must have one.

- `between(low, high)` includes both ends, so the full range `0..=u64::MAX` can be asked for and no "end + 1" can overflow. `low > high` is an error. If the span is the whole `u64`, the raw 64 bits are returned.
- `between_i64` maps to `u64` with wrapping subtraction, calls the same code, and maps back.
- `shuffle` is Fisher-Yates from the last index down, each step using `below`. It draws from one stack buffer for the whole call. If the OS source fails in the middle, the slice is left as some rearrangement of its items (nothing is lost or copied twice) and `Err` is returned.
- `choose` returns `Ok(None)` for an empty slice.
- `f64` is the top 53 bits of a `u64` times 2^-53: every result is a multiple of 2^-53 in [0, 1), all equally likely.
- `bool` is the low bit of one byte.
- `token(n)` is `n` OS bytes in URL-safe base64 without padding; `token_hex(n)` in lower-case hex. `n == 0` gives an empty string. Docs say: use 16 bytes or more; 32 for long-lived secrets.

**Reasoning.** Mask-and-reject is the simplest method that is exactly uniform, and it has no multiplication or division on the secret value. Lemire's multiply method is faster but harder to prove and review; speed is not the goal here.

**Rejected.** `value % end` (biased); floating-point scaling (biased, and loses bits); a generic `Rng` trait with range types (large API, invites userspace generators); weighted choice and sampling without replacement (not foundation work).

### 5.3 UUID v7

**Decision.**

- Layout (RFC 9562 §5.7): 48 bits Unix milliseconds, 4 bits version `0111`, 12 bits `rand_a`, 2 bits variant `10`, 62 bits `rand_b`.
- **Monotonic method: RFC 9562 §6.2 method 1, "fixed bit-length dedicated counter", with the counter in the 12 bits of `rand_a`.** `rand_b` is 62 fresh random bits in every ID.
- New millisecond: the counter is set to 11 random bits (the top bit is left zero, the "rollover guard" of §6.2), so at least 2 048 more IDs fit before it is full.
- Same millisecond, or **the clock went back**: keep the stored time and add 1 to the counter.
- **Counter full** (it is `0xFFF` and another ID is wanted): add 1 to the stored time and seed the counter again. The time in the ID then runs ahead of the clock for a moment; RFC 9562 §6.2 allows this. No sleeping, no error.
- **Time limits:** the clock must be at or after 1970-01-01 and at or before 2^48 − 1 milliseconds (10889-08-02T05:31:50.655Z). Outside: `Err(xbase.clock.before_epoch)` or `Err(xbase.clock.too_far)`. If a counter overflow would push the stored time past 2^48 − 1: `Err(xbase.uuid.exhausted)`.
- **Threads:** `Uuid::v7()` uses one process-wide state `static Mutex<(u64, u16)>`. The 10 random bytes are read **before** the lock is taken; inside the lock only the clock read and a few integer steps happen. A poisoned lock is recovered (the state is two integers). So `Uuid::v7()` is strictly increasing across all threads of a process.
- `UuidV7Generator` is the same logic as a value, for programs that want one generator per shard, or their own clock and bytes (`next_from_parts`).
- `Uuid::v7_from_parts(ms, random)` is stateless: the first 2 bytes fill `rand_a` (12 bits used), the last 8 fill `rand_b` (62 bits used).

State step, in full:

```
now = clock()?                                  // Err before 1970 or past 2^48 - 1
if now > last   { last = now; counter = seed & 0x7FF }
else if counter < 0xFFF { counter += 1 }
else if last == 2^48 - 1 { return Err(exhausted) }
else            { last += 1; counter = seed & 0x7FF }
```

**Reasoning.**

- *Why method 1 with 12 bits, and not a long counter or "add 1 to the random part" (method 2).* Security first: with a long counter (42 bits, as some libraries do) or with method 2, the next ID in the same millisecond is the last one plus a small step, and only 32 or zero bits stay unpredictable. With 12 counter bits, every ID keeps 62 fresh random bits. IDs are not secrets, but systems do end up relying on them not being guessable, and xbase should not make that worse than it must.
- *Why run the time ahead on overflow.* The other RFC choices are to wait for the next millisecond (a library must not block) or to fail (a rare, load-dependent error in an ID call is a bad surprise). Each ID costs one system call, so more than 2 048 per millisecond over a long time is not reachable in practice; the drift stays in the low milliseconds.
- *Why never reset after the clock goes back.* The promise "IDs from this process increase" is simple and is what users of v7 want for database indexes. The cost: after a large backward jump the embedded time stays at the old value until the clock catches up or the process restarts. That is documented. A program that prefers true time to order uses `v7_from_parts`.
- *Fork.* A forked child copies the state. Parent and child may then use the same time and counter values, but the 62 random bits differ, so no collision follows. Order between two processes was never promised.

**Rejected.** Method 3 (sub-millisecond clock fraction in `rand_a`): `SystemTime` precision differs by platform, and it still needs a counter for equal readings. Per-thread state: no order across threads. Lock-free state in one `AtomicU64`: possible, but the mutex is held for nanoseconds and is easier to prove right. Returning an error on any backward clock step: turns NTP corrections into failures.

### 5.4 ULID

**Decision.**

- Layout: 48 bits Unix milliseconds, 80 random bits, as one `u128`. Text: 26 Crockford characters, most significant first; the first character holds only 3 bits.
- `Ulid::new()`: the time and 80 fresh random bits. IDs made in the same millisecond are in random order. This is the default because nothing about the next ID can be guessed.
- `Ulid::monotonic()` and `UlidGenerator` follow the spec's monotonic rule: if the time is the same as (or, after a backward clock step, lower than) the last one, the new ID is the last random part **plus 1** with the last time. If the random part is already 2^80 − 1, generation **fails**: `Err(xbase.ulid.exhausted)`. The state is not changed by the failure, and calls work again once the clock passes the stored time. The docs say plainly that in this mode the next ID is predictable from the last.
- Time limits are the same as for UUID v7. `from_parts` rejects a time of 2^48 or more and a random value of 2^80 or more.
- **Parsing.** `Ulid::parse`: exactly 26 bytes; each must be one of the 32 symbols in upper or lower case; the first must be `0` to `7`, otherwise `xbase.ulid.overflow` (the largest ULID is `7ZZZZZZZZZZZZZZZZZZZZZZZZZ`). `I`, `L`, `O`, `U`, hyphens, spaces and any non-ASCII byte are errors.
- `Ulid::parse_lenient` adds Crockford's reading rules: `I`, `i`, `L`, `l` are 1; `O`, `o` are 0. `U` stays an error.
- Check order: length, then the first bad character (lowest position), then overflow. So `"8ZZZ...Z"` is `overflow` and `"8ZZ!...` is `invalid_char` at the position of `!`.
- Output is always upper case.

**Reasoning.** The spec says ULIDs are case-insensitive, so both cases are read by default. The I/L/O rule is Crockford's help for people typing by hand; it gives one ID many spellings, so it sits behind `parse_lenient`. The overflow error on monotonic generation is the spec's own rule; xbase follows each standard's own answer (UUID v7: move the time; ULID: fail) rather than inventing one rule for both.

**Rejected.** Monotonic as the default (predictable IDs by default). Moving to the next millisecond on overflow (not the spec). Using the general `base32::CROCKFORD` codec for ULID text: ULID packs 128 bits into 130 with the two spare bits **in front**, while byte-stream base32 puts spare bits at the end; they are different encodings that share an alphabet. Both use the table in `util::alphabet`.

### 5.5 Encodings

**Decisions.**

1. **Canonical decoding by default.** A decoder with no option set accepts exactly the text its encoder writes:
   - only characters of the alphabet (no white space, no line breaks, no other alphabet's characters; `+/` and `-_` are never mixed);
   - padding exactly as the preset says: `Required` (the right number of `=`, only at the end), or `Forbidden` (no `=` at all);
   - unused bits of the last character must be zero (`"Zh=="` is an error, `"Zg=="` is `f`);
   - lengths that cannot occur are errors (base64: length mod 4 is 1; base32: length mod 8 is 1, 3 or 6).
2. **Lenient options are explicit and few:** `decode_padding(Padding::Optional)` (either no padding or complete correct padding; never partial), `ignore_whitespace(true)` (space, tab, CR, LF only), `ignore_case(true)` for base32. There is **no** option to accept non-zero trailing bits and none to mix alphabets.
3. **Hex.** `hex::decode` reads both cases (that is what everyone expects of a hex decoder); `hex::LOWER` and `hex::UPPER` read one case only for callers that need one spelling per value. No `0x` prefix, no separators.
4. **Crockford.** `CROCKFORD` reads as the Crockford text says (both cases, `I L` as 1, `O` as 0), because that alphabet was made for people. `CROCKFORD_STRICT` reads only the 32 upper-case symbols. Hyphens and check symbols are not supported. `U` is always an error.
5. **Length arithmetic** is done with `checked_mul` and `checked_add` and returns `Err(xbase.encoding.too_long)` on overflow. Example: base64 output is `4 * ceil(n / 3)`; on a 32-bit target `n` near 2^31 overflows nothing in `usize` but passes `isize::MAX`, which `try_reserve_exact` then refuses.
6. **Allocation.** `encode` and `decode` allocate exactly once, with `try_reserve_exact`, and return `Err(xbase.alloc.failed)` instead of aborting when the allocator refuses. Decoding never allocates more than the input's own size (3/4, 1/2 or 5/8 of it), so there is no way to make it amplify memory. (Honest limit: on Linux with overcommit, the allocator may say yes and the process may be killed later; no library can prevent that.)
7. **Caller buffers.** `encode_into` and `decode_into` write into `&mut [u8]`, never allocate, and return the written part. Too small a buffer is `Err(xbase.encoding.buffer_too_small)` with `needed` and `got`; nothing is written. On any decode error the buffer is zeroed.
8. **One implementation, written for secrets.** See 5.6.
9. **No streaming in this release.** See 1.2.
10. **`encode` returns `Result<String>`.** See open question 12.1.

**Malleability.** "Malleable" means two different texts decode to the same bytes; systems that compare or sign the *text* can then be tricked. The four classic sources are: non-zero trailing bits, optional or extra padding, skipped white space, and mixed case or mixed alphabets. Defaults close all four for base64 and base32. The two named exceptions (`hex::decode`, `base32::CROCKFORD`) are documented at the top of their docs with the advice: compare decoded bytes, never text, or use the strict preset.

**Rejected.** A `decode` that trims white space by default (malleable, and hides broken input). Accepting both base64 alphabets at once. An "accept anything" mode. A maximum input size inside the codecs (the caller already holds the input; a cap belongs where data enters the program).

### 5.6 Constant time: what can and cannot be promised

**Decision.** `ct::eq` is **in scope**. The hex, base64 and base32 codecs are written in the same style, and there is only that one implementation of each.

**What the code does.**

- `ct::eq(a, b)`: if the lengths differ, return false (length is public). Otherwise fold `acc |= x ^ y` over all bytes with no early exit, pass `acc` through `std::hint::black_box`, and compare with zero at the end.
- Codecs: a character is mapped to its value, and a value to its character, by arithmetic on ranges (compare-by-subtraction masks), not by a lookup table indexed with the data and not by a `match` or `if` on the data. A decoder does not stop at the first bad character: it folds a "bad" flag over the whole input and looks at it once at the end. Only then, on the failure path, a second plain pass finds the position for the error.
- What is public and may change timing: lengths, the padding count, where white space sits when `ignore_whitespace` is on, and whether the input was valid at all.

**What is promised, in these words in the docs.** "Written so that, for input of a given length, the same instructions run whatever the bytes are. Checked for correctness against a plain table for all 256 byte values. **Not** checked on the machine code: Rust has no stable, safe way to stop the compiler from turning this code into branches or tables, and `black_box` is, by its own documentation, only a hint. Treat it as careful best effort, not as a proof."

**Is honest constant time achievable in safe Rust without assembly?** No guarantee is possible. A good approximation is: the patterns above are the ones used by audited constant-time libraries, and current compilers keep them branch-free in practice. xbase says exactly that, and no more.

**Why one implementation.** Two code paths (a fast table one and a careful one) means users must know to pick the careful one for keys, and most will not. The arithmetic version is still fast enough (expected: hundreds of MB/s; not promised). One path also halves the code to test.

**Rejected.** A statistical timing test in the suite (flaky by nature; says nothing about another machine). Promising "constant time" without the caveat. Leaving `ct::eq` out: tokens are made by `random::token` and must be compared somewhere; if xbase does not offer the comparison, each downstream library will write `==`.

### 5.7 Logging

| Problem | Decision | Reasoning |
|---|---|---|
| **Default** | Nothing is written until the program calls `log::init`, `init_json` or `set_logger`. The level atomic starts at `Off`. | Libraries must be silent unless asked. A foundation library that writes to stderr on its own would corrupt the screen of an `xterminal` program. See open question 12.3. |
| **Global logger without unsafe** | `static GLOBAL: RwLock<Option<Logger>>` and `static FAST_LEVEL: AtomicU8`. A log call loads the atomic; if the level passes, it takes the read lock, clones the `Logger` (an `Arc`), **drops the lock**, then formats and writes. The logger can be replaced at any time. | No lock is held while user code (`Display` impls, sinks) runs, so `set_logger` from inside a sink cannot deadlock. `OnceLock` alone would make the logger impossible to replace in tests. |
| **Disabled levels** | The macros expand to `if xbase::log::enabled(level) { ... }`. `enabled` is one `Relaxed` atomic load and one compare. Field values are not evaluated, nothing is formatted, nothing is allocated. | A disabled `debug!` in a hot loop must cost about a nanosecond. |
| **Scoped logger (tests)** | `log::scoped(logger)` puts a logger in a thread-local stack and returns a guard. While any scope is alive in the process, `FAST_LEVEL` is forced to `Trace` (a counter of live scopes says when to restore it) and the slow path picks the thread's logger, or the global one. | Tests run in parallel; a global-only logger cannot be tested without serialising everything. Same idea as xtime's scoped settings. |
| **Log injection** | Every string that reaches a line goes through one escaper (`util::escape`). Escaped: C0 controls (so CR, LF, ESC and the rest), DEL, C1 controls (U+0080–U+009F), U+2028, U+2029, the direction controls (U+061C, U+200E, U+200F, U+202A–U+202E, U+2066–U+2069), invisible characters (U+200B–U+200D, U+2060, U+FEFF, U+FFF9–U+FFFB) and the tag block (U+E0000–U+E007F), plus `\` and `"`. Text form: `\n`, `\r`, `\t`, `\\`, `\"`, else `\u{hex}`. JSON form: `\n`, `\r`, `\t`, `\b`, `\f`, `\\`, `\"`, else `\uXXXX` (a surrogate pair above U+FFFF). | One record is always exactly one line. No terminal escape sequence, and no text that displays in a different order than it is stored, can pass from data into a log. |
| **Field spoofing in text lines** | The message is always written inside double quotes. Values are written bare only when they are non-empty and made of `[A-Za-z0-9_.:/@+-]`; otherwise quoted. | A message like `done user=admin` cannot fake a field, because a real field is never inside quotes and a quote inside a message is escaped. |
| **Keys** | In text lines, key bytes outside `[A-Za-z0-9_.-]` become `_`; an empty key becomes `_`; keys are cut at 64 bytes. In JSON, keys are escaped as strings. A key equal to a built-in (`ts`, `level`, `target`, `msg`) or to an earlier key of the same record gets `_2`, `_3`, … appended. | Duplicate JSON keys are read differently by different parsers; a field named `level` must not be able to replace the real level. |
| **Secret redaction** | Three layers. (1) `Secret<T>` as a field value is always `[redacted]`; that is decided by the type and cannot be turned off. (2) `log::redacted()` for a one-off. (3) Sinks replace the value of any field whose lower-cased key **contains** one of: `password`, `passwd`, `secret`, `token`, `authorization`, `api_key`, `apikey`, `cookie`, `credential`, `private_key`, `session`. `redact_keys` adds words; `default_redaction(false)` turns the list off. | The type is the real protection. The key list is a seat belt for the day someone logs a plain `String`. Matching by "contains" redacts too much sometimes (`token_count`); too much is the safe side. The message text is **not** scanned: guessing secrets inside free text cannot be done reliably, and the docs say so. |
| **Re-entrancy** | A thread-local `Cell<bool>` is set while a record is being handled on this thread. A log call that finds it set (a sink that logs, a `Display` impl that logs) is dropped and counted in `stats().reentrant_dropped`. If the thread-local is already destroyed (thread exit), the record is dropped and counted too. | No endless recursion, no deadlock on the writer mutex. |
| **Panics inside a sink or a `Display` impl** | The whole "format and write" step of the dispatch runs inside `std::panic::catch_unwind(AssertUnwindSafe(..))`. A panic is swallowed and counted in `stats().sink_panics`. | A log call must never take the program down. Honest limit: with `panic = "abort"` nothing can be caught; the docs say so. This is the single place in the crate where the word `panic` appears, and the check script allows it in `src/log/guard.rs` only. |
| **Poisoned locks** | Every `lock()`, `read()` and `write()` in the crate recovers with `PoisonError::into_inner`. | The guarded data is always valid as it stands: an `Option<Logger>`, two integers, or a writer whose worst case is a half-written line. |
| **Write errors** | A sink error (closed pipe, full disk) is counted in `stats().write_errors` and otherwise ignored. Log macros return `()`. | A caller cannot do anything useful with "logging failed" at each call site; the counter makes it visible. |
| **Size caps** | Message: 8 192 bytes. One value: 2 048 bytes by default (settable up to 65 536). Fields per record: 64. Line: 65 536 bytes. Past a cap the text is cut at a character border and `…[cut]` is appended; extra fields are dropped and `fields_dropped=N` is added. `Display` and `Debug` values are formatted through a writer that stops accepting at the cap, so a hostile or huge `Display` cannot use unbounded memory. | Bounded memory and bounded line length whatever the data is. |
| **One write per record** | The line is built in a `String` allocated for that record (not kept in a thread-local, so no log text lingers in memory), then written with a single `write_all` while the sink's `Mutex` is held. `try_reserve` failure drops the record and counts a write error. | Lines from different threads do not mix. On a pipe, lines up to `PIPE_BUF` (4 096 bytes on Linux) are also atomic between processes; longer lines may interleave with another process's output, which is documented. |
| **Formats** | Text line and JSON line as shown in 3.7. JSON numbers: `i64` and `u64` as digits; finite `f64` in Rust's shortest round-trip form (`{:?}`: `0.1`, `1e300`, `-0.0`); NaN and infinities as the strings `"NaN"`, `"inf"`, `"-inf"` because JSON has no such numbers. Bytes as lower-case hex. An error value in JSON is an object: `{"message":…,"code":…,"kind":…,"causes":[…]}` when it is an `xbase::Error` (found by `downcast_ref`), otherwise `{"message":…,"causes":[…]}`; in text it is the messages joined by `": "`. | JSON output is valid JSON for every input (a test parses each line with a small JSON checker written in the test). |
| **Timestamps without xtime** | RFC 3339, UTC, milliseconds: `2026-11-21T15:36:02.123Z`, always 24 characters. Computed from `SystemTime` as seconds since 1970 with floor division (times before 1970 work), then days to year-month-day with the well-known era-based civil-date algorithm in `i64`. Years outside 0000–9999 are clamped to `0000-01-01T00:00:00.000Z` or `9999-12-31T23:59:59.999Z`. Leap seconds do not exist in `SystemTime`. Local time is not offered. | UTC needs no time zone data. RFC 3339 has four-digit years only; a broken clock must still give a well-formed line. |
| **Thread safety** | `Sink: Send + Sync`. `Logger: Clone + Send + Sync`. Built-in sinks hold their writer in a `Mutex`. | |
| **Flushing at exit** | The built-in sinks do not buffer: one `write_all` straight to the writer per record, so there is nothing to lose at exit. For a caller's own buffered writer or sink there is `log::flush()` and `log::flush_guard()` (flushes on drop; hold it in `main`). | Std has no safe "run at exit" hook, and statics are not dropped. Not buffering is the only way to be right without one. |
| **Logging from xbase itself** | Never (layer rule). | No recursion, no chance of xbase logging a secret. |

**Rejected.** Reading `RUST_LOG` or any environment variable. Colours. A message that is a format string with implicit arguments (`info!("x {}", a, k = v)`): it collides with the `key = value` field syntax and invites putting data into the message instead of fields; `format_args!` is there when needed. An async or background-thread writer (lost lines at exit, more state). Nested `"fields": {…}` in JSON (safe against key clashes but worse to query; the rename rule gives the same safety).

### 5.8 Errors

Decided in full in section 4. In short: one boxed struct shared by all libraries; generic kinds for branching; stable text codes for exact identity, defined by each library as plain constants; context frames and a cause; `Display` is one escaped line, `Debug` is a readable report; no input in xbase's own errors; `Send + Sync + 'static + Clone`; one pointer wide; explicit `From` for std errors.

Rejected: an error trait with one type per library (conversions at every border, and `?` across libraries needs glue); a generic `Error<K>` over a kind enum (the type parameter spreads into every signature); numeric codes (unreadable in logs, and need a registry); `Box<dyn Error>` everywhere (no kinds, no codes).

### 5.9 Secrets

**Decision: `Secret<T>` is in scope**, small, as sketched in 3.2.

What it promises:

- `Debug` prints `Secret([redacted])`. There is no `Display`, `Deref`, `PartialEq`, `Hash` or `Ord`. Reading the value takes the word `expose` in the source, which is easy to search for in a review.
- As a log field it is always `[redacted]`.
- `Drop` calls `Wipe::wipe`, which writes zeros over the whole buffer the value owns **now** (for `Vec<u8>` and `String`, the full capacity, not only the length), then passes a reference to the buffer through `black_box`.

What it cannot promise, written in its docs:

- Zeroing is best effort. Safe Rust has no volatile write; the compiler is allowed to drop a store to memory that is about to be freed. `black_box` makes that unlikely, not impossible.
- Copies made **before** the wipe are not reached: a `Vec` that grew and moved, a `[u8; N]` that was moved (a move is a byte copy), values in registers or on the stack, bytes written to a file or socket, swap space, core dumps.
- `expose().clone()` makes a plain copy that nothing wipes.

**Reasoning.** The first two promises are exact and are what stops the common leak (a key in a log line or an error message). The wipe is honest best effort and costs little. Without this type each family library would invent its own.

**Rejected.** `Secret<T>` for any `T` with no wipe (cannot implement `Drop` differently per type without the trait). `mlock` or guard pages (need `unsafe`). `into_inner` (a value with `Drop` cannot give up its field without `Default` or `Option` tricks; `expose().clone()` is the explicit way). Returning `Secret<String>` from `random::token` (tokens are sent out at once; forcing `expose()` on every use teaches people to call it without thinking).

### 5.10 Constant-time comparison

**In scope**, as `ct::eq` and `Secret::eq_ct`. Justified in 5.6: it is twenty lines, it sits next to the token generator that creates the need, and leaving it out guarantees `==` on tokens in downstream code. It is the only crypto-adjacent function in xbase; hashing and MACs stay out.

---

## 6. Threat list

Each row: the risk, and the design point or test that closes it.

| # | Risk | Closed by |
|---|---|---|
| T1 | Weak random numbers at early boot on Linux | One-byte read from `/dev/random` before first use (5.1); fail if it cannot be done. |
| T2 | `/dev/urandom` replaced by a regular file, FIFO or link | `fstat` on the open handle: character device, and on Linux major 1 minor 9. Test: the same check function is run against a regular file, `/dev/null` and a directory and must refuse each. |
| T3 | Descriptor closed elsewhere and its number reused | The check of T2 runs on **every** call. Test: unit test of the "handle fails check → reopen" path with an injected handle to `/dev/null`. |
| T4 | Silent fallback to weak randomness (Windows, missing `/dev`, read error) | No fallback exists in the code. Unsupported and failed paths return `Err`; output buffer zeroed. Check script: no `RandomState`, `DefaultHasher`, `Instant` or `SystemTime` in `src/random/`. |
| T5 | Random state copied by `fork`, or found in memory | No state between calls; per-call stack buffer zeroed. |
| T6 | Modulo bias | Mask-and-reject (5.2). Test: exhaustive check of the accept rule for all `end` up to 2 000 with a fake byte source; chi-square sanity test with a threshold that cannot flake (8.4). |
| T7 | Denial of service by exhausting descriptors | Kept handle; `random::ready()` at start-up. |
| T8 | Guessable IDs | v4: 122 random bits. v7: 62 fresh random bits per ID even inside one millisecond (5.3). ULID default: 80 fresh bits. Monotonic ULID is documented as predictable. Docs: IDs are not secrets; use `random::token` for secrets. |
| T9 | ID collisions after fork or across threads | v7 and monotonic ULID: one locked state per process; fork children differ in the random bits. |
| T10 | Panic or wrap on extreme clocks (before 1970, far future, backward steps) | Checked conversion; errors `xbase.clock.*`; monotonic rules (5.3, 5.4). Tests with injected clocks at 0, 2^48 − 1, 2^48, and stepping back. |
| T11 | Decoder malleability (trailing bits, padding, white space, case, mixed alphabets) | Canonical defaults (5.5). Test: for every text of length up to 4 over a 70-symbol set, `decode` succeeds only if `encode(decode(t)) == t`. |
| T12 | Integer overflow in length arithmetic; huge allocation | Checked arithmetic; `try_reserve_exact`; decode output never larger than input. Tests with `usize::MAX` lengths on the length functions. |
| T13 | Out-of-bounds or panic on hostile input in any parser | No indexing or slicing in library code (clippy `indexing_slicing`, `string_slice` denied); parsers work on bytes, so a multi-byte character cannot split; never-panic tests with random, mutated, oversized and non-UTF-8 input on every entry point. |
| T14 | Timing leaks when decoding or comparing secrets | Branch-free, table-free codecs; `ct::eq` (5.6). Promise is stated as best effort. |
| T15 | Half-decoded secret left in a caller's buffer | `decode_into` zeroes the buffer on error. |
| T16 | Secrets in error messages | xbase errors carry no input (4.7). Test: marker-byte test over all parsers. `FromUtf8Error` bytes dropped. |
| T17 | Secrets in logs | `Secret<T>` always redacted; key-based redaction on by default; no `Display` on `Secret`. xbase itself never logs. |
| T18 | Log injection: new lines, forged records | One escaper for every string; message always quoted; one record is one line. Test: every code point of the escape set, in message, key, value, target, error text; the output must contain exactly one `\n`, at the end. |
| T19 | Terminal attacks through logs or error text (ANSI escapes, direction overrides, invisible characters) | Same escaper, also used by `Error`'s `Display` and `Debug`. |
| T20 | JSON structure injection or key clashes | Correct string escaping; key rename rule. Test: a small JSON checker in the tests parses every produced line and rejects duplicate keys. |
| T21 | Log flooding and memory use through huge values or a hostile `Display` | Caps on message, value, field count and line; capped writer. |
| T22 | Deadlock or recursion: logging inside a sink | Re-entrancy flag; no lock held while user code runs. |
| T23 | A sink or `Display` impl that panics takes the program down | `catch_unwind` in the dispatch; poisoned locks recovered. |
| T24 | Hidden inputs change behaviour (environment variables) | xbase reads none. Check script: the word `env` is refused in library code. |
| T25 | Supply chain | No dependencies, no build script, no proc macros; `Cargo.lock` has one package; check script refuses any of them. |
| T26 | Memory unsafety | `#![forbid(unsafe_code)]`; check script refuses the word. |
| T27 | Error values that grow without bound | Caps on context frames, attributes and the chain walk (4.8). |
| T28 | A downstream library's bad error code breaks log parsers | Codes are validated in `Error::new` and replaced when invalid (4.4). |
| T29 | Stale secret bytes in memory | `Secret` wipes on drop (best effort, limits stated); no thread-local log buffers; random stack buffer zeroed. |
| T30 | Confusing a UUID or ULID with look-alike text | Strict parsers by default: fixed length, fixed hyphen places, no white space, no prefixes; lenient forms only by name. |

---

## 7. Edge-case catalogue

This is the test checklist. Each line is one or more tests. "→" gives the required result.

### 7.1 Errors (E)

1. `Error::new` with a static message → no string allocation; `message()` returns it unchanged.
2. `Error::new` with an empty message → allowed; `Display` prints the context frames, or an empty string with none.
3. Code `"xbase.hex.odd_length"` → valid. Codes `""`, `"x"`, `"X.y"`, `"x..y"`, `".x.y"`, `"x.y."`, `"x.1y"`, `"x.y z"`, `"x.y\n"`, `"x.é"`, a 65-byte code → each invalid: `code()` is `xbase.error.bad_code`, attribute `bad_code` holds the escaped text (cut at 64).
4. A 64-byte valid code → valid.
5. `context` called 32 times → all kept, printed outermost first. Called 33 and 1 000 times → 32 kept, `(N more)` in `Display`, memory does not grow.
6. `with_attr` 16 keys → kept. A 17th → dropped. Same key twice → the second value replaces the first.
7. `position()` when `position` is `U64` → `Some`; when it is `Str` or missing → `None`.
8. `with_source` twice → the second replaces the first.
9. A cause chain of 5 → `chain()` yields 6 items; `root_cause()` is the last.
10. A foreign error whose `source()` returns itself forever → `chain()` and `report()` stop after 32 steps.
11. `find_source::<std::io::Error>()` → finds it at any depth up to 32; `None` when absent.
12. Message, context or cause text containing `\n`, `\r`, ESC, U+202E, U+2028, U+0000, a lone `"` → `Display` and `Debug` output has no raw control or direction character; `message()` still returns the raw text.
13. `Debug` output → first line holds the display text, the code and the kind; one `caused by:` line per cause; attributes as `key=value`.
14. `Clone` → equal kind, code, message, contexts, attributes; the cause is shared.
15. `Error`, `ErrorKind`, `Attr`, `Report` are `Send + Sync`; `Error: 'static` (compile-time test).
16. `size_of::<Error>() == size_of::<usize>()`; `size_of::<Result<(), Error>>() == size_of::<usize>()`.
17. `From<io::Error>` for each mapped `io::ErrorKind` → the kind of 4.5; code `std.io`; `source()` is the `io::Error`.
18. `From<FromUtf8Error>` → the error text and its chain do not contain the bad bytes.
19. `?` on `io::Error`, `ParseIntError`, `Utf8Error`, `TryFromIntError`, `SystemTimeError`, `fmt::Error`, `TryReserveError` inside a function returning `xbase::Result` → compiles and maps as listed.
20. `.context("x")` on `Result<T, io::Error>` and on `Result<T, Error>` → both work; `Ok` values pass through untouched and `with_context`'s closure is not called.
21. `ErrorKind::as_str` → the 16 fixed strings; a table test pins them.
22. `echo("")` → `""`. `echo` of 120 characters → unchanged. 121 → cut to 120. 200 four-byte characters → 120 characters, cut on a character border. Control and direction characters → escaped.
23. Every xbase code in 4.4 → appears in the pinned table test; each passes `is_valid_code`.
24. `Box<dyn std::error::Error + Send + Sync>` from an `Error` → works (`?` into such a function).

### 7.2 `ct` and `Secret` (S)

1. `ct::eq(b"", b"")` → true.
2. Different lengths (`b"a"`, `b""`; 31 and 32 bytes) → false.
3. Equal slices of length 1, 16, 32, 1 000 000 → true.
4. Slices that differ only in the first byte, only in the last byte, only in one bit → false.
5. `Secret<Vec<u8>>`, `Secret<String>`, `Secret<[u8; 32]>`: `{:?}` and `{:#?}` → exactly `Secret([redacted])`.
6. A struct that derives `Debug` and holds a `Secret` → its debug text has `[redacted]` and not the value.
7. `Wipe` on a `Vec<u8>` with length 3 and capacity 64 → after `wipe`, the vector is empty and the same buffer (same pointer) read back through `resize` holds zeros for all 64 bytes.
8. `Wipe` on `String` → same; the string is empty after.
9. `Wipe` on an empty `Vec` or `String` (no buffer) → no effect, no panic.
10. `Wipe` on `[u8; N]` and on integers → zero.
11. `Secret::clone` → an independent secret; dropping one leaves the other intact.
12. `eq_ct` → equal for equal content, false for different content or length.
13. `Secret` as a log field → `[redacted]` in text and JSON, whatever the key.
14. Compile-fail checks listed as doc tests with `compile_fail`: `format!("{}", secret)`; `secret == secret`.

### 7.3 Hex (H)

1. `encode(b"")` → `""`; `decode("")` → empty.
2. RFC 4648 §10 base16 vectors, upper and lower (section 8.1).
3. All 256 byte values → `encode` then `decode` round-trips, both presets.
4. `decode("0")`, `"abc"` (odd length) → `xbase.hex.odd_length`.
5. `decode("zz")` → `invalid_char`, position 0. `decode("0g")` → position 1. `decode("00 00")` (5 bytes) → `odd_length`, because the length rule comes first. `decode("00  00")` (6 bytes) → `invalid_char`, position 2.
6. The characters just outside the ranges: `/`, `:`, `@`, `G`, `` ` ``, `g` → each invalid.
7. `decode("0x00")` → `invalid_char` position 1.
8. Non-ASCII: `"é0"` passed as `&str` (3 bytes → odd), `"éé"` (4 bytes) → `invalid_char` position 0; bytes `0xFF 0xFF` via `&[u8]` → `invalid_char`.
9. `ANY_CASE.decode("DeAdBeEf")` → ok. `LOWER.decode("DEAD")` → `invalid_char` position 0. `UPPER.decode("dead")` → `invalid_char`. `LOWER.decode("deaD")` → position 3.
10. `encode_into` with a buffer of exactly `2n` → ok; `2n − 1` → `buffer_too_small` with `needed` and `got`, buffer untouched; larger buffer → only the first `2n` bytes written, returned `&str` has length `2n`.
11. `decode_into` with exactly `n/2` → ok; too small → error; on `invalid_char` the whole buffer is zero.
12. `encoded_len(usize::MAX)` and `encoded_len(usize::MAX / 2 + 1)` → `too_long`. `encoded_len(usize::MAX / 2)` → ok.
13. `decoded_len(odd)` → error; `decoded_len(0)` → 0.
14. `display(&[])` → `""`; `display(&[0x0f, 0xa0])` → `0fa0`; with a width or fill in the format string → ignored, no panic.
15. 1 MiB of random bytes → round-trip.
16. Embedded NUL, CR, LF, tab, space → invalid.

### 7.4 Base64 (B)

1. RFC 4648 §10 vectors for `STANDARD`; the same without `=` for `STANDARD_NO_PAD`.
2. `[0xfb, 0xff, 0xfe]` → `"+//+"` standard, `"-__-"` URL-safe. `[0xff]` → `"/w=="` and `"_w=="`. `[0xff, 0xff]` → `"//8="`.
3. `decode("")` → empty, every preset.
4. Length mod 4 = 1 (`"Z"`, `"Zm9vY"`) → `invalid_length`, every preset and every padding mode.
5. `STANDARD.decode("Zg")`, `"Zm8"` → `invalid_padding` (missing). `STANDARD_NO_PAD.decode("Zg==")` → `invalid_padding` (forbidden).
6. `"Zg="` (one `=` where two are needed), `"Zg==="`, `"Zm8=="`, `"Zm9v="`, `"Zm9v===="`, `"="`, `"=="`, `"===="` → error (`invalid_padding` or `invalid_length` by the order rule; the tests pin which).
7. `=` in the middle: `"Zg==Zg=="`, `"Z=9v"`, `"=m9v"`, `"Zm=v"` → `invalid_char` with the position of the first wrong `=`. (Joined padded blocks are not accepted.)
8. Trailing bits: `"Zh=="`, `"Zm9="`, `"Zm9vYh=="`; unpadded `"Zh"`, `"Zm9"` → `trailing_bits`. For every 2-character and 3-character tail, exactly the canonical ones pass (exhaustive: 64² and 64³ cases against a reference in the test).
9. Wrong alphabet: `STANDARD.decode("-__-")` → `invalid_char` position 0; `URL_SAFE.decode("+//+")` → `invalid_char`.
10. White space anywhere (`"Zm9v\n"`, `" Zm9v"`, `"Zm 9v"`, `"Zm9v\r\n"`) → `invalid_char` by default. With `ignore_whitespace(true)`: space, tab, CR, LF are skipped anywhere, also inside or before padding (`"Zg =\n="` → `f`); vertical tab, form feed, U+00A0, U+2028 → still invalid. Input of only white space → empty. Length and padding rules apply to the text after white space is removed.
11. `Padding::Optional`: `"Zg"` and `"Zg=="` → `f`; `"Zg="` → error; `"Zm9v"` → ok.
12. All 256 byte values, at each position of the 4-character block → accepted exactly when in the alphabet (exhaustive, against a table built in the test).
13. Bytes ≥ 0x80, NUL, DEL → invalid, with the right position.
14. Round-trip for every length 0 to 300 with patterned and random data, all four presets.
15. `encoded_len`: 0→0, 1→4 (2 unpadded), 2→4 (3), 3→4, 4→8 (6); `usize::MAX` → `too_long`; the largest `n` that fits → ok.
16. `decoded_len_max(text_len)` → never less than the real decoded size for any valid text (property test); no overflow for `usize::MAX`.
17. `encode_into` / `decode_into`: exact buffer, one byte short, empty buffer with empty input (ok), larger buffer; buffer zeroed on decode error.
18. 64 MiB input → round-trip without failure (run as an ignored-by-default test if slow; the length arithmetic is covered by 15).
19. Input given as `&str`, `String`, `&[u8]`, `Vec<u8>`, `[u8; N]` → all compile and agree.
20. The error for a bad character never contains the character: decode a text holding the marker `0x01 'S' 'E' 'C'` and search the error's `Display`, `Debug` and attributes.

### 7.5 Base32 (C)

1. RFC 4648 §10 vectors for `STANDARD` and `HEX`, padded; the same without `=` for the no-pad presets.
2. Valid unpadded lengths mod 8: 0, 2, 4, 5, 7. Lengths mod 8 of 1, 3, 6 → `invalid_length`.
3. Padding counts: 1 byte → 6 `=`, 2 → 4, 3 → 3, 4 → 1, 5 → 0. Any other count (2, 5, 7, 8 `=`), or `=` followed by a symbol → error.
4. Trailing bits: `"MZ======"` (should be `"MY======"`), `"MZXR===="`; every final symbol for each of the four tail lengths, exhaustive → only canonical ones pass.
5. Lower case: `STANDARD.decode("mzxw6===")` → `invalid_char` position 0. With `ignore_case(true)` → `foo`. Mixed case with `ignore_case` → ok.
6. `STANDARD` rejects `0`, `1`, `8`, `9`; `HEX` rejects `W`, `X`, `Y`, `Z`; both reject `=` in the middle.
7. Crockford encode of the RFC inputs: `f`→`CR`, `fo`→`CSQG`, `foo`→`CSQPY`, `foob`→`CSQPYRG`, `fooba`→`CSQPYRK1`, `foobar`→`CSQPYRK1E8` (computed by mapping the RFC alphabet; to be confirmed by the implementation's own table test).
8. `CROCKFORD.decode`: lower case → ok; `I`, `i`, `L`, `l` → 1; `O`, `o` → 0; `U`, `u` → `invalid_char`; `-` → `invalid_char`; `=` → `invalid_char`.
9. `CROCKFORD_STRICT.decode`: lower case, `I`, `L`, `O` → `invalid_char`.
10. Crockford trailing bits and length rules → as the other alphabets.
11. White space rules → as base64 item 10.
12. All 256 byte values at each of the 8 block positions → accepted exactly when in the alphabet, for all three alphabets and both case modes.
13. Round-trip for every length 0 to 200, all six presets.
14. `encoded_len`: 0→0, 1→8 (2), 2→8 (4), 3→8 (5), 4→8 (7), 5→8 (8), 6→16 (10); overflow → `too_long`.
15. Buffer rules → as base64 item 17.

### 7.6 Random (R)

1. `fill(&mut [])` → `Ok(())` on every platform, and the source is not touched. (`ready()` is the call that tests the source.) The same holds for `bytes(0)`, `array::<0>()`, `token(0)`.
2. `fill` of 1, 16, 256, 257, 4 096 and 33 MiB bytes → `Ok`; the large one proves the loop over short reads.
3. `bytes(0)` → empty vector. `bytes(usize::MAX)` → `Err(xbase.alloc.failed)`, no abort.
4. `array::<0>()` → `Ok([])`; `array::<32>()` → `Ok`.
5. Two 32-byte draws → different (failure chance 2^-256). A 64-byte draw → not all zero.
6. `below(0)` → `empty_range`. `below(1)` → always 0. `below(2)`, `below(3)`, `below(u64::MAX)`, `below(1 << 63)`, `below((1 << 63) + 1)` → in range.
7. `between(5, 5)` → 5. `between(0, u64::MAX)` → ok. `between(7, 3)` → `empty_range`. `between(u64::MAX - 1, u64::MAX)` → one of the two.
8. `between_i64(i64::MIN, i64::MAX)` → ok. `(-1, 1)` → −1, 0 or 1. `(i64::MIN, i64::MIN)` → `i64::MIN`. `(1, -1)` → `empty_range`.
9. The accept rule with an injected byte source: for `end` = 3, bytes giving 3 are rejected and the next accepted; for every `end` from 1 to 2 000, feeding all values of the masked width gives each result the same number of times (exact uniformity, no statistics needed).
10. Rejection loop bound: an injected source that always gives a rejected value → `Err(xbase.internal)` after the documented number of tries, no hang.
11. `shuffle(&mut [])`, one item → unchanged, `Ok`. 2 items → both orders appear in 200 runs (failure chance 2^-199). 52 items → still a permutation (sorted result equals sorted input).
12. `shuffle` with an injected source that fails at step `k` → `Err`, and the slice is a permutation of the input.
13. `choose(&[])` → `Ok(None)`. One item → that item. Three items → each appears in 300 runs.
14. `f64()` → `0.0 <= x < 1.0`; with injected bits all ones → the largest value is `1 − 2^-53`, not 1.0.
15. `bool()` → both values appear in 200 runs.
16. `token(0)` → `""`. `token(32)` → 43 characters, all in `A-Za-z0-9-_`. `token_hex(16)` → 32 characters `0-9a-f`. `token(usize::MAX)` → `Err`, no abort.
17. Source checks (unit tests of the internal check function with real files): a regular file → refused; `/dev/null` (major 1, minor 3) → refused on Linux; a directory → refused; `/dev/urandom` → accepted; `/dev/random` accepted only for the seeding gate.
18. A missing path → `Err(xbase.random.unavailable)` with the `io::Error` as cause (internal function with an injected path).
19. A source that returns end of file (injected reader) → `Err(read_failed)`; the output buffer is all zero.
20. A source that returns `Interrupted` 5 times then data → `Ok`. `Interrupted` forever → `Err` after 1 024 tries.
21. A source that returns 1 byte per read → `Ok`, buffer full.
22. A source that fails after half the buffer → `Err`; buffer all zero.
23. Cached handle fails its check (injected) → dropped, reopened, call succeeds; if the reopen fails the check too → `Err(not_a_device)`.
24. 8 threads × 10 000 `u64()` calls → no error, no duplicates.
25. `ready()` twice → `Ok` both times; the seeding gate runs once (internal counter).
26. Poisoned handle lock (a test thread panics while holding it, test build only) → the next call still works.
27. On a non-Unix target (type-checked only): every function that needs the source returns `Err(xbase.random.unsupported)`.

### 7.7 UUID (U)

Generation:

1. `v4()` → version 4, variant `Rfc`; 1 000 IDs are distinct.
2. `v4_from_bytes([0; 16])` → `00000000-0000-4000-8000-000000000000`. `v4_from_bytes([0xff; 16])` → `ffffffff-ffff-4fff-bfff-ffffffffffff`.
3. `v7_from_parts(0, [0; 10])` → `00000000-0000-7000-8000-000000000000`. `v7_from_parts(0x017F22E279B0, …)` with `rand_a` `0xCC3` and `rand_b` `0x18C4DC0C0C07398F` → the RFC vector of 8.2.
4. `v7_from_parts(2^48 − 1, …)` → ok, time bytes `ffffffffffff`. `v7_from_parts(2^48, …)` → `xbase.clock.too_far`.
5. `v8_from_bytes` → only the 6 version and variant bits change.
6. `v7()` 10 000 times on one thread → strictly increasing, as bytes and as text; all version 7.
7. `v7()` from 8 threads × 5 000 → all distinct; the IDs each thread saw are increasing; the merged set sorted by value has no duplicate.
8. Generator with injected clock, same millisecond for 5 calls → counter goes up by 1; `rand_b` differs each time; time bytes equal.
9. Injected clock steps back by 1 ms, by 1 hour, to 0 → the stored time is kept, IDs keep increasing.
10. Injected clock equal for more calls than the counter has room (seed `0x7FF`: 2 049 calls) → the time field moves forward by 1 and IDs keep increasing.
11. Counter seed uses 11 bits: with injected random `[0xff, 0xff, …]` the first counter of a millisecond is `0x7FF`, not `0xFFF`.
12. Stored time at 2^48 − 1 and counter full → `Err(xbase.uuid.exhausted)`; the state is unchanged.
13. Clock before 1970 (injected) → `xbase.clock.before_epoch`. Clock past 2^48 − 1 → `xbase.clock.too_far`.
14. Clock exactly 0 on the first call → `Ok`, increasing after.
15. Random source failure (injected) → `Err`; the generator state is unchanged (the next good call does not skip or repeat).
16. Poisoned generator lock → recovered; next call works.

Parsing and text:

17. The RFC 9562 vectors of 8.2 → parse, and print back in lower case.
18. Upper, lower and mixed case → accepted; output lower case.
19. Length 0, 35, 37, 32 (no hyphens), 38 (braces), 45 (URN) → `parse`: `invalid_length`. `parse_lenient`: 32, 38 and 45 accepted when well formed.
20. Hyphens in wrong places (`0123456-789a…`), a hyphen replaced by another character, an extra hyphen replacing a digit → `invalid_format` (hyphen positions are checked before digits).
21. Non-hex digit at position `p` (`g`, `G`, space, `+`, NUL) → `invalid_char` with `position = p`.
22. Leading or trailing space, tab, newline → error (length or character), also in the lenient form.
23. Non-ASCII: a 36-**character** string with one 2-byte character (37 bytes) → `invalid_length`; a 36-byte string containing multi-byte characters → `invalid_char`; full-width digits → error. No panic at character borders.
24. Lenient: `urn:uuid:` prefix in any case → ok; `urn:uuid:` followed by the simple form → error; `{…}` → ok; `{…` or `…}` → `invalid_format`; `{urn:uuid:…}` → error; simple form with one hyphen → error.
25. `parse_bytes` with invalid UTF-8 → `invalid_char` (or length), no panic.
26. `from_slice` of length 0, 15, 17 → `invalid_length`; 16 → ok.
27. `FromStr`, `TryFrom<&str>` → same as `parse`.
28. `to_string` → 36 characters; `to_simple` → 32; `to_urn` → 45; `to_upper` → upper case; `encode_into` → the same text as `Display`. Each parses back (the simple and URN forms with `parse_lenient`).
29. `{:?}` → `Uuid(…)`. Format flags (width, fill, `#`) → documented and tested: `Display` honours width and alignment through `Formatter::pad`.

Inspection:

30. `NIL`: `is_nil`, version `None`, `version_number` 0, variant `Ncs`. `MAX`: `is_max`, version `None`, `version_number` 15, variant `Future`.
31. Variant from byte 8: `0x00–0x7f` → `Ncs`; `0x80–0xbf` → `Rfc`; `0xc0–0xdf` → `Microsoft`; `0xe0–0xff` → `Future` (all 256 values tested).
32. `version()` for nibbles 1 to 8 with variant `Rfc` → `Some`; nibbles 0 and 9 to 15 → `None`; any nibble with another variant → `None`.
33. `unix_millis()` on the v7 vector → 1 645 557 742 000. On the v1 and v6 vectors → 1 645 557 742 000. On v4, v8, nil, max → `None`.
34. v1 with ticks 0 (1582-10-15) → `unix_millis` −12 219 292 800 000. v1 with ticks giving a time 0.5 ms before 1970 → −1 (rounded down). Largest ticks (2^60 − 1) → no overflow.
35. `gregorian_ticks`, `clock_sequence`, `node` on the v1 and v6 vectors → `0x1EC9414C232AB00`, `0x33C8`, `9F:6B:DE:CE:D8:46`. On other versions → `None`.
36. `from_u128`/`to_u128` are big-endian: `from_u128(1)` prints `00000000-0000-0000-0000-000000000001`.
37. `Ord` → the same order as the byte arrays and as the lower-case text (property test on random pairs).
38. `Default` → `NIL`. `Hash` and `Eq` agree.

### 7.8 ULID (L)

1. `new()` → time within a few seconds of the clock; 1 000 IDs distinct; text is 26 characters of the alphabet, first character `0`–`7`.
2. `from_parts(0, 0)` → `00000000000000000000000000`. `from_parts(2^48 − 1, 2^80 − 1)` → `7ZZZZZZZZZZZZZZZZZZZZZZZZZ`.
3. `from_parts(2^48, 0)` → `xbase.clock.too_far`. `from_parts(0, 2^80)` → `xbase.ulid.invalid_parts`.
4. `from_parts(1469918176385, 0)` → text starts with `01ARYZ6S41`.
5. `01ARZ3NDEKTSV4RRFFQ69G5FAV` → parses; `unix_millis()` = 1 469 922 850 259; prints back the same.
6. Lower-case and mixed-case input → the same value; output upper case.
7. Length 0, 25, 27 → `invalid_length`. 26 bytes that include a multi-byte character → `invalid_char`. 26 characters that are more than 26 bytes → `invalid_length`.
8. First character `8`, `9`, `A`, `Z`, `z` with 25 valid characters after → `xbase.ulid.overflow`. `7ZZZZZZZZZZZZZZZZZZZZZZZZZ` → `MAX`. `80000000000000000000000000` → overflow.
9. `I`, `L`, `O`, `U` (either case) at any position → `parse`: `invalid_char` with the position. `parse_lenient`: `I`, `i`, `L`, `l` → 1; `O`, `o` → 0; `U`, `u` → `invalid_char`.
10. First character `O` or `I` in lenient mode → 0 or 1, accepted. First character `8` plus a bad character later → `invalid_char` (order rule).
11. Hyphen, space, `=`, NUL, bytes ≥ 0x80 → `invalid_char`.
12. All 256 byte values at one position → accepted exactly per the two tables.
13. `monotonic` generator, injected clock, same millisecond → each ID is the last plus exactly 1; the spec pair `01BX5ZZKBKACTAV9WEVGEMMVRZ` → `01BX5ZZKBKACTAV9WEVGEMMVS0` is reproduced by `next_from_parts`.
14. Clock steps back → the last time is kept and the random part goes up by 1.
15. Clock moves forward → new time, the injected random is used as is.
16. Random part at 2^80 − 1 and the same millisecond → `Err(xbase.ulid.exhausted)`; state unchanged; after the clock moves forward the next call works.
17. Carry across the 80 bits: random `0x…FFFF` (low 16 bits set) plus 1 → carries correctly; the time field is never touched by a carry.
18. `monotonic()` from 8 threads × 5 000 → all distinct, each thread's list increasing.
19. Clock before 1970, past 2^48 − 1 → the `xbase.clock.*` errors.
20. `Ord` matches text order (property test); `to_bytes` is big-endian; `Ulid → Uuid → Ulid` is the identity.
21. `encode_into` → the same as `Display`. `{:?}` → `Ulid(…)`.
22. `parse_bytes` with invalid UTF-8 → error, no panic.

### 7.9 Logging (G)

Levels and switching:

1. Fresh process: `level()` is `Off`, `enabled(Error)` is false, the macros write nothing and do not evaluate their arguments (an argument with a side effect proves it).
2. `Level` order: `Trace < Debug < Info < Warn < Error`. Filter `Warn` passes `Warn` and `Error` only. `Off` passes nothing.
3. `Level::from_str`: `"info"`, `"INFO"`, `"Info"` → ok; `"warning"`, `""`, `" info"`, a 1 MiB string → `xbase.log.invalid_level`. `LevelFilter::from_str("off")` → `Off`.
4. `set_logger` twice → the second replaces the first and the first is returned. `clear_logger` → `Off` behaviour again.
5. `set_level` while 8 threads log → no panic, no torn lines.
6. `set_logger` called from inside a sink's `write` → no deadlock.
7. `scoped`: records from this thread go to the scoped logger, records from another thread go to the global one; nested scopes restore in order; dropping guards out of order does not panic and leaves a sane state; after the last guard the fast level is the global level again.

Escaping and injection:

8. Message `"a\nb"` → one line; text has `a\nb` (backslash, n); JSON has `a\\nb` as JSON source, which a parser reads back as the two-line string.
9. Each of: CR, LF, tab, NUL, ESC, BEL, DEL, U+0085, U+009B, U+2028, U+2029, U+202E, U+2066, U+200B, U+FEFF, U+E0001 — in the message, in a string value, in a `Display` value, in a `Debug` value, in an error's message, in the target, in a key → the output line contains none of them raw; the line has exactly one `\n`, at its end.
10. `"` and `\` in message and values → escaped in both formats; JSON parses back to the original.
11. Message `done user=admin level=ERROR` → in text the whole message is inside one pair of quotes.
12. Text values: `abc`, `1.5`, `/a/b`, `a@b` → bare; empty string → `""`; `a b`, `a=b`, `a"b`, `é` → quoted.
13. Keys: `user id` → `user_id`; `a=b` → `a_b`; empty → `_`; `"é"` → `_` per byte or one `_` (the implementation picks one; the test pins it); a 100-byte key → cut to 64.
14. Reserved and duplicate keys: fields `level`, `msg`, `ts`, `target` → written as `level_2` and so on; the same key three times → `k`, `k_2`, `k_3`; a field literally named `k_2` after two `k` → still unique.
15. JSON: every produced line passes the test's JSON checker and has no duplicate key.
16. Non-BMP text (emoji) in a value → passed through as UTF-8 in both formats.

Values:

17. `i64::MIN`, `i64::MAX`, `u64::MAX`, `0`, `-0.0`, `0.1`, `1e300`, `5e-324`, `f64::MAX` → printed as in 5.7; JSON line still valid.
18. `NaN`, `inf`, `-inf` → JSON strings `"NaN"`, `"inf"`, `"-inf"`; text bare.
19. `bool`, `char`, `&str`, `String`, `Option::None` (`null`), `Option::Some`, `f32`, `usize` → accepted by the macros.
20. `Bytes(&[])` → `""`; `Bytes(&[0, 255])` → `00ff`; 10 000 bytes → cut at the value cap with the cut mark.
21. An `xbase::Error` with two causes as a field → text: messages joined by `": "`; JSON: object with `message`, `code`, `kind`, `causes` (two strings). A plain `io::Error` → object without code and kind. A cause loop → stops at 32.
22. A `Display` impl that returns `Err(fmt::Error)` → the value is whatever was written, then `[format error]`; the record is still written.
23. A `Display` impl that writes 1 GiB → stopped at the cap; memory stays bounded.
24. A `Display` impl that panics → the record is dropped, `stats().sink_panics` goes up by 1, the caller continues, the next record is written normally.
25. A `Display` impl that logs → the inner record is dropped, `reentrant_dropped` goes up; the outer record is written.

Redaction:

26. `Secret` under any key → `[redacted]`.
27. Keys `password`, `Password`, `user_password`, `API_KEY`, `x-authorization`, `session_id`, `refresh_token` → `[redacted]` by default, for every value type. `token_count` → also redacted (documented over-redaction).
28. `default_redaction(false)` → those keys print; `Secret` is still redacted.
29. `redact_keys(&["ssn"])` → `ssn` and `user_ssn` redacted, the default list still on.
30. A secret-looking string in the **message** → printed (documented: messages are not scanned).

Caps:

31. Message of 8 192 bytes → whole. 8 193 → cut with mark. A message of 4-byte characters → cut on a character border.
32. 64 fields → all written. 65 → 64 written and `fields_dropped=1`.
33. A record whose parts sum to more than 65 536 bytes → the line is at most the cap plus the mark and still ends in one `\n`; the JSON line is still valid JSON (the cut happens between fields, never inside a string's escape).
34. `max_value_bytes(0)` → every non-empty value is just the cut mark. `max_value_bytes(usize::MAX)` → clamped to 65 536.

Sinks and failure:

35. A writer that returns an error on every write → no panic, `write_errors` counts, the caller continues.
36. A writer that accepts 1 byte per `write` call → `write_all` completes the line.
37. A writer that panics → caught, counted; the sink's mutex is poisoned and the next record still gets written (poison recovered).
38. A custom `Sink` whose `write` returns `Err` → counted.
39. A custom `Sink` whose `write` logs → inner record dropped and counted; no deadlock.
40. 8 threads × 2 000 records into a `MemorySink` → 16 000 complete lines, none mixed.
41. `flush()` with no logger → nothing happens. `FlushGuard` drop → calls the sink's `flush` once. A `flush` that panics or errors → swallowed and counted.
42. `MemorySink` past 10 000 lines → the oldest are dropped.
43. Logging from a thread-local destructor at thread exit → no panic (the record may be dropped).
44. `Logger::log` used directly with an empty field slice, an empty message, an empty target → a well-formed line.

Timestamps:

45. The civil-date function, exact values: second 0 → `1970-01-01T00:00:00.000Z`; −1 ms → `1969-12-31T23:59:59.999Z`; 951 782 400 s → `2000-02-29T00:00:00.000Z`; 1 709 164 800 s → `2024-02-29T00:00:00.000Z`; 4 107 542 400 s → `2100-03-01T00:00:00.000Z` (2100 is not a leap year; the day before is `2100-02-28`); 253 402 300 799.999 s → `9999-12-31T23:59:59.999Z`; −62 167 219 200 s → `0000-01-01T00:00:00.000Z`.
46. One second past year 9999, one second before year 0, the largest and smallest `SystemTime` the platform allows → the clamped values; no panic, no overflow.
47. Every day from 1969-01-01 to 2101-01-01 → the function agrees with a slow, obviously correct day counter written in the test; every 400-year border from year 0 to 9999 is checked.
48. Milliseconds: 999 999 999 ns → `.999` (cut, not rounded up into the next second).
49. `timestamps(false)` → no `ts` field and no leading time.
50. `clock(fixed)` → the given time is printed.

Macros:

51. A trailing comma, no fields, 1 field, 20 fields → compile.
52. `target: "x"` form → the target is `x`. Default → the module path of the caller.
53. The macros work when called as `xbase::info!` with no `use`, from a module that has its own item named `log`, `Level` or `Field` (hygiene: all paths start with `$crate::`).
54. A value expression that borrows a temporary (`name = user.name()`) → compiles.
55. The message can be a `&str`, a `String`, `format_args!(..)`, or any `Display` value.

---

## 8. Test plan and check script

### 8.1 RFC 4648 §10 vectors (checked with Python's `base64`)

| Input | base64 | base32 | base32hex | base16 |
|---|---|---|---|---|
| `""` | `""` | `""` | `""` | `""` |
| `f` | `Zg==` | `MY======` | `CO======` | `66` |
| `fo` | `Zm8=` | `MZXQ====` | `CPNG====` | `666F` |
| `foo` | `Zm9v` | `MZXW6===` | `CPNMU===` | `666F6F` |
| `foob` | `Zm9vYg==` | `MZXW6YQ=` | `CPNMUOG=` | `666F6F62` |
| `fooba` | `Zm9vYmE=` | `MZXW6YTB` | `CPNMUOJ1` | `666F6F6261` |
| `foobar` | `Zm9vYmFy` | `MZXW6YTBOI======` | `CPNMUOJ1E8======` | `666F6F626172` |

More, also checked: bytes `00 01 … 0e` → base64 `AAECAwQFBgcICQoLDA0O`; `fb ff fe` → `+//+` and `-__-`; `ff ff` → `//8=`; `ff` → `_w==` (URL-safe).

### 8.2 RFC 9562 vectors

Checked here for internal consistency (version, variant, timestamps, v3 and v5 values recomputed with Python's `uuid`). The hex strings themselves are from memory of the RFC and are marked **to verify against the RFC text** before release.

| Source | UUID | Facts to assert |
|---|---|---|
| A.1, v1 | `C232AB00-9414-11EC-B3C8-9F6BDECED846` | version 1; ticks `0x1EC9414C232AB00`; clock sequence `0x33C8`; node `9F6BDECED846`; Unix time 1 645 557 742 000 ms (2022-02-22T19:22:22Z) |
| A.2, v3 | `5df41881-3aed-3515-88a7-2f4a814cf09e` | version 3 (DNS namespace, `www.example.com`; recomputed) |
| A.3, v4 | `919108f7-52d1-4320-9bac-f847db4148a8` | version 4 |
| A.4, v5 | `2ed6657d-e927-568b-95e1-2665a8aea6a2` | version 5 (recomputed) |
| A.5, v6 | `1EC9414C-232A-6B00-B3C8-9F6BDECED846` | version 6; same ticks, clock sequence and node as A.1 |
| A.6, v7 | `017F22E2-79B0-7CC3-98C4-DC0C0C07398F` | version 7; `unix_ts_ms` `0x017F22E279B0` = 1 645 557 742 000; `rand_a` `0xCC3`; `rand_b` `0x18C4DC0C0C07398F` |
| B.1, v8 | `2489E9AD-2EE2-8E00-8EC9-32D5F69181C0` | version 8 |
| B.2, v8 | `5c146b14-3c52-8afd-938a-375d0df1fbf6` | version 8 |
| 5.9 | `00000000-0000-0000-0000-000000000000` | nil |
| 5.10 | `FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF` | max |

All ten have variant `Rfc` except nil and max.

### 8.3 ULID vectors

| Vector | Fact | Status |
|---|---|---|
| `01ARZ3NDEKTSV4RRFFQ69G5FAV` | the spec's example; value `0x01563E3AB5D3D6764C61EFB99302BD5B`; time 1 469 922 850 259 ms (2016-07-30T23:54:10.259Z) | computed here |
| time 1 469 918 176 385 | the 10 time characters are `01ARYZ6S41` | computed here; the same pair is used by the reference implementation's tests (to verify) |
| `7ZZZZZZZZZZZZZZZZZZZZZZZZZ` | 2^128 − 1, the largest ULID | computed here |
| `80000000000000000000000000` | 2^128; must be an overflow error | computed here |
| `7ZZZZZZZZZ` as time | 2^48 − 1 = 281 474 976 710 655 ms = 10889-08-02T05:31:50.655Z | computed here |
| `01BX5ZZKBKACTAV9WEVGEMMVRZ` then `01BX5ZZKBKACTAV9WEVGEMMVS0` | the spec's monotonic example: second = first + 1 | computed here; strings from memory of the spec (to verify) |
| Alphabet | `0123456789ABCDEFGHJKMNPQRSTVWXYZ` | |

### 8.4 Property-style tests with no dependencies

`tests/common/mod.rs` holds a SplitMix64 generator with a fixed seed (as xtime does), plus helpers: random byte strings with lengths weighted toward 0 to 64 and block borders, text mutators (flip a bit, delete, insert, repeat, swap case, add padding, add white space, cut inside a multi-byte character), and a tiny JSON checker for the log tests. This generator is test code only; it is not the library's random source.

Properties (each run for a fixed number of cases, 10 000 unless noted):

1. Encodings: `decode(encode(x)) == x`, all presets.
2. Encodings, canonical: for random and mutated text `t`, if a strict preset's `decode(t)` is `Ok(b)` then `encode(b) == t`.
3. Encodings: `encode_into` and `encode` agree; `decode_into` and `decode` agree; the length functions match the real lengths.
4. Encodings: the arithmetic value mapping equals a plain table for all 256 bytes (exhaustive).
5. UUID and ULID: `parse(to_string(x)) == x`; order of values equals order of text.
6. UUID and ULID parsers on mutated valid text and on random bytes: never panic; `Ok` only for well-formed text.
7. Generators with random clock sequences (forward, equal, backward, at the limits): output strictly increasing until an error, and the error is one of the documented ones.
8. `below` and `between` with the test generator as byte source: result always in range.
9. Log: for random records (random strings with hostile characters, random field counts and types), every text line has one `\n` and no raw character of the escape set; every JSON line passes the checker and decodes back to the same message and string values (when no cap was hit).
10. Errors: random messages and contexts → `Display` is one line with no raw control character.
11. `ct::eq(a, b) == (a == b)` for random pairs, including pairs that differ in one bit.
12. Never-panic: every public function that takes text, bytes or numbers is called with empty, huge (1 MiB), non-UTF-8, and boundary inputs (`tests/never_panic.rs`; one entry per public function, and a list test that fails when a public function has no entry).

### 8.5 Statistical checks that cannot flake

The suite must never fail by chance. So randomness tests use bounds whose failure chance is below 2^-100, and they test for *broken*, not for *good*:

- Two 32-byte draws differ; a 64-byte draw is not all zero; not all bytes equal.
- 1 MiB of bytes: every one of the 256 values appears between 3 000 and 5 200 times (expected 4 096, standard deviation about 64; the bounds are more than 15 deviations away).
- 1 MiB: the count of one-bits is within 0.5% of half.
- `below(6)` × 60 000: each face between 9 000 and 11 000 (expected 10 000, deviation about 91).
- `shuffle` of 4 items × 24 000: each of the 24 orders appears between 700 and 1 300 times (expected 1 000, deviation about 31).
- v4 and v7 `rand_b`, ULID random part: over 10 000 IDs, every bit position is set between 4 000 and 6 000 times.

Exact uniformity of `below` is proven separately by the injected-source test (7.6 item 9), which has no chance element at all.

### 8.6 `tools/check.sh`

Modelled on xtime's script: same structure, same `library_code` and `test_module_errors` functions, same options (`--release`, `--no-cargo`, `--verbose`, `--allow-missing-tools`), same closing lines, and a `check-selftest.sh` that applies each known way around a rule to a copy of the sources and requires a failure.

| Group | Check |
|---|---|
| cargo | `cargo build`; `cargo test`; `cargo doc` with `RUSTDOCFLAGS="-D warnings"`; `cargo clippy --all-targets -- -D warnings`; `cargo fmt --check`. |
| MSRV | `cargo +1.85.0 build` and `cargo +1.85.0 test` when that toolchain is installed; otherwise "NOT RUN" (a failure with `--release`). |
| other targets | `cargo check --target` for `x86_64-pc-windows-msvc`, `aarch64-apple-darwin`, `wasm32-unknown-unknown` when installed; otherwise "NOT RUN". Type check only; says so in its output. |
| dependencies | `Cargo.lock` lists one package. `Cargo.toml` has no `dependencies` word, no `target`, `patch`, `replace`, `workspace`, `lints` or `features` table, no `build`, `links`, `proc-macro` key. No `build.rs`. No `.cargo/config*`, `clippy.toml`, `rustfmt.toml`. |
| licence | Every `.rs` file under `src/`, `tests/` and `tools/` starts with the three MPL-2.0 header lines, byte for byte. |
| forbidden words in library code | `unsafe`; `unwrap`, `unwrap_unchecked`; `expect`, `expect_err`; `todo`; `unimplemented`; `unreachable`; `assert`, `debug_assert` and their `_eq`/`_ne` forms; `process`, `exit`, `abort`; `include`, `include_str`, `include_bytes`; `env`; `println`, `eprintln`, `print`, `eprint`, `dbg`; `sleep`; `static mut`; `RandomState`, `DefaultHasher`; `net`. |
| words allowed in one place | `panic` (and `catch_unwind`, `resume_unwind`): only `src/log/guard.rs`, and there only as `catch_unwind` and `AssertUnwindSafe`. `fs`: only `src/random/os_unix.rs`. `SystemTime`: only `src/util/clock.rs` and `src/log/`. `black_box`: only `src/ct.rs`, `src/secret.rs`. `stderr`, `stdout`: only `src/log/text.rs`, `src/log/json.rs`. `Instant`: nowhere. |
| crate attributes | `src/lib.rs` carries `#![forbid(unsafe_code)]`, `#![deny(missing_docs, rust_2018_idioms, unused_must_use)]` and exactly one `#![cfg_attr(not(test), deny(...))]` block naming: `clippy::unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `unreachable`, `indexing_slicing`, `string_slice`, `cast_possible_truncation`, `cast_sign_loss`, `cast_possible_wrap`, `arithmetic_side_effects`. |
| lint allowances | Every `allow`/`expect` naming a clippy lint is listed with path and count in `tools/clippy-allow.txt`; each `arithmetic_side_effects` allowance has a `// Range proof:` comment above it. Target: an empty list. The codecs use `wrapping_*` and `checked_*` calls, which the lint accepts. |
| layering | The table of 2.2 as `layer_of`; any reference that is not strictly downward **fails**. No file outside `src/log/` names `crate::log`. |
| test module shape | As xtime: `#[cfg(test)] mod … { }` at the end of the file, nothing after it, no `rustfmt::skip`. |
| stubs | Count of `util::stub()` calls and `// STUB` marks; reported, and a failure with `--release`. |
| self-test | With `--release`: `tools/check-selftest.sh`. |

Indexing, slicing, casts and arithmetic cannot be found by a text search; clippy finds them, and the script makes sure clippy is really asked (the verbatim `deny` block and the allowance list), exactly as in xtime.

---

## 9. Platform statement

To be copied, in these words, into the README, the crate docs and the changelog.

**2026.11.0 is tested on Linux only** (x86-64, glibc, kernel 6.18 on the build machine).

| Platform | Errors, encodings, `Secret`, `ct`, UUID and ULID parsing and `*_from_parts` | Logging | OS random; `Uuid::v4`, `Uuid::v7`, `Ulid::new`, `Ulid::monotonic`, `random::*` | Status |
|---|---|---|---|---|
| Linux, Android | works | works | works: `/dev/urandom`, checked as character device 1:9; `/dev/random` read once for seeding | **Linux: tested.** Android: same code, not tested. Kernels before 5.6: the first call may wait for entropy; not tested. Only x86-64 was run; the device-number check is the same on all Linux architectures by kernel design, but was not run elsewhere. |
| macOS, iOS, FreeBSD, OpenBSD, NetBSD, other Unix | works by design | works by design | by design: `/dev/urandom`, checked as a character device (device numbers are not checked, they differ by system); no seeding gate (these systems block until seeded, or seed at boot) | **Not tested.** Type-checked for `aarch64-apple-darwin`. |
| Windows | works by design | works by design (stderr, stdout, any `Write`) | **Not supported: every call returns `Err` with code `xbase.random.unsupported`.** It fails closed; nothing weaker is used. IDs can be built from caller-supplied bytes. | **Not tested.** Type-checked for `x86_64-pc-windows-msvc`. |
| wasm32 (`unknown-unknown`, WASI), other non-Unix | pure code works by design | `SystemTime::now` may be unavailable or panic inside std on `wasm32-unknown-unknown`; logging with `timestamps(false)` avoids the clock, generators with `next_from_parts` avoid it too | not supported: `Err(xbase.random.unsupported)` | **Not tested, not a target of this release.** Type-checked only. |

Notes:

- "Works by design" means the code has no platform-specific part there and compiles for the target; no test run stands behind it.
- The one known place where std itself may panic outside xbase's control is `SystemTime::now()` on targets without a clock (`wasm32-unknown-unknown`). The no-panic promise is made for Linux, macOS and Windows.
- Windows random support needs a decision outside this release (open question 12.4).

---

## 10. Work packages

Rules, as in xtime's plan: each agent works in its own git worktree, edits only its own files, and reports any change it needed elsewhere. No two packages own the same file. Work runs in waves; each wave builds on merged code.

### 10.1 Waves

| Wave | Packages (parallel inside a wave) | Why this order |
|---|---|---|
| 0 | **F0 Foundation** (one agent) | Everything compiles against it. |
| 1 | **E1 Hex and Base64**, **E2 Base32**, **R1 Random**, **G1 Log core**, **G2 Log sinks** | Need only the foundation. |
| 2 | **U1 UUID**, **U2 ULID and tokens** | Need random and the encodings as real code. |
| 3 | **H1 Hardening tests and docs**, **S1 Security review** (a fresh agent that did not build anything) | Need the whole crate. |
| 4 | Orchestrator: final review, fixes, release checks | |

After each wave: merge, `tools/check.sh`, review, fix.

### 10.2 Signatures frozen by F0

F0 creates **every** file of section 2.1 with every public item of section 3 declared, documented and, where not F0's own, stubbed (`util::stub()` returns `Err(Error::internal("xbase.internal", "not implemented"))`; infallible stubs carry a `// STUB` comment). After F0 merges, these do not change without the orchestrator:

- All of `error` (public API of 3.1, complete and working).
- `limits.rs`: every constant named in this document.
- `util::escape`: `pub(crate) fn is_unsafe_char(c: char) -> bool`; `pub(crate) fn write_text_escaped(out: &mut impl fmt::Write, s: &str) -> fmt::Result`; `pub(crate) fn write_json_escaped(out: &mut impl fmt::Write, s: &str) -> fmt::Result`.
- `util::civil`: `pub(crate) fn civil_from_days(days: i64) -> (i64, u8, u8)`; `pub(crate) fn rfc3339_millis(time: SystemTime) -> [u8; 24]`.
- `util::clock`: `pub(crate) fn unix_millis() -> Result<u64>` (errors `xbase.clock.*`); `pub(crate) const MAX_UNIX_MILLIS: u64`.
- `util::alphabet`: `pub(crate) const CROCKFORD: &[u8; 32]`; `pub(crate) const HEX_LOWER: &[u8; 16]`, `HEX_UPPER`; `pub(crate) fn crockford_value(byte: u8, lenient: bool) -> Option<u8>`; `pub(crate) fn hex_value(byte: u8) -> Option<u8>` (plain versions, for IDs, which are not secrets).
- `util::alloc`: `pub(crate) fn vec_with_capacity(n: usize) -> Result<Vec<u8>>`; `pub(crate) fn string_with_capacity(n: usize) -> Result<String>`.
- `ct::eq`, `Secret`, `Wipe`, `Padding` (complete and working).
- `Logger::log` → guard → `Sink::write` dispatch in its simplest working form (G1 then owns and completes it), so that G2 can test sinks in its own worktree.
- `random::fill(buf: &mut [u8]) -> Result<()>` and the rest of 3.4 as signatures.
- `hex`, `base64`, `base32`: every signature of 3.3.
- `log`: every signature of 3.7, in particular `Record` (with its `pub(crate)` constructor), `Field`, `Value`, `ToValue`, `Sink`, `Logger::new`, and the internal seam between G1 and G2: `pub(crate) struct LineOptions { timestamps, clock, redact, max_value_bytes }` and `Sink::write(&self, &Record)`.
- The internal seams for injected clocks and bytes: `UuidV7Generator::next_from_parts`, `UlidGenerator::next_from_parts` (public, so tests need nothing private).

### 10.3 Packages

**F0 Foundation.** Wave 0.
- Owns: `Cargo.toml`, `.gitignore`, `src/lib.rs`, `src/limits.rs`, `src/error/*`, `src/util/*`, `src/ct.rs`, `src/secret.rs`, `src/padding.rs`, `tools/check.sh`, `tools/check-selftest.sh`, `tools/clippy-allow.txt`, `tests/common/mod.rs`, `tests/error.rs`, `tests/error_codes.rs`, `tests/secret.rs`, `tests/util_civil.rs`, `docs/plan/foundation-notes.md`. Creates all other source files as stubs (their owners then take them over).
- Delivers: the full error module; limits; escape, civil date, clock, alphabets, allocation helpers; `ct::eq`; `Secret` and `Wipe`; the crate attributes and the clippy `deny` block; the check script and its self-test; the test generator and JSON checker in `tests/common`.
- Tests: catalogue 7.1 and 7.2; timestamp items 45 to 48 of 7.9 (they test `util::civil`); escape set tests; the code table.
- Depends on: nothing.
- Accept: build, test, doc, clippy, fmt pass; `tools/check.sh` passes with stubs reported; `cargo +1.85.0 test` passes; the three target type checks pass.

**E1 Hex and Base64.** Wave 1.
- Owns: `src/hex.rs`, `src/base64.rs`, `tests/hex.rs`, `tests/base64.rs`, `tests/encoding_props.rs`.
- Delivers: 3.3 for hex and base64 with the rules of 5.5 and 5.6.
- Tests: catalogue 7.3 and 7.4; vectors 8.1; properties 1 to 4 of 8.4 for its codecs.
- Depends on: F0.

**E2 Base32.** Wave 1.
- Owns: `src/base32.rs`, `tests/base32.rs`, `tests/base32_props.rs`.
- Delivers: 3.3 for base32, base32hex and Crockford.
- Tests: catalogue 7.5; vectors 8.1; properties 1 to 4 for its codec.
- Depends on: F0. (`Padding` lives in F0's `src/padding.rs`, so base32 and base64 do not use each other.)

**R1 Random.** Wave 1.
- Owns: `src/random/mod.rs`, `os.rs`, `os_unix.rs`, `os_unsupported.rs`, `uniform.rs`, `seq.rs`, `tests/random.rs`, `tests/random_stats.rs`.
- Delivers: 3.4 except `token` and `token_hex`; the design of 5.1 and 5.2. The reading code is written against a small private trait so tests can inject readers and handles.
- Tests: catalogue 7.6 except item 16; statistics 8.5.
- Depends on: F0.

**G1 Log core.** Wave 1.
- Owns: `src/log/mod.rs`, `level.rs`, `value.rs`, `record.rs`, `logger.rs`, `global.rs`, `scope.rs`, `guard.rs`, `macros.rs`, `tests/log_core.rs`, `tests/log_global.rs`, `tests/log_macros.rs`.
- Delivers: levels, values, records, `Logger`, the global and scoped logger, the re-entrancy and panic guard, counters, flush, the macros.
- Tests: catalogue 7.9 items 1 to 7, 19, 24, 25, 38, 39, 41, 43, 44, 51 to 55. Tests use a small sink defined in the test file, so they do not need G2. Tests that touch the global logger live in `tests/log_global.rs` and run one at a time behind a test-local mutex.
- Depends on: F0.

**G2 Log sinks.** Wave 1.
- Owns: `src/log/line.rs`, `redact.rs`, `text.rs`, `json.rs`, `memory.rs`, `tests/log_text.rs`, `tests/log_json.rs`, `tests/log_redact.rs`, `tests/log_caps.rs`.
- Delivers: the line builder with caps and key rules, redaction, `TextSink`, `JsonSink`, `MemorySink`.
- Tests: catalogue 7.9 items 8 to 18, 20 to 23, 26 to 37, 40, 42, 49, 50; property 9. Tests build `Record`s through `Logger::log` with a `MemorySink`; the dispatch path they need (`Logger::log` calling `Sink::write`) is the one piece of G1 that F0 implements for real instead of stubbing.
- Depends on: F0.

**U1 UUID.** Wave 2.
- Owns: `src/uuid/*`, `tests/uuid.rs`, `tests/uuid_v7.rs`, `tests/uuid_props.rs`.
- Delivers: 3.5 with the design of 5.3.
- Tests: catalogue 7.7; vectors 8.2; properties 5 to 7.
- Depends on: F0, R1, E1 (hex).

**U2 ULID and tokens.** Wave 2.
- Owns: `src/ulid/*`, `src/random/token.rs`, `tests/ulid.rs`, `tests/ulid_props.rs`, `tests/random_token.rs`.
- Delivers: 3.6 with the design of 5.4; `random::token` and `token_hex`. (The token functions sit here because they need both the random source and the codecs as merged code, and this is the smaller wave-2 package.)
- Tests: catalogue 7.8 and 7.6 item 16; vectors 8.3; properties 5 to 7.
- Depends on: F0, R1, E1.

**H1 Hardening tests and docs.** Wave 3.
- Owns: `tests/never_panic.rs`, `tests/api_surface.rs` (a list of every public item; fails when the surface changes without the list), `tests/send_sync.rs`, `tests/no_leak.rs` (marker-byte test of 4.7), `tests/readme.rs` (the README examples, compared with the README as xtime does), `README.md`, `CHANGELOG.md`, `docs/security.md`.
- Delivers: the cross-module tests, the user documents with the platform statement of section 9 and the promises and limits of 5.6 and 5.9.
- Depends on: everything.

**S1 Security review.** Wave 3.
- Owns: `docs/security-review.md` only.
- Delivers: an audit against section 6, attempts to break each promise (including reading the release-build machine code of `ct::eq` and one codec to report whether it is branch-free on this compiler), and a list of findings. The orchestrator has each confirmed finding fixed by the owning package's files and re-tested.
- Depends on: everything.

---

## 11. Definition of done

1. Every public item of section 3 has a real body. Stub count is 0.
2. `tools/check.sh --release` passes with nothing "NOT RUN": build, tests, docs (warnings denied), clippy (warnings denied), fmt, MSRV 1.85.0 build and test, the three target type checks, and every rule check, including the self-test.
3. `Cargo.lock` lists one package. No `build.rs`. No `unsafe`. `tools/clippy-allow.txt` is empty or every line is reviewed.
4. Every numbered item of section 7 has at least one test that names it (a comment `// E12`, `// B8`, …), and a script line in `check.sh` counts that each ID from the catalogue appears in `tests/` or in a unit test.
5. Every vector of section 8.1 to 8.3 is in a test. Vectors marked "to verify" have been compared with the RFC or spec text, or the release notes say which could not be.
6. Every public function has a doc comment with an example that runs as a doc test, and an entry in `tests/never_panic.rs`.
7. The security review is done, and every confirmed finding is fixed or listed as an accepted limit in `docs/security.md`.
8. README, crate docs and changelog carry the platform statement of section 9 unchanged in meaning, and the limits of constant time and of wiping in the words of 5.6 and 5.9.
9. Version is `2026.11.0` (or the month of release), with the CalVer rule stated in the changelog as in xtime.
10. The orchestrator has reviewed every package and the whole.

---

## 12. Open questions, each with a recommended answer

**12.1 Should `encode` return `Result<String>` or `String`?**
Recommended: **`Result<String>`.** A plain `String` would have to panic ("capacity overflow") for inputs whose encoded size passes `isize::MAX`, which is reachable on 32-bit targets, and would abort instead of returning an error when memory runs out. The rule "no panics for any input" decides it. The cost is a `?` at each call; `hex::display` covers the common "print some bytes" case without one. If the owner later prefers comfort, an infallible `encode_array::<N>` for fixed sizes can be added without breaking anything.

**12.2 Linux: what if `/dev/urandom` exists but `/dev/random` does not (seeding gate cannot run)?**
Recommended: **fail closed** (`xbase.random.unavailable`), as designed. Normal systems and containers have both devices. A sandbox with only `/dev/urandom` is rare, and security is the first priority. The risk is a support question from such a sandbox; the error message says exactly what is missing. The alternative (go on without the gate) is one line to change if the owner wants it.

**12.3 Logging default: off, or warnings to stderr?**
Recommended: **off.** Family libraries will log through xbase; they must not write to a program's stderr unasked (it would break `xterminal` screens and CLI output). One line (`xbase::log::init(LevelFilter::Info)`) turns it on.

**12.4 Windows random numbers.**
Recommended for this release: **unsupported, returns `Err`**, as designed. For a later release the owner must choose between (a) keeping it so, (b) allowing one audited `unsafe` FFI call to `ProcessPrng` in xbase, which breaks the "no unsafe" rule, or (c) waiting for `std::random` to become stable and raising the MSRV. Recommended later answer: (c), and until then (a).

**12.5 Should errors capture a backtrace or a source location?**
Recommended: **no, not in this release.** `Backtrace::capture` reads environment variables (a hidden input), costs time, and prints file paths. A `#[track_caller]` location is cheap but also puts source paths into error output. Context frames give the "where" in words. Can be added later without breaking the API.

**12.6 Should a `Logger` carry bound fields (`logger.with("request_id", id)`)?**
Recommended: **not in this release.** It needs owned values and a rule for clashes with per-record fields. The record API (`Field`, `Value`) is designed so that it can be added later. If `xwire` needs request IDs in every line before then, it can pass them as fields.

**12.7 Should `hex::decode` accept both cases by default?**
Recommended: **yes** (as designed), with `hex::LOWER` and `hex::UPPER` for callers that need one spelling. A hex decoder that refuses `DEADBEEF` or `deadbeef` would surprise every user, and hex text is rarely what gets signed.

**12.8 Should the key-based log redaction be on by default, and match by "contains"?**
Recommended: **yes to both.** It sometimes hides a harmless value (`token_count`); that is the safe direction, and `default_redaction(false)` exists.

**12.9 Should `Uuid::v7()` be the monotonic generator, or a stateless one?**
Recommended: **monotonic** (as designed). RFC 9562 recommends monotonic output for v7, and it is what users expect for database keys. The stateless form is `v7_from_parts`.

**12.10 Should the 1.85.0 toolchain and the three extra targets be required on the release machine?**
Recommended: **yes for `--release`** (a missing one is a failure there), optional for day-to-day runs. Both were installable on the build machine. Without the MSRV run, a use of a newer std function (for example `as_chunks`, 1.88, or `let` chains, 1.88) would slip through, because the default toolchain is 1.97.

**12.11 Is a `Padding::Optional` decode mode acceptable at all?**
Recommended: **yes, as an explicit option only.** Real data (JWT parts, tokens from other systems) comes both ways. It is off in every preset.

**12.12 Version number.**
Recommended: `2026.11.0` if released in November 2026, otherwise the release month; first release of the family's CalVer line for xbase, same rule text as xtime's changelog.

---

## Things that could not be verified here

- Behaviour on macOS, Windows, BSD and wasm (no machines; type checks only).
- Behaviour of the `/dev/random` one-byte read on Linux kernels before 5.6, and at real early boot.
- The device-number check on Linux architectures other than x86-64.
- The exact strings of the RFC 9562 appendix vectors and of the ULID spec's monotonic example (written from memory; their internal facts were recomputed and agree, but the text should be compared with the documents).
- That the arithmetic codecs and `ct::eq` compile to branch-free machine code on the release compiler (task of the security review; and it can never be a guarantee, see 5.6).
- Clippy on the 1.85.0 toolchain (the component was not installed; clippy runs on 1.97 and reads `rust-version` from `Cargo.toml`).
