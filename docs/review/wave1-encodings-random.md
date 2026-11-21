# Wave 1 review: encodings and the random source

Reviewer: an independent agent that built none of this code.

Scope: `src/hex.rs`, `src/base64.rs`, `src/base32.rs`, `src/random/` (not `token.rs`, a stub), `src/ct.rs`, `src/secret.rs`, `src/padding.rs`, `src/util/alloc.rs`, `src/util/alphabet.rs`. Every line of these files was read against `PLAN.md`, the proposal and the foundation notes.

How it was run: a scratch copy of the tree, Linux x86-64 (kernel 6.18), rustc 1.97.0, release build. Nothing in the repository was changed except this file. "Ran" below means a probe was written and run in the scratch copy, and the output is quoted.

## Result in one paragraph

No critical and no major finding. I found no input that makes a codec panic, hang, read or write out of range, return wrong bytes, accept a non-canonical text under a strict preset, or put input into an error. I found no path in the random source that returns `Ok` with bytes that did not come from a handle checked as device 1:9 before and after the read, and no failure path that leaves the caller's buffer non-zero. There are seven minor findings (A1 to A7), two of them questions, and four notes on the changes the orchestrator has already decided.

| Severity | Count |
|---|---|
| critical | 0 |
| major | 0 |
| minor | 7 (A3 and A4 are questions, not confirmed by a run) |

---

## Findings

### A1 (minor) A handle that fails its check after the read is closed, not leaked, when it is not the kept one

**Where:** `src/random/os_unix.rs`, `try_fill` (lines 293 to 310), with `open_and_keep` (366 to 376) and `give_up` (380 to 391).

**What is wrong.** The file says at the top that a handle which fails its check is leaked and not closed, because its descriptor number may now belong to another file, and closing it would close that file. That holds only for the handle in the slot. `open_and_keep` does not store its new handle when another thread stored one in the meantime; the caller still reads through its own handle. If that handle then fails the second look after the read, `give_up` does nothing (it is not the kept one), and the `Arc` is dropped at the end of `try_fill`: the `File` is closed. The same holds for the second handle of the retry path when its last `verify` fails. So the one case the leak was made for (descriptor number reused by other code) still ends in `close` on a foreign descriptor here.

**How it was shown (ran).** An in-crate probe with an opener whose first `open` of `/dev/urandom` lets "another thread" call `open_and_keep` first, and whose first handle is good when opened and `/dev/null` after its read. Each handle records its `Drop`. Output:

```
PROBE dropped handles (ids): [999, 2, 0]; opens=3
```

Handle 0 failed its check after the read and was dropped (closed). 999 is the gate handle, 2 the retry handle that was not kept (closing that one is right: it passed its last check).

**How likely.** It needs two things at once: two threads in their first call, and other code closing descriptors under them. Rare. The damage is the one the implementer wanted to rule out: closing a file that belongs to other code.

**Fix.** Apply one rule to every handle, kept or not: a handle whose last `verify` failed is forgotten, a handle whose last `verify` passed is dropped. For example, let `try_fill` call a helper `discard(handle)` on every failed post-read check, which removes the handle from the slot when it is there and then calls `mem::forget` on the caller's own `Arc` when it is the last one. Add a test like the probe.

### A2 (minor) `hex::Display` derives `Debug`, which prints the raw bytes

**Where:** `src/hex.rs` line 522.

**What is wrong.** `hex::display(key)` is the documented way to print bytes without a `Result`. Its `Debug` form is the derived one and prints the bytes as a decimal list. A struct that holds a `hex::Display` and derives `Debug`, or a `{:?}` typed by mistake, prints the data in a second, unexpected form. It is not a break of a written promise (the promise is about `Secret`), but it is a surprise in a library where every other `Debug` was thought about.

**How it was shown (ran).** `println!("{:?}", hex::display(b"SECRET"))` printed:

```
Display { data: [83, 69, 67, 82, 69, 84] }
```

**Fix.** Write `Debug` by hand so that it prints the same hex text as `Display` (or the length only). The foundation notes list this derive as an extra (row 7), so it is not frozen by the proposal.

### A3 (minor, question, not confirmed by a run) The check before and after the read does not close the window; one sentence in the docs says more than the code can do

