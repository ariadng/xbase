# Edge-case catalogue: the items added after the proposal

The edge-case catalogue is section 7 of [`proposal.md`](proposal.md): 231 numbered items, each a concrete input and the required result. The proposal is not edited after the fact. This file lists every item that was added later, while the library was built, reviewed and audited.

`tools/check.sh` reads the IDs from both files. Every ID must be named in a test, in a comment that starts with the ID (`// G83`). With `--release` an ID without such a test is a failure.

How to add an item: give it the next free number of its list, add a row here, and write the test with the ID comment. A row is a line of a table whose first cell is the ID.

Where a rule of the proposal's own items changed, that is recorded in [`deviations.md`](deviations.md), section 7. The rules below are the ones the code follows today.

## Contents

1. Errors (E)
2. `ct` and `Secret` (S)
3. Base32 (C)
4. Random (R)
5. UUID (U)
6. ULID (L)
7. Logging (G)
8. Numbers that were proposed twice

---

## 1. Errors (E)

| ID | Input | Required result | Added by |
|---|---|---|---|
| E25 | A std error whose `Display` returns an error, converted with `?`; a std error whose text is longer than 8 192 bytes | No panic. The message is what was written, then `<display failed>`. The text is cut at 8 192 bytes with `…<cut>`. | wave 1 fixes |
| E26 | The report of an error whose cause's `Display` returns an error | The report does not fail; the causes after it are printed. | wave 1 fixes |
| E27 | A chain built by 1 000 000 calls of `with_source(error)`: drop, clone, `Display`, report, `chain`, `root_cause`, `find_source`, on a thread with a small stack | No stack overflow. At most 1 024 causes are kept; the report says `(N causes dropped)`. | wave 1 fixes |
| E28 | A message with `[`, `]`, `=` or a leading `"`; attribute keys with other characters | The report cannot be forged: such a text is quoted, attribute keys are cleaned. A line of random data reads back as what it is. | wave 1 fixes |
| E29 | A converted std error, printed as a report | Its text is printed once. A cause set by hand is always printed. | wave 1 fixes |
| E30 | Empty context frames | Printed as they are (`": : m"`). | wave 1 fixes |
| E31 | A sweep of scalar values through `Display`, `Debug`, the report and `echo` | No character of the escape set is in any of them raw. | wave 1 fixes |
| E32 | An error with a cause whose `Display` **panics**: `to_string()`, `report()`, `{:?}`, `Error::from(io::Error::other(..))`, and the same error as a log field | `to_string()` prints no cause and does not panic. `report()`, `{:?}` and the conversion let the panic pass to the caller, as documented: xbase never turns an `Err` into a panic, and a panic raised in foreign code is the caller's. The log call catches it: the call returns, the record is lost and counted in `sink_panics`, the next record is written. | edge-case audit, D3 |
| E33 | `format!("{:>20}", error)`, `{:<20}`, `{:^20}`, `{:.2}`; the same for `ErrorKind` and for a report | Width and precision are ignored: `msg`, `not_found`. | edge-case audit |
| E34 | A `String` of 1 000 000 bytes as the message | Kept whole: `Display` gives 1 000 000 bytes. The message is the caller's own text and has no cap. | edge-case audit |
| E35 | `echo` of 120 line feeds; of 121; of 500 times U+10FFFF | The cap counts characters of input: 240 characters out, the same for 121, and 1 200 bytes for the third. | edge-case audit |
| E36 | A chain built by 1 000 000 wraps through `Box<Error>`, through `Arc<Error>`, through `Arc<dyn Error + Send + Sync>`, through `Error::from(io::Error::other(error))` and through `with_source(io::Error::other(error))`, on a thread with a small stack | No stack overflow. The inner error is taken out of the wrapper and is the direct cause, so the cap of 1 024 causes and the drop without recursion hold. `source()` gives the `Error`, not the wrapper. An `Arc` that is held elsewhere gives a clone as the cause. An `io::Error` without such a payload, and every other foreign type, is stored as given. | security review, S1 |

## 2. `ct` and `Secret` (S)

