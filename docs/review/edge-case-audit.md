# Edge-case audit

Status: IN PROGRESS. This file is filled in as results are confirmed. Everything below was run in a scratch copy of the tree at commit `9746dba`.

## Working notes (confirmed so far)

Baseline: `cargo test` in the scratch copy is green (all test binaries pass).

Probe run 1 (hex, base64, base32, ct, Secret, error), about 1,600 observations, no panic inside the library. Points to be checked against the catalogue:

- `hex::display(&[0xde, 0xad])` ignores width, fill and precision: `{:>10}` prints `dead`.
- `Error` and `ErrorKind` `Display` ignore width and precision: `format!("{:>20}", ErrorKind::NotFound)` prints `not_found` with no padding.
- `encode_into` with a buffer that is too small returns `xbase.encoding.buffer_too_small` and leaves `out` as it was (not zeroed); `decode_into` zeroes `out` on every error.
- `Error::report()` on an error whose foreign cause panics inside its own `Display` lets that panic through.
- `error::echo` keeps 120 input characters; the output can be longer than 120 characters when characters are escaped (120 line feeds give 240 characters).
- An error message given as a `String` is not capped (1,000,000 bytes in, 1,000,000 bytes out of `Display`).
- A codec made with `decode_padding` that differs from the preset's own padding does not read its own output (`STANDARD.decode_padding(Forbidden)` writes `yA==` and then refuses it).

Probe runs 2 and 3 (UUID, ULID, random, logging), about 330 observations, no panic inside the library. Confirmed:

- `random::shuffle` on a slice of zero-sized items does one random draw per item: `shuffle(&mut [(); 1 << 20])` took 73 ms; a slice `[(); usize::MAX]` (legal in Rust, costs no memory) would need 2^64 draws, so the call does not return. `choose(&[(); usize::MAX])` returns at once.
- A value longer than the line allows is dropped whole when `max_value_bytes` is set near its maximum: with `max_value_bytes(65536)` a 90,000-byte string field gave `{"level":"info","target":"t","msg":"m","n":-123456,"b":"01020304","fields_dropped":1}` (the field `k` is gone, key and all). With `max_value_bytes(3)` the same field is cut and kept.
- `Logger::with_level` changes the level of every clone: after `let c = a.clone().with_level(Trace)`, `a.level()` is `Trace`.
- `log::set_level(Debug)` with no logger installed is lost: after `set_logger(Logger::new(..))` the level is `Info`.

Sweeps (release build, deterministic seeds): never-panic and canonical-form campaign 120,400,000 inputs (hex 9.0 M over 3 presets, base64 48.0 M over 32 option sets, base32 48.0 M over 96 option sets, UUID 6.0 M, ULID 6.0 M, level/echo/code 3.0 M, log records 0.4 M): 0 panics, 0 rule violations. Round trips: 504,400 codec cases (13 presets, lengths 0 to 96) and 1,000,000 UUID plus 1,000,000 ULID values through every text and binary form: 0 failures.

Mutation audit so far: batches 1 and 2 (121 mutations) run; see the table below when complete.