**Where:** `src/random/os_unix.rs` lines 30 to 33 and `try_fill`; `src/random/mod.rs` lines 66 to 67 ("Bytes are never taken from a file that is not the random device").

**What is wrong.** The second look after the read catches a descriptor that was closed and reused during the read and is still the other file afterwards. It does not catch this order of events in another thread: close our descriptor, open file F on the same number, our `read` takes bytes from F, close F, open `/dev/urandom` on the same number, our second look passes. Then `Ok` is returned with bytes from F. Two more things follow from the same window, also when the second look does catch it: the read has already consumed bytes from F (a socket or a pipe of other code loses data), and it may have blocked on F.

This needs code in the same process that closes and reopens descriptors in a tight race, which is a broken program and not an outside attacker. Safe std code cannot close the window (there is no "read only if still this file"). So this is a limit to state, not a defect to fix. I could not produce the race in a run; it follows from reading the code.

**Fix.** Change the sentence in `mod.rs` to say what is checked ("checked before and after each read") and add the limit: other code in the same process that closes and reuses the descriptor during a read can still get in between, and a read from the reused descriptor can consume its data. Put the same words in `docs/security.md`.

### A4 (minor, question, not run: no macOS or BSD here) On Unix systems other than Linux and Android any character device passes the check

**Where:** `src/random/os_unix.rs`, `is_expected` (lines 110 to 118).

**What is wrong.** Where device numbers are not checked, a kept descriptor whose number was reused by a terminal, by `/dev/zero` or by any other character device passes, and its bytes are returned as random. On Linux the same event is caught by the numbers. The proposal accepts "a character device" for these systems, so this is by design; I raise it because a cheap, stronger check exists.

**Fix to consider.** At the first open, remember `st_rdev` of the handle (and `st_dev` with `st_ino`). On every later check require the same values. That does not prove the first open was the right device, but it catches every later reuse by a different device on every Unix, with no table of numbers. The existing unit test `the_check_function` already shows that `NULL` passes with `numbered == false`.

### A5 (minor) Some option combinations give a codec that cannot read its own output

**Where:** `decode_padding` in `src/base64.rs` (line 291) and `src/base32.rs` (line 465).

**What is wrong.** `decode_padding` changes the decoder only. A preset that writes no padding, set to `Padding::Required`, refuses what it writes; a preset that writes padding, set to `Padding::Forbidden`, too. The rule of proposal 3.3 ("`decode` of `encode(x)` is `x` for every preset") speaks of presets, so no promise is broken, but nothing in the docs warns of it.

**How it was shown (ran).**

```
b64 NO_PAD+Required reads own output: Err("xbase.base64.invalid_padding")
b64 STANDARD+Forbidden reads own output: Err("xbase.base64.invalid_padding")
crockford+Required reads own output: Err("xbase.base32.invalid_padding")
crockford+Required reads 'CR======': Ok([102])
```

**Fix.** One sentence in the docs of both `decode_padding` methods: with `Required` on a no-pad preset, or `Forbidden` on a padded one, the codec no longer reads its own output; use `Optional` when both forms must be read. A test that pins the behaviour.

### A6 (minor) `random::array::<N>()` with a very large `N` ends the program with a stack overflow

**Where:** `src/random/mod.rs` line 223.

**What is wrong.** The array is a local variable. `N` is chosen by the caller at compile time, never by input, and an abort is not a panic, so the hard rule is kept in its letter. The module text says "No function here panics, for any argument", which a reader may take to cover this.

**How it was shown (ran).** `xbase::random::array::<{ 1 << 30 }>()` in a function of its own:

```
thread 'main' has overflowed its stack
fatal runtime error: stack overflow, aborting
```

**Fix.** One sentence in the docs of `array`: the array lives on the stack; for large sizes use `bytes` or `fill`.

### A7 (minor) Small differences between the three codecs

All ran through one probe that prints code, position and message for the same mistake in each codec.