| ID | Input | Required result | Added by |
|---|---|---|---|
| S15 | `Wipe::wipe` on a `String` and a `Vec<u8>` with room behind their length, on a `Box<[u8]>` and an array; the buffer is read through `/proc/self/mem` while the test still owns it (Linux) | Every byte of the full capacity is zero after the call; the buffer did not move. A vector that is only cleared still shows its bytes, so the way of reading sees what it should. Where `/proc/self/mem` cannot be read the test says so and checks nothing. | edge-case audit |

## 3. Base32 (C)

| ID | Input | Required result | Added by |
|---|---|---|---|
| C16 | `CROCKFORD.decode_padding(Optional).decode("M0======")`, `CROCKFORD.decode_padding(Required).decode("CR")`, and the same for `CROCKFORD_STRICT` and for `Forbidden` | Crockford has no padding: `decode_padding` has no effect on the two Crockford presets. The codec is equal to the preset, `=` is `invalid_char` at its position wherever it stands, and the codec reads what it writes for every length. | edge-case audit, D7 |

## 4. Random (R)

| ID | Input | Required result | Added by |
|---|---|---|---|
| R28 | `shuffle(&mut [(); usize::MAX])`, `shuffle` of a vector of `usize::MAX` units, `choose(&[(); usize::MAX])` | All return at once. `shuffle` is `Ok(())` after the check of the random source; `choose` is `Ok(Some(()))`. | edge-case audit, D1 |
| R29 | A child process that has used up its file descriptors before the random source was opened: `ready`, `u64`, `fill(&mut [])`, `bytes(0)`, `array::<0>()`, `token(0)`, `token_hex(0)`, `shuffle(&mut [])`, `choose(&[])`, `below(1)`, `Uuid::v4`, `Uuid::v7`, `Ulid::new`, `Ulid::monotonic`, both generators, and the same calls for real bytes | Each is `Err(xbase.random.unavailable)`, kind `Unavailable`, with the error of the system as its cause ("Too many open files"); no panic. With descriptors free again every call works. | edge-case audit |
| R30 | A child process started with standard input, output and error closed | Every call works; a log line to standard error and one to standard output are not counted as write errors. | edge-case audit |
| R31 | `bytes(isize::MAX as usize + 1)`, `bytes(usize::MAX)` | `Err(xbase.alloc.failed)`, kind `OutOfMemory`, with the attribute `bytes`. | edge-case audit |

## 5. UUID (U)

| ID | Input | Required result | Added by |
|---|---|---|---|
| U39 | A multi-byte character that covers a hyphen place | The hyphen rule decides: `invalid_format`. | wave 2 build |
| U40 | The combinations of `parse_lenient` that U24 does not name (braces around 32 digits, a wrong prefix, and others) | The exact answers are pinned. | wave 2 build |
| U41 | `Display` with a precision | Cuts like a `str`. | wave 2 build |
| U42 | Every error of the UUID module | None holds input. | wave 2 build |
| U43 | A failed call, also a clock error, before the first UUID and after it | The generator is as it was. | wave 2 build |
| U44 | After a counter overflow the stored time is ahead of the clock; then clocks at, below and above it | A clock at or below it counts up; only a clock above it starts a new millisecond. | wave 2 build |
| U45 | Across threads: a call that began after another call had returned | It gives the larger UUID. | wave 2 build |
| U46 | `next` and `Uuid::v7` in the child of a `fork` (the state copied, another program ID) | The time is the copied time plus 1 ms, or the clock when that is later; the counter is the seed of the call; the UUID is above every UUID made before the `fork`. At the last millisecond the counter goes on; with a full counter there, `exhausted` and the state unchanged. The parent counts on. | wave 2 fixes, C1 |
| U47 | `next_from_parts` in the child of a `fork` | The same UUID as in the parent for the same arguments; the note of the program is not read and not written. | wave 2 fixes |
| U48 | A text or slice of a wrong length; every byte at every position of the nine spellings | `invalid_length` carries `length`, the length in bytes of what was given. Code, `position` and `length` are those of a model. | wave 2 fixes, C2 |
| U49 | Random step sequences from ordinary and border states | Exactly the 128 bits, or the error, of the state step written a second time (with the rule of U53). | wave 2 fixes |
| U50 | Each of the 80 random input bits, flipped alone | It reaches at most one output bit, and no two share one. | wave 2 fixes |
| U51 | `Display` with a precision and with `+`, `0`, `#` | What the same format gives for the text as a `str`; `Debug` takes no flag. | wave 2 fixes |
| U52 | `Uuid::parse_bytes` of the simple form, the URN form and the brace form | `invalid_length` with `length`: `parse_bytes` reads what `parse` reads, not what `parse_lenient` reads. | edge-case audit (there named "U46") |
| U53 | One clock reading far ahead, then the right time again; a reading at the last millisecond with a full counter, then the right time; steps back of 9 999, 10 000, 10 001 and 10 002 ms; a time that ran ahead through full counters | A time more than 10 seconds below the largest time given starts the generator again: that time, a fresh counter. The UUID is then below the ones before; this is the one place where the order does not hold. Up to 10 seconds below, the time is kept and the counter goes up. A full counter at the last millisecond is `exhausted` only until the clock reads more than 10 seconds below. A time that ran ahead through full counters never starts the generator again. | security review, S4 |

