# xbase

Errors, logging, OS random numbers, UUID and ULID IDs, and base64, hex and base32 encodings for Rust, built on std only.

## What is in it

- **Errors:** one error style with context and causes.
- **Logging:** levels, structured fields, pluggable output.
- **Random numbers:** read from the operating system.
- **IDs:** UUID versions 4 and 7, and ULID.
- **Encodings:** base64, hex and base32.

Nothing is implemented yet. This repository is the starting skeleton.

## Rules

xbase is part of a family of owned libraries, with [xtime](https://github.com/ariadng/xtime). All of them follow the same rules:

- Rust standard library only. No outside crates.
- No `unsafe` code.
- No panics in public functions.

## Layers

Every library in the family sits on a layer. A library may depend only on layers below it, never on its own layer or a higher one.

| Layer | Libraries | May use |
|---|---|---|
| 0 | `xbase`, `xtime` | The standard library only |
| 1 | `xdata`, `xtext`, `xnum` | Layer 0 |
| 2 | `xwire`, `xterminal` | Layers 0 and 1 |
| 3 | `xartificial` | Layers 0 to 2 |

- Test-only dependencies follow the same rule.
- If two libraries on one layer need the same thing, it moves to a lower layer.

**xbase is on layer 0. It has no dependencies, and must never get one.** That includes xtime, which shares the layer. A time-based ID only needs the current time in milliseconds, and the standard library gives that.

## License

[Mozilla Public License 2.0](LICENSE).