1. **Messages differ for the same code.** `xbase.encoding.buffer_too_small`: hex and base64 say "the output buffer is too short", base32 says "the output buffer is too small". `xbase.encoding.too_long`: hex and base64 say "the encoded length does not fit the address space", base32 says "the base32 text would be longer than a length can say". The decided move of these helpers into `util` removes this; make sure one text is left.
2. **Module docs differ in shape.** base32 has an "Errors" table and puts the order of checks in one sentence; base64 has a section "Order of checks when decoding" and no table; hex has the order as a list item. base32 lacks the sentence "There is one implementation, and it is the careful one". The constant-time paragraph itself ("Written so that ... not as a proof.") is word for word the same in `ct`, `hex`, `base64` and `base32`, and matches proposal 5.6.
3. **`=` is padding everywhere except in the two Crockford presets,** where it is a bad character with a position. This is documented in base32 and wanted by catalogue item C8. After `decode_padding(Required or Optional)` on a Crockford preset `=` is padding again. Consistent with the docs; listed so the fix agent keeps it.
4. **The same kind of mistake gives different codes because the length rules differ:** base64 `"Zg="` is `invalid_padding` (three characters is a possible length), base32 `"MY="` is `invalid_length`. Both follow their own rule; no change needed.

Checked and found the same in all three: `decode_into` checks the length rule, then the buffer, then characters, padding and bits; a too-small buffer gives `buffer_too_small` with `needed` and `got` and an all-zero buffer; `encode_into` leaves a too-small buffer untouched; a larger buffer is written only in its first part; white space is the same four bytes in base64 and base32; positions count bytes of the text as given.

---

## Notes on the changes already decided

No objection to any of the five. Four points for the fix agent:

1. **New order (bad character first).** Step 1 is "the first character that is neither in the alphabet nor `=`". Catalogue items B7 and C3 still want a misplaced `=` (`"Zg==Zg=="`, `"Z=9v"`) to be `invalid_char` with its position, and C8 wants `=` to be a plain bad character for the Crockford presets. So `=` before the end must stay an `invalid_char`, found in step 1 or in step 3, and the tests must pin which wins when a text has both a misplaced `=` and a bad length. Today the answer for `"Zm9v="` is `invalid_length`.
2. **The decoders now meet lengths they never saw.** With the length rule after the scan, the scan runs on texts with one character too many (base64: a last group of one; base32: 1, 3 or 6). Today `Shape.decoded_len` and `Layout.needed` are computed only for possible lengths, and base64's `decode_exact` ends with an `xbase.internal` error if its slots do not come out even. The scan for bad characters must not need an output buffer for such a text, or `decode` allocates for a text it will refuse and `decode_into` reports `buffer_too_small` for it.
3. **Where does the buffer check go?** Today a text with a bad character and a short buffer gives `buffer_too_small` (ran: `base64::STANDARD.decode_into(b"!m9v", &mut [9u8; 1])`, and the same for hex and base32). `needed` is then a number computed for a text that is not valid. Decide and write down whether the buffer check comes before step 1 or after step 4. After step 4 is the cleaner rule: a bad text is always reported as a bad text.
4. **Catalogue items that must change with the order:** H5 (`"00 00"` is `odd_length` today), B10 (`"Zm9v\n"` is `invalid_length` today, and the base64 module text says so in words), R1 (says the source is not touched for empty requests).

On the FIFO limit: it can be removed on Linux instead of documented. `OpenOptions::custom_flags` is safe and stable. Ran: opening a FIFO with `custom_flags(0o4000)` (`O_NONBLOCK` on x86-64) returns at once, the handle then fails the character-device check and is closed; `/dev/urandom` opened the same way reads normally and is 1:9. The cost is a constant that differs by architecture (MIPS, SPARC, Alpha and PA-RISC use other values), so it needs a small `cfg` table or must be limited to the architectures that are tested. It must not be used for the `/dev/random` gate, whose read has to wait. Documenting the limit is also acceptable; this is an option, not a finding.

---

## Checked and found sound

### Codecs