## 6. ULID (L)

| ID | Input | Required result | Added by |
|---|---|---|---|
| L23 | `Ulid::from_parts` with both parts too large | The time is checked first. | wave 2 build |
| L24 | A random value of 2^80 or more given to the generator | Refused also when it would not be used, before the "full" check; the state is left alone. | wave 2 build |
| L25 | `Display` of a ULID with width, fill and precision | Honoured. | wave 2 build |
| L26 | A random source that fails, through `next` and `monotonic` | The error; the program ID and the clock are not asked; the state is unchanged and the next good call is the last ULID plus 1. | wave 2 fixes, C3 |
| L27 | `next` and `Ulid::monotonic` in the child of a `fork` | The copied time plus 1 ms, or the clock when that is later, and the random bits of the call: above every ULID made before the `fork`, and never the copied ULID plus 1. At the last millisecond the time stays and the random bits of the call are taken. The parent counts on. | wave 2 fixes, C1; changed by the final ruling |
| L28 | `next_from_parts` in the child of a `fork` | As U47. | wave 2 fixes |
| L29 | A poisoned generator lock | Recovered; the mark is cleared; no value is skipped or repeated. | wave 2 fixes, C4 |
| L30 | The clock at its limits through the generator | 2^48 - 1 ms plus 999 999 ns is taken; 1 ns more is `too_far`; 1 ns before 1970 is `before_epoch`. | wave 2 fixes |
| L31 | `Display` with a precision and with `+`, `0`, `#` | As U51. | wave 2 fixes |
| L32 | One clock reading a year ahead, then the right time again; steps back of 9 999, 10 000, 10 001 and 10 002 ms; a full state, then a time far below | A time more than 10 seconds below the largest time given starts the generator again: that time and the random value of the call, not "the last ULID plus 1". The ULID is then below the ones before; this is the one place where the order does not hold. Up to 10 seconds below, the last ULID plus 1. | security review, S4 |
| L33 | `next_from_parts(2^48 - 1, 2^80 - 1)`, then calls with times up to 10 seconds below, then a time further below | `Ulid::MAX`; then `exhausted` every time with the state unchanged; then the generator starts again (L32). | edge-case audit (there named "L26"; the rule "for ever" was changed by S4) |

## 7. Logging (G)