| What | How | Result |
|---|---|---|
| Encoding is right | Compared with my own slow table encoder for lengths 0 to 199, 5 random inputs each, all base64 and base32 option sets, hex lower, upper and `display`. Compared with Python's `b16encode`, `b32encode`, `b32hexencode`, `b64encode`, `urlsafe_b64encode` for lengths 0 to 119. | all equal |
| Decoding is right for every option set | My own reference decoder (strip white space if allowed, count `=` at the end, map by table, check length, padding rule, zero trailing bits). Compared `decode` and `decode_into` against it for 28 base64 option sets (4 presets, plus each with 3 padding rules × 2 white-space settings) and 78 base32 option sets (6 presets, plus 3 padding rules × 2 white-space × 2 case settings, Crockford with padding included). Inputs: every text of 0, 1 and 2 bytes over all 256 values; every base64 text of 3 to 5 characters over a 21-symbol set; every base32 text of 3 to 6 characters over a 12-symbol set; 40 000 rounds of valid texts with up to 3 random changes (replace, insert, delete, add `=`, strip `=`, lower case). | no difference in accept or reject, nor in the bytes |
| Canonical acceptance | 3 000 000 random texts of length 0 to 16 over 70 symbols, for the 4 base64 presets, `STANDARD`, `STANDARD_NO_PAD`, `HEX`, `HEX_NO_PAD`, `CROCKFORD_STRICT`, `hex::LOWER`, `hex::UPPER`: whenever `decode` succeeds, `encode(decode(t)) == t`. The reference comparison above covers the same ground exhaustively for short texts. | holds |
| Hex | All 65 536 two-byte texts for the three presets: accept exactly the right digits, right value, `invalid_char` with the position of the first bad byte; every one-byte text is an error. | holds |
| `*_into` buffers | For data of 0 to 23 bytes and every option set: output buffers of every size from 0 to needed + 2. Too small: `buffer_too_small`; `encode_into` leaves every byte as it was; `decode_into` leaves every byte zero. Large enough: the right result, and the bytes after the written part untouched. | holds |
| Buffer zeroed on error | In every comparison above, after a failed `decode_into` the whole buffer (`decoded_len_max + 2` bytes, pre-filled with `0x5A`) was zero. | holds |
| Length arithmetic | `encoded_len` against 128-bit arithmetic at 0 to 6, around `usize::MAX / 4 * 3`, around `usize::MAX / 8 * 5`, and `usize::MAX`: the exact value or `too_long`. `decoded_len_max(n) <= n` at the same points. `decoded_len_max` is enough for texts with white space (20 000 random cases). | holds |
| Allocation | Read: one `try_reserve_exact` per call; decode size is at most 1/2, 3/4, 5/8 of the text. `vec_with_capacity(usize::MAX)` is an error (existing test). | sound |
| Panics, loops | Read: no indexing, no slicing, no unchecked arithmetic; every loop runs over an iterator of the input or a fixed count. Nothing in any run panicked. | sound |
| Errors carry no input | Read every error constructor of the three files: a fixed message, `position`, `needed`, `got`. Ran one marker text; `Display` and `Debug` held no input. | sound |
| `mask_in_range`, `mask_eq`, `select` | Read; the existing tests check all 256 × 256 × 256 and 256 × 256 cases. | sound |

### Random source

| Question | How | Result |
|---|---|---|
| Any path to `Ok` with bytes not from a checked device? | Read `try_fill`: both paths are check, full read, check. `read_full` returns `Ok` only when every byte was written by a read; end of file, a read error, 1 025 interrupts in a row, or a read that claims too many bytes are errors. No fallback exists in the directory. Limit: A3. | none found |
| Buffer zero on every failure | Read: `Source::fill` zeroes on any `Err` of `try_fill`; `os_unsupported::fill` zeroes first. Existing `must_fail` tests cover each error. `Draw::refill` wipes its own buffer on error, `run` and `Drop` wipe on every path. | sound |
| A freshly opened handle that fails its check is closed | Ran: 3 000 calls each against a regular file as `/dev/urandom`, a regular file as `/dev/random`, `/dev/null` as `/dev/random`, a missing path, a directory. Open descriptors of the process counted in `/proc/self/fd`: `before=4 ... end=4`. | no leak; the gate handle is closed too |
| Leak only for a kept handle | Ran: a kept handle swapped for a regular file 100 times: `before=4 after=105`. As designed: one descriptor stays open per event, and each event needs other code to have closed and reused our descriptor. Exception: A1. | as designed |
| Real descriptor reuse, through the public API | Ran (integration test with `OwnedFd::from_raw_fd`): closed the kept descriptor (3); the next `fill` worked on a new handle. Closed it again and opened `Cargo.toml`, which got number 3; the next `fill` worked, the new handle was 4, the file on 3 was still open, at offset 0, and readable. | caught; nothing read from, nothing closed |
| First use from many threads | Ran: 64 threads released together, 200 fills each, on a new source: descriptors `before=4 after=5`. | one handle kept, the others closed |
| `dev_t` decoding | Compared with glibc `gnu_dev_major` and `gnu_dev_minor`: the same masks and shifts. The kernel's own encoding agrees for major below 4 096 and minor below 2^20, and 1:9 is `0x109` in both. The existing test flips each of the 64 bits of `0x109` and each is refused. | right |
| Seeding gate | Read: `seeded` is set only after open, check as 1:8 and a full one-byte read all succeeded; it is never set on an error path and never cleared. Two threads racing each do their own read. The gate runs before `/dev/urandom` is opened. | cannot be skipped |
| Lock held while reading | Read: the read lock is held only to clone the `Arc`; the write lock only to store or take the `Arc`. `open`, `fstat` and `read` run with no lock. | none held |
| Handle swapped between threads | Read: each call checks the `Arc` it holds itself, before and after its own read; the slot is only a cache. | sound |
| Rejection sampling | Read: the mask is the smallest all-ones value covering `end - 1` (0 for `end == 1`), accept when below `end`, 2 048 tries at most. Ran with an injected source, feeding every value of the masked width once: each result exactly once for `between(0,0)`, `(5,5)`, `(MAX,MAX)`, `(MAX-2,MAX)`, `(MAX-6,MAX)`, `(MAX-255,MAX)`, `(MAX-256,MAX)`, `(0,6)`, `(1,6)`, `(2^63, 2^63+4)`, and for `between_i64` at `(MIN,MIN)`, `(MAX,MAX)`, `(MIN,MIN+4)`, `(MAX-4,MAX)`, `(-3,3)`, `(-1,1)`, `(-1,0)`. Whole ranges pass the 64 bits through one to one. `below(u64::MAX)` rejects only `u64::MAX`. Empty ranges read nothing. | exactly uniform, no off-by-one |
| Range ends on the real source | Ran 2 000 rounds: `below(1)`, `below(u64::MAX)`, `between(0, u64::MAX)`, `between_i64(i64::MIN, i64::MAX)`, `between(x, x)` at 9 and at both type limits, two-value ranges at both ends, `f64` in `[0, 1)`. 60 000 shuffles of 3 items: six orders, 9 922 to 10 194 each. 60 000 dice: 9 871 to 10 125 each. 40 MiB `fill`: bit balance within 0.1 %. | holds |
| `shuffle`, `choose` | Read: only `swap` changes the slice; the index is checked against the length before use. Existing test: the 24 draws of 4 items give the 24 orders once each. | sound |
| `f64` | Read: top 53 bits, exact in two halves, times 2^-53. Existing tests cover all ones and the split. | sound |
| Stack buffers | Read: the 256-byte draw buffer is wiped by `run` and again by `Drop`; the gate byte is zeroed. Not wiped, and not promised: the temporary array inside `u8()` to `u128()` and `array()`, whose value is returned to the caller anyway. | sound within the promise |
| `bytes(usize::MAX)`, `bytes(isize::MAX)` | Ran: `xbase.alloc.failed`, no abort. | holds |

### `ct`, `secret`, `padding`, `util::alloc`

Read in full. `ct::eq`: length test, then a fold with no early exit, `black_box`, one compare. `Wipe` for `Vec<u8>` zeroes the used part, then the whole capacity through `resize` to the capacity (no reallocation), then clears. `Secret` has no `Display`, `Deref`, `PartialEq`; `Debug` is a fixed string. Nothing to report.

---

## Machine code

Built with `cargo rustc --release --lib -- --emit asm` (rustc 1.97.0, x86-64, default target features) and read by hand. This says what this compiler did with this version of the source. It is not a proof and says nothing about another compiler, target or optimisation level.

**`ct::eq`.** One branch on the two lengths at the top. Then three loops chosen by length: 32 bytes at a time with SSE2 (`pxor`, `por`), 4 bytes at a time, 1 byte at a time. Each loop ends on a counter. The folded byte is stored to the stack (the `black_box`), then one `cmpb $0` and `sete`. No branch depends on a data byte. No table.