| ID | Input | Required result | Added by |
|---|---|---|---|
| G56 | A constant, a static or a unit struct of the caller with a name the macros could use | It does not change what a macro does. | wave 1 build |
| G57 | A raw field name, `r#type` | The key is `type`. | wave 1 build |
| G58 | A scope is alive; a thread with no logger | The macros do not evaluate what the logger of the thread would not write; a thread with no logger evaluates nothing. | wave 1 build |
| G59 | A sink whose `Drop` fails | It does not reach the caller. | wave 1 build |
| G60 | A scope guard that is leaked with `mem::forget` | No harm, also when its thread ends. | wave 1 build |
| G61 | A sink that calls every function of the log module from inside `write` | Allowed; no deadlock. | wave 1 build |
| G62 | `set_level`, `level`, a new logger | The level of the program is the level of its logger. | wave 1 build |
| G63 | An error returned by a sink, a panic payload, and a sink itself, each with a `Drop` that panics | Nothing gets out of any log path; `sink_panics` counts each once. | wave 1 fixes, B1 |
| G64 | A writer that always answers "interrupted" | The call returns after 1 024 retries (the 1 025th interrupted write in a row), counted as a write error. | wave 1 fixes, B5; the count by D6 |
| G65 | Values of control characters; a field that does not fit | Caps count escaped bytes; later fields keep their room; with the default cap the first 20 fields always fit. | wave 1 fixes, B9 |
| G66 | `0.1f32` | Prints as `0.1` in both sinks. | wave 1 fixes, B7 |
| G67 | `Field::new("k", display(&x).into_value())` | Compiles in one expression. | wave 1 fixes, B8 |
| G68 | The macros in a module with its own `str`, `String`, `Option`, `Result`, `core`, `std` | They compile. | wave 1 fixes, B10 |
| G69 | `privateKey`, `apiKey`, `sessionId`; the keys the default words do not hide | The first are hidden; the list of the second is pinned. | wave 1 fixes, B11 |
| G70 | An error of xbase in a line | Escaped once; JSON reads back the stored message. | wave 1 fixes |
| G71 | A sweep of scalar values through every place of a text line and a JSON line | No character of the escape set is in a line raw; every text reads back. | wave 1 fixes |
| G72 | A fresh process in which nothing of the log module was called: `enabled(level)` for the five levels, the macros, `level()`, `stats()` | All false; the macros evaluate nothing; `Off`; all counters 0. The test is a program of its own. | edge-case audit |
| G73 | A writer whose `write` returns `Ok(0)` | The call returns; one call of `write` and one write error for each record; no loop. | edge-case audit |
| G74 | A writer whose `write` returns `Ok(len + 10)`; a writer that returns `WouldBlock` | No panic. The first is taken as written. The second counts one write error for each record. | edge-case audit |
| G75 | A `Sink` that forwards with `Logger::log` to a second logger; one that forwards with `Sink::write` | The first: the inner record is dropped, `reentrant_dropped` goes up. The second works. | edge-case audit |
| G76 | `max_value_bytes(65536)` with string values of 65 400, 65 450, 65 536 and 70 000 bytes; the same for bytes, `Display` values and errors | A value that fits is whole. A value that does not fit is cut to the room the line has, with the cut mark, and keeps its key; it is not left out. The field is lost only when not even its key, two quotes and a mark fit. | edge-case audit, D2 |
| G77 | The characters of defect D4 (format characters, variation selectors, spaces that are not U+0020, non-characters, U+2800 and others) in message, value, key and target | Each is escaped in both sinks and in every text of an error, and reads back. | edge-case audit, D4 |
| G78 | The keys `pass\tword`, `pass/word`, `pass:word`, `pass word`, `pass\u{200b}word` and others, with a string value, in both sinks | Hidden: redaction looks at the key with everything but `a-z` and `0-9` taken out. | edge-case audit, D5 |
| G79 | `Level` with `{:>7}`, `{:<7}`, `{:^7}` | `   WARN`, `WARN   `, ` ERROR `. | edge-case audit |
| G80 | A writer that answers `Interrupted` 1 023 times, 1 024 times, 1 025 times before it takes the line; the same for the random reader | 1 023 and 1 024: the line is written. 1 025: one write error. The random reader bears the same number. | edge-case audit, D6 |
| G81 | Clock values: 1 ns before 1970; second 1 483 228 800 (the second after a leap second); the first instant of the year 10000; a time in the year before the year 0 | `1969-12-31T23:59:59.999Z`, `2017-01-01T00:00:00.000Z`, `9999-12-31T23:59:59.999Z`, `0000-01-01T00:00:00.000Z`. | edge-case audit |
| G82 | 64 fields whose key is 8 MB long, through both sinks, many times | Bounded time: at most 1 024 bytes of a key are read. A key longer than that is hidden without being read. | security review, S2 |
| G83 | A writer that takes N bytes of a line and then fails once, for every N from 0 to the length of the line, for four kinds of error, in both sinks; a writer that fails on every second call | No line of the output holds the start of two records. The half line stands alone and the next record begins with a line break; with N = 0 there is no half line and no empty line. In the JSON form every line but the broken one is a valid object. | security review, S3 |

## 8. Numbers that were proposed twice

The edge-case audit proposed "U46" and "L26" for two new items at a time when the wave 2 fix round had already used U46 to U51 and L26 to L31. The audit's items have the next free numbers here:

| Proposed in the audit as | Is |
|---|---|
| U46 | U52 |
| L26 | L33 |