**`Hex::decode_exact`.** The main loop is vectorised, 16 output bytes per turn; the range tests are `paddw`, `psubw`, `por`, `psrlw $8`. The branches inside the loop test two stack bytes that hold `read_lower` and `read_upper` (settings) and the loop counter. The scalar tail is the same. The "bad" flag is tested once after the loops (`testb %bl, %bl`); only behind that test comes the plain second pass with its compares on data (`cmpb $10`, `cmpb $6`, `cmpb $5`). The only memory loads from constants are fixed vector constants, not indexed by data.

**`Base64::decode_exact`.** The inner loop maps a byte with `lea`, `sub`, `or`, `shr $8`, `not`, `neg`, `and`: no compare on the byte. Branches in the loop: end of text; the `ignore_whitespace` setting; when that setting is on, a bit test of the byte against the white-space set (documented as public); the group counter reaching 4; the end of the output buffer. Two jump tables exist in the function, both after the loop, on the padding rule and the size of the last group. No table indexed by data.

**`Base32::decode_checked` (with `decode_pass` inlined).** The inner loop walks the span table of the alphabet and loads `low`, `high`, `base` from it. Those loads are indexed by the alphabet setting and the span counter, not by the data byte; the byte goes only through `sub`, `or`, `shr $8`, `not`, `and`. Branches: end of text, the white-space setting and test as in base64, the end of the span table, the group counter reaching 8, the end of the output buffer. The flags are tested after the loop.

**Encoders** (`Hex::encode_exact`, `Base64::encode_exact`, `Base32::encode_into`). Every conditional branch compares pointers, lengths, the group length or a settings byte (`write_padding`). base32 loads from its span table as above. No compare on a data byte, no table indexed by data.

**Wording in the docs.** The paragraph of proposal 5.6 is present, word for word, in `ct.rs`, `hex.rs`, `base64.rs` and `base32.rs`, and each codec lists what is public (lengths, padding count, white-space positions, valid or not). It is accurate. The words "Not checked on the machine code" can stay as the standing promise; `docs/security.md` can add that the code was read once, on rustc 1.97.0 for x86-64, with the result above.

---

## Missing tests

1. **A1:** a handle that is not the kept one and fails its check after the read (the probe above can be turned into the test).
2. **Descriptor count:** no test shows that failed opens and failed gates leave no descriptor open. Count the entries of `/proc/self/fd` around a few thousand failing calls (Linux only).
3. **Real descriptor reuse through the public API:** the existing tests swap the handle inside the slot. A test that really closes the descriptor and lets another file take the number needs `from_raw_fd`, which is `unsafe`; if the check script allows that word in `tests/`, add it, otherwise note that this was done once by hand in this review.
4. **Option matrix:** one differential test over every combination of preset, padding rule, white space and case against a plain reference decoder, as run here. The existing tests cover chosen combinations; Crockford with `Required` and with `ignore_case(false)` on `CROCKFORD` are thin.
5. **A5:** pin what `STANDARD_NO_PAD.decode_padding(Required)` and its relatives do with their own output.
6. **Buffer sweep:** `encode_into` and `decode_into` with every buffer size from 0 to needed + 2, checking the bytes after the written part too. Today: exact, one short, larger.
7. **Ranges at the ends with an injected source:** `between` and `between_i64` with spans that touch `u64::MAX`, `i64::MIN` and `i64::MAX`, feeding every masked value once. The existing exhaustive test covers `below` for `end` up to 2 000.
8. **A2:** the `Debug` text of `hex::Display`, once decided.
9. **After the order change:** texts that break two rules at once, for each pair of rules and each codec, so that the order is pinned by tests and not only by the docs.

---

## Could not be checked

- macOS, BSD, Android, Windows, wasm: nothing was run there. A4 comes from reading only.
- Kernels before 5.6 and real early boot: the seeding gate was only run on a seeded 6.18 kernel.
- The race of A3 was not produced in a run.
- 32-bit targets: the length arithmetic was run with 64-bit `usize` only.
- Rust 1.85.0 and other targets were not used for the machine-code reading.
- `src/random/token.rs` is a stub and was not reviewed.
