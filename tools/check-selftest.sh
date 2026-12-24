#!/usr/bin/env bash
# Self-test of tools/check.sh.
#
# Each case below is one known way to slip something past a rule of
# check.sh. The case is applied to a temporary copy of the sources,
# check.sh runs on the copy, and the case passes only when check.sh exits
# non-zero AND prints the FAIL line that names the rule in question. The
# untouched copy must pass first, so a failure is always due to the change.
#
# Run by `tools/check.sh --release`; run it yourself with
#   bash tools/check-selftest.sh [-v]
# It only reads the repository. The copy lives in a temporary directory
# that is removed at the end.

set -u
cd "$(dirname "$0")/.."
ROOT=$(pwd)
VERBOSE=0
[ "${1:-}" = "-v" ] && VERBOSE=1

TMP=$(mktemp -d "${TMPDIR:-/tmp}/xbase-check-selftest.XXXXXX") || exit 2
trap 'rm -rf "$TMP"' EXIT
PRISTINE="$TMP/pristine"
W="$TMP/work"
mkdir -p "$PRISTINE/tools" "$PRISTINE/docs/plan"
cp -R "$ROOT/src" "$PRISTINE/src"
cp -R "$ROOT/tests" "$PRISTINE/tests"
cp "$ROOT/Cargo.toml" "$PRISTINE/Cargo.toml"
[ -f "$ROOT/Cargo.lock" ] && cp "$ROOT/Cargo.lock" "$PRISTINE/Cargo.lock"
cp "$ROOT/tools/check.sh" "$ROOT/tools/clippy-allow.txt" "$PRISTINE/tools/"
cp "$ROOT/docs/plan/proposal.md" "$PRISTINE/docs/plan/proposal.md"
cp "$ROOT/docs/plan/catalogue-additions.md" "$PRISTINE/docs/plan/catalogue-additions.md"

HEADER='// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.'

CASES=0
BROKEN=0
OUT=""
STATUS=0

fresh() {
    rm -rf "$W"
    cp -R "$PRISTINE" "$W"
}

# run_check [check.sh options...]: runs check.sh in the work copy.
run_check() {
    OUT=$(cd "$W" && bash tools/check.sh "$@" 2>&1)
    STATUS=$?
}

broken() {
    BROKEN=$((BROKEN + 1))
    printf 'SELFTEST FAILED: %s\n' "$1"
    printf '%s\n' "$OUT" | grep -E 'FAIL|check\.sh:' | sed 's/^/    /'
}

# judge <case name> <text that a FAIL line must hold>: looks at OUT and
# STATUS of the run that was just made.
judge() {
    CASES=$((CASES + 1))
    if [ "$STATUS" -eq 0 ]; then
        broken "$1: check.sh passed"
    elif ! printf '%s\n' "$OUT" | grep -F 'FAIL' | grep -q -F -- "$2"; then
        broken "$1: check.sh failed, but not with \"$2\""
    elif printf '%s\n' "$OUT" | tail -1 | grep -q -F 'passed'; then
        broken "$1: check.sh failed, but its last line says passed"
    elif [ "$VERBOSE" -eq 1 ]; then
        printf 'ok  %s\n' "$1"
    fi
}

# must_fail <case name> <text that the FAIL line must hold>
must_fail() {
    run_check --no-cargo
    judge "$1" "$2"
}

# must_fail_release: as must_fail, under the rules of --release.
must_fail_release() {
    run_check --no-cargo --release --no-selftest
    judge "$1" "$2"
}

# must_pass <case name>: the day-to-day run must still pass.
must_pass() {
    CASES=$((CASES + 1))
    run_check --no-cargo
    if [ "$STATUS" -ne 0 ]; then
        broken "$1: check.sh failed"
    elif [ "$VERBOSE" -eq 1 ]; then
        printf 'ok  %s\n' "$1"
    fi
}

# probe [<path>]: a new source file in the copy, with the licence header,
# from standard input. It is not part of the module tree, which does not
# matter: the rule checks read every file under src/. The default place is
# inside `util`, a module of the lowest layer.
probe() {
    local path="${1:-src/util/zz_probe.rs}"
    { printf '%s\n\n' "$HEADER"; cat; } > "$W/$path"
}

# insert_after <file> <exact line> <new line>: adds a line to a file of
# the copy, and says so when the anchor line is gone.
insert_after() {
    if ! grep -q -x -F -- "$2" "$W/$1"; then
        echo "selftest: the line \"$2\" of $1 moved; update this case"
    fi
    awk -v anchor="$2" -v added="$3" '{ print } $0 == anchor && !done { print added; done = 1 }' "$W/$1" > "$W/$1.new"
    mv "$W/$1.new" "$W/$1"
}

# ---------------------------------------------------------------------
# The untouched copy passes.
# ---------------------------------------------------------------------
fresh
CASES=$((CASES + 1))
run_check --no-cargo
if [ "$STATUS" -ne 0 ]; then
    broken "baseline: the unchanged sources do not pass"
    echo "check-selftest: the baseline fails, the cases mean nothing; stopping"
    exit 1
fi
BASE_STUBS=$(printf '%s\n' "$OUT" | sed -n 's/^  info  stub count: \([0-9]*\) .*/\1/p')
BASE_STUBS=${BASE_STUBS:-0}

# ---------------------------------------------------------------------
# allow/expect attributes that switch a lint off
# ---------------------------------------------------------------------
ALLOW_RULE='allow/expect attributes naming clippy lints differ'

fresh; probe <<'EOF'
#[allow(
    dead_code,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
pub(crate) fn zz_bad(a: &[u8], i: usize) -> u8 {
    a[i + 1]
}
EOF
must_fail "multi-line allow whose first entry is no clippy lint" "$ALLOW_RULE"

fresh; probe <<'EOF'
#[allow(clippy::indexing_slicing)]
pub(crate) fn zz_bad(a: &[u8]) -> u8 {
    a[0]
}
EOF
must_fail "single-line item-level allow" "$ALLOW_RULE"

fresh; probe <<'EOF'
#![allow(clippy::all)]
pub(crate) fn zz_bad(a: &[u8]) -> u8 {
    a[0]
}
EOF
must_fail "module-level allow of a lint group" "$ALLOW_RULE"

fresh; probe <<'EOF'
#[cfg_attr(not(test), allow(clippy::string_slice))]
pub(crate) fn zz_bad(s: &str) -> &str {
    &s[1..]
}
EOF
must_fail "allow inside cfg_attr" "$ALLOW_RULE"

fresh; probe <<'EOF'
#[allow(clippy :: indexing_slicing)]
pub(crate) fn zz_bad(a: &[u8]) -> u8 {
    a[0]
}
EOF
must_fail "allow with spaces around the path separator" "$ALLOW_RULE"

fresh; probe <<'EOF'
#[allow(warnings)]
pub(crate) fn zz_bad(a: &[u8]) -> u8 {
    a[0]
}
EOF
must_fail "allow(warnings)" "$ALLOW_RULE"

fresh; probe <<'EOF'
#[allow(missing_docs)]
pub fn zz_bad() {}
EOF
must_fail "allow(missing_docs)" "$ALLOW_RULE"

fresh; probe <<'EOF'
#[expect(clippy::indexing_slicing)]
pub(crate) fn zz_bad(a: &[u8]) -> u8 {
    a[0]
}
EOF
must_fail "expect attribute (lint list)" "$ALLOW_RULE"
must_fail "expect attribute (the word)" "no expect"

fresh; echo 'src/zz_gone.rs clippy::indexing_slicing 1' >> "$W/tools/clippy-allow.txt"
must_fail "allowlist entry without an attribute" "$ALLOW_RULE"

fresh; sed -i.bak 's/^src\/uuid\/v7\.rs clippy::should_implement_trait 1$/src\/uuid\/v7.rs clippy::should_implement_trait 2/' "$W/tools/clippy-allow.txt"
grep -q 'should_implement_trait 2$' "$W/tools/clippy-allow.txt" || echo "selftest: the v7.rs line of clippy-allow.txt moved; update this case"
must_fail "allowlist count that does not match" "$ALLOW_RULE"

fresh; rm "$W/tools/clippy-allow.txt"
must_fail "no allowlist at all" "clippy-allow.txt is missing"

fresh; probe <<'EOF'
#[allow(dead_code, clippy::arithmetic_side_effects)]
pub(crate) fn zz_bad(a: i64) -> i64 {
    a + 1
}
EOF
echo 'src/util/zz_probe.rs clippy::arithmetic_side_effects 1' >> "$W/tools/clippy-allow.txt"
must_fail "listed arithmetic allowance without a range proof" "without a '// Range proof:'"

fresh; probe <<'EOF'
// Range proof: this comment belongs to something else.

#[allow(clippy::arithmetic_side_effects)]
pub(crate) fn zz_bad(a: i64) -> i64 {
    a + 1
}
EOF
echo 'src/util/zz_probe.rs clippy::arithmetic_side_effects 1' >> "$W/tools/clippy-allow.txt"
must_fail "range proof separated from the attribute by a blank line" "without a '// Range proof:'"

# ---------------------------------------------------------------------
# Forbidden words, in forms a `\.name\(` grep does not see
# ---------------------------------------------------------------------
fresh; probe <<'EOF'
pub(crate) fn zz_bad(x: Option<u8>) -> u8 {
    Option::unwrap(x)
}
EOF
must_fail "unwrap in path form" "no unwrap"

fresh; probe <<'EOF'
pub(crate) fn zz_bad(x: Option<u8>) -> u8 {
    x.r#unwrap()
}
EOF
must_fail "unwrap as a raw identifier" "no unwrap"

fresh; probe <<'EOF'
pub(crate) fn zz_bad(x: Result<u8, u8>) -> u8 {
    Result::expect(x, "never")
}
EOF
must_fail "expect in path form" "no expect"

fresh; probe <<'EOF'
use std::env::{var as zz_var, var_os as zz_os};
pub(crate) fn zz_bad() -> bool {
    zz_var("ZZ").is_ok() || zz_os("ZY").is_some()
}
EOF
must_fail "std::env through a braced use list with renames" "no std::env"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> bool {
    std :: env :: var("ZZ").is_ok()
}
EOF
must_fail "std::env with spaces in the path" "no std::env"

fresh; probe <<'EOF'
pub(crate) const ZZ: &str = env!("HOME");
EOF
must_fail "env! of anything" "no std::env"

fresh; insert_after src/lib.rs 'pub use uuid::Uuid;' 'pub const ZZ: &str = env!("CARGO_PKG_NAME");'
must_fail "env! of anything but the package version, in lib.rs" "no std::env"

fresh; probe <<'EOF'
pub(crate) const ZZ: &str = env!("CARGO_PKG_VERSION");
EOF
must_fail "the package version read outside lib.rs" "no std::env"

fresh; probe <<'EOF'
use std::process::{abort as zz_abort, exit as zz_exit};
pub(crate) fn zz_bad(a: &[u8]) {
    if a.is_empty() {
        zz_abort();
    }
    zz_exit(3);
}
EOF
must_fail "std::process through a braced use list with renames" "no std::process, exit or abort"

# Wave 2 review, C1: the line `std::process::id()` is let through in
# src/uuid/v7.rs and nowhere else, and nothing else of std::process is
# let through there.
PROCESS_RULE="no std::process, exit or abort"
V7_ANCHOR='const COUNTER_MAX: u16 = 0x0FFF;'

fresh
if [ "$(grep -c -x '    std::process::id()' "$W/src/uuid/v7.rs")" -ne 1 ]; then
    echo "selftest: src/uuid/v7.rs no longer holds exactly one line 'std::process::id()'; update these cases"
fi

fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> u32 {
    std::process::id()
}
EOF
must_fail "the program ID read in another module" "$PROCESS_RULE"

fresh; probe src/uuid/zz_probe.rs <<'EOF'
pub(crate) fn zz_bad() -> u32 {
    std::process::id()
}
EOF
must_fail "the program ID read in another file of uuid" "$PROCESS_RULE"

fresh; insert_after src/ulid/monotonic.rs 'use crate::uuid::program_id;' 'pub(crate) fn zz_bad() -> u32 {\n    std::process::id()\n}'
must_fail "the program ID read in ulid/monotonic.rs" "$PROCESS_RULE"

fresh; insert_after src/uuid/v7.rs "$V7_ANCHOR" 'pub(crate) fn zz_bad() {\n    std::process::exit(3)\n}'
must_fail "std::process::exit in the exempt file" "$PROCESS_RULE"

fresh; insert_after src/uuid/v7.rs "$V7_ANCHOR" 'pub(crate) fn zz_bad() {\n    std::process::abort()\n}'
must_fail "std::process::abort in the exempt file" "$PROCESS_RULE"

fresh; insert_after src/uuid/v7.rs "$V7_ANCHOR" 'pub(crate) fn zz_bad() -> bool {\n    std::process::Command::new(\"true\").status().is_ok()\n}'
must_fail "std::process::Command in the exempt file" "$PROCESS_RULE"

fresh; insert_after src/uuid/v7.rs "$V7_ANCHOR" 'use std::process;'
must_fail "an import of std::process in the exempt file" "$PROCESS_RULE"

fresh; insert_after src/uuid/v7.rs "$V7_ANCHOR" 'use std::process::id as zz_id;'
must_fail "an import of std::process::id in the exempt file" "$PROCESS_RULE"

fresh; insert_after src/uuid/v7.rs "$V7_ANCHOR" 'pub(crate) fn zz_bad() -> u32 {\n    std::process::id() + 1\n}'
must_fail "the program ID read with more on its line" "$PROCESS_RULE"

fresh; insert_after src/uuid/v7.rs "$V7_ANCHOR" 'pub(crate) fn zz_bad() -> u32 {\n    std::process::id(); std::process::exit(3)\n}'
must_fail "the program ID read followed by an exit on its line" "$PROCESS_RULE"

fresh; insert_after src/uuid/v7.rs "$V7_ANCHOR" 'pub(crate) fn zz_bad() -> u32 { std::process::id() }'
must_fail "the program ID read on one line with its function" "$PROCESS_RULE"

fresh; insert_after src/uuid/v7.rs "$V7_ANCHOR" 'pub(crate) const ZZ: &str = \"the process\";'
must_fail "the word in a string of the exempt file" "$PROCESS_RULE"

fresh; insert_after src/uuid/v7.rs "$V7_ANCHOR" 'pub(crate) fn zz_fine() -> u32 {\n    std::process::id()\n}'
must_pass "the exact line a second time in the exempt file"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() {
    std::panic::panic_any(1u8);
}
EOF
must_fail "std::panic::panic_any" "no panic"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() {
    panic!("no");
}
EOF
must_fail "panic!" "no panic"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> u8 {
    core::unreachable!()
}
EOF
must_fail "unreachable! through a path" "no unreachable!"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> u8 {
    todo!()
}
EOF
must_fail "todo!" "no todo!"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> u8 {
    unimplemented!()
}
EOF
must_fail "unimplemented!" "no unimplemented!"

fresh; probe <<'EOF'
pub(crate) fn zz_bad(a: &[u8]) -> u8 {
    assert!(!a.is_empty());
    debug_assert_eq!(a.len(), 1);
    0
}
EOF
must_fail "assert! in library code" "no assert!"

fresh; probe <<'EOF'
pub(crate) fn zz_bad(a: &[u8]) -> u8 {
    unsafe { *a.as_ptr() }
}
EOF
must_fail "unsafe block" "no unsafe"

fresh; probe <<'EOF'
pub(crate) const ZZ: &str = include_str ! ("mod.rs");
EOF
must_fail "include_str! with a space before the bang" "no include!"

fresh; probe <<'EOF'
pub(crate) const ZZ: &[u8] = include_bytes!("mod.rs");
EOF
must_fail "include_bytes!" "no include!"

fresh; probe <<'EOF'
pub(crate) fn zz_bad(a: u8) {
    println!("{a}");
}
EOF
must_fail "println!" "no println!"

fresh; probe <<'EOF'
pub(crate) fn zz_bad(a: u8) -> u8 {
    std::dbg!(a)
}
EOF
must_fail "dbg! through a path" "no println!"

fresh; probe <<'EOF'
pub(crate) fn zz_bad(a: u8) {
    eprint!("{a}");
}
EOF
must_fail "eprint!" "no println!"

fresh; probe <<'EOF'
use std::thread::sleep as zz_wait;
pub(crate) fn zz_bad() {
    zz_wait(std::time::Duration::from_millis(1));
}
EOF
must_fail "sleep through a renamed import" "no sleep"

fresh; probe <<'EOF'
pub(crate) static   mut ZZ: u8 = 0;
EOF
must_fail "static mut" "no static mut"

fresh; probe <<'EOF'
use std::collections::hash_map::RandomState;
pub(crate) fn zz_bad() -> RandomState {
    RandomState::new()
}
EOF
must_fail "RandomState as a source of random bits" "no RandomState or DefaultHasher"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> bool {
    std::net::TcpStream::connect("127.0.0.1:1").is_ok()
}
EOF
must_fail "std::net" "no std::net"

fresh; insert_after src/error/convert.rs 'use std::error::Error as StdError;' 'use std::net::TcpStream;'
must_fail "std::net in error/convert.rs, beyond AddrParseError" "no std::net"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> std::time::Instant {
    std::time::Instant::now()
}
EOF
must_fail "Instant" "no Instant"

# ---------------------------------------------------------------------
# Words allowed in one place only
# ---------------------------------------------------------------------
fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> bool {
    std::fs::read("/etc/hostname").is_ok()
}
EOF
must_fail "std::fs outside random/os_unix.rs" "std::fs only in random/os_unix.rs"

fresh; probe src/uuid/zz_probe.rs <<'EOF'
use std::os::unix::fs::MetadataExt as _;
EOF
must_fail "the unix fs extension traits outside random/os_unix.rs" "std::fs only in random/os_unix.rs"

fresh; probe src/random/zz_probe.rs <<'EOF'
pub(crate) fn zz_bad() -> u32 {
    std::time::SystemTime::UNIX_EPOCH.elapsed().map_or(0, |d| d.subsec_nanos())
}
EOF
must_fail "SystemTime as a source of random bits" "SystemTime only in"

fresh; insert_after src/util/civil.rs 'const DAY_SECONDS: i128 = 86_400;' 'pub(crate) fn zz_bad() -> SystemTime { SystemTime::now() }'
must_fail "the clock read in util/civil.rs" "the clock is read only in"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> bool {
    std::panic::catch_unwind(|| ()).is_ok()
}
EOF
must_fail "catch_unwind outside log/guard.rs" "catch_unwind and AssertUnwindSafe only in log/guard.rs"

fresh; insert_after src/log/guard.rs 'use std::cell::Cell;' 'use std::panic::resume_unwind;'
must_fail "another import from std::panic in log/guard.rs" "no panic"

fresh; sed -i.bak 's/^use std::panic::{AssertUnwindSafe, catch_unwind};$/use std::panic::{AssertUnwindSafe, catch_unwind, panic_any};/' "$W/src/log/guard.rs"
grep -q 'catch_unwind, panic_any};$' "$W/src/log/guard.rs" || echo "selftest: the import line of log/guard.rs moved; update this case"
must_fail "the guarded import of log/guard.rs made wider" "no panic"

fresh; insert_after src/log/guard.rs 'use std::cell::Cell;' 'pub(crate) fn zz_bad() { std::panic::set_hook(Box::new(|_| ())); }'
must_fail "std::panic used by path in log/guard.rs" "no panic"

fresh; probe <<'EOF'
pub(crate) fn zz_bad(a: u8) -> u8 {
    std::hint::black_box(a)
}
EOF
must_fail "black_box outside ct.rs and secret.rs" "black_box only in ct.rs and secret.rs"

fresh; probe <<'EOF'
use std::io::Write as _;
pub(crate) fn zz_bad() {
    let _ = std::io::stderr().write_all(b"x");
}
EOF
must_fail "stderr outside the two sinks" "stderr and stdout only in"

fresh; insert_after src/log/global.rs 'use core::fmt;' 'pub(crate) fn zz_bad() -> std::io::Stdout { std::io::stdout() }'
must_fail "stdout by path in log/global.rs" "stderr and stdout only in"

# ---------------------------------------------------------------------
# The lint block of lib.rs
# ---------------------------------------------------------------------
LINT_RULE='lib.rs'

fresh; sed -i.bak 's/^    deny($/    allow(/' "$W/src/lib.rs"
grep -q '^    allow($' "$W/src/lib.rs" || echo "selftest: the deny( line of lib.rs moved; update this case"
must_fail "deny( changed to allow(" "$LINT_RULE"

fresh; sed -i.bak 's/^    deny($/    warn(/' "$W/src/lib.rs"
must_fail "deny( changed to warn(" "$LINT_RULE"

fresh; sed -i.bak '/^        clippy::string_slice,$/d' "$W/src/lib.rs"
must_fail "one lint deleted from the block" "does not deny: clippy::string_slice"
CASES=$((CASES + 1))
if printf '%s\n' "$OUT" | grep -q 'ok .*lib.rs denies the lint set'; then
    broken "one lint deleted: the pass line of the lint set is printed all the same"
fi

fresh; sed -i.bak 's/^    not(test),$/    test,/' "$W/src/lib.rs"
must_fail "condition of the block changed to test" "$LINT_RULE"

fresh; sed -i.bak 's/^#!\[forbid(unsafe_code)\]$/#![warn(unsafe_code)]/' "$W/src/lib.rs"
must_fail "forbid(unsafe_code) weakened" "does not carry #![forbid(unsafe_code)]"

fresh; sed -i.bak 's/^        clippy::indexing_slicing,$/        \/\/ clippy::indexing_slicing,/' "$W/src/lib.rs"
must_fail "one lint commented out" "does not deny: clippy::indexing_slicing"

fresh; sed -i.bak 's/^        clippy::arithmetic_side_effects$/        clippy::arithmetic_side_effects_zz/' "$W/src/lib.rs"
must_fail "the last lint renamed" "does not deny: clippy::arithmetic_side_effects"

fresh; sed -i.bak 's/^#!\[deny(missing_docs, rust_2018_idioms, unused_must_use)\]$/#![deny(rust_2018_idioms, unused_must_use)]/' "$W/src/lib.rs"
must_fail "missing_docs taken out of the deny line" "does not carry #![deny(missing_docs"

fresh; insert_after src/lib.rs '#![forbid(unsafe_code)]' '#![cfg_attr(not(test), deny(clippy::unwrap_used))]'
must_fail "a second, smaller deny block" "more than one"

# ---------------------------------------------------------------------
# Code hidden behind something that looks like a test module
# ---------------------------------------------------------------------
MODULE_RULE='test module layout'

fresh; probe <<'EOF'
pub(crate) fn zz_fine() {}

#[rustfmt::skip]
#[cfg(test)]
mod zz {
    }
pub(crate) fn zz_bad(x: Option<u8>) -> u8 {
    x.unwrap()
}
EOF
must_fail "fake test module: early indented brace, function at column 0" "$MODULE_RULE"

fresh; probe <<'EOF'
pub(crate) fn zz_fine() {}

#[cfg(test)]
mod zz {
    }
    #[rustfmt::skip]
    pub(crate) fn zz_bad(x: Option<u8>) -> u8 {
        x.unwrap()
}
EOF
must_fail "fake test module: hidden function indented under rustfmt::skip" "$MODULE_RULE"

fresh; probe <<'EOF'
pub(crate) fn zz_fine() {}

#[cfg(test)] const ZZ: u8 = 0;
mod zz {
    pub(crate) fn zz_bad(x: Option<u8>) -> u8 {
        x.unwrap()
    }
}
EOF
must_fail "cfg(test) with an item on the same line, then a real module" "no unwrap"

fresh; probe <<'EOF'
pub(crate) fn zz_fine() {}

#[cfg(test)]
use std::fmt;
pub(crate) fn zz_bad(x: Option<u8>) -> u8 {
    x.unwrap()
}
EOF
must_fail "cfg(test) on something that is not a module" "$MODULE_RULE"

fresh; probe <<'EOF'
pub(crate) fn zz_fine() {}

#[cfg(test)]
mod tests {
    #[test]
    fn t() {}
}

pub(crate) fn zz_bad(x: Option<u8>) -> u8 {
    x.unwrap()
}
EOF
must_fail "code after a test module" "$MODULE_RULE"

fresh; probe <<'EOF'
pub(crate) fn zz_fine() {}
#[allow(dead_code)]
#[cfg(test)]
mod tests {
    #[test]
    fn t() {}
}
EOF
must_fail "attribute stacked on top of cfg(test)" "$MODULE_RULE"

fresh; probe <<'EOF'
pub(crate) fn zz_fine() {}

#[cfg(test)]
mod zz {
    }
    pub(crate) fn zz_bad(x: Option<u8>) -> u8 {
        x.unwrap()
    }
EOF
must_fail "test module never closed at column 0" "$MODULE_RULE"

fresh; probe <<'EOF'
pub(crate) fn zz_fine() {}

#[cfg(test)]
mod zz {
    #![rustfmt::skip]
    }
    pub(crate) fn zz_bad(x: Option<u8>) -> u8 { x.unwrap() }
    fn zz_close() {
}
EOF
must_fail "inner rustfmt::skip in a test module" "$MODULE_RULE"

fresh; probe <<'EOF'
#![rustfmt::skip]
pub(crate) fn zz_fine() {}
EOF
must_fail "file-wide rustfmt::skip" "$MODULE_RULE"

# ---------------------------------------------------------------------
# Dependencies and build scripts written unusually
# ---------------------------------------------------------------------
DEP_RULE='Cargo.toml declares dependencies'
grep -q -x -F '[lib]' "$PRISTINE/Cargo.toml" || echo "selftest: Cargo.toml has no [lib] line any more; update the cases that use it"

fresh; printf '\n  [dependencies]\n  zz = "1"\n' >> "$W/Cargo.toml"
must_fail "indented [dependencies] header" "$DEP_RULE"

fresh; sed -i.bak 's/^\[lib\]$/dependencies.zz = { version = "1" }\n\n[lib]/' "$W/Cargo.toml"
must_fail "dotted dependencies key" "$DEP_RULE"

fresh; printf "\n[target.'cfg(unix)'.dependencies]\nzz = \"1\"\n" >> "$W/Cargo.toml"
must_fail "target-specific dependencies" "$DEP_RULE"

fresh; printf '\n[ dev-dependencies ]\nzz = "1"\n' >> "$W/Cargo.toml"
must_fail "dev-dependencies with spaces in the header" "$DEP_RULE"

fresh; printf '\n[build-dependencies]\nzz = "1"\n' >> "$W/Cargo.toml"
must_fail "build-dependencies" "$DEP_RULE"

fresh; printf '\n[workspace]\nmembers = ["zz"]\n' >> "$W/Cargo.toml"
must_fail "workspace table" "$DEP_RULE"

fresh; printf '\n[lints.clippy]\nunwrap_used = "allow"\n' >> "$W/Cargo.toml"
must_fail "lints table in the manifest" "$DEP_RULE"

fresh; printf '\n[features]\nzz = []\n' >> "$W/Cargo.toml"
must_fail "features table" "$DEP_RULE"

fresh; printf '\n[patch.crates-io]\nzz = { path = "zz" }\n' >> "$W/Cargo.toml"
must_fail "patch table" "$DEP_RULE"

fresh; sed -i.bak 's/^\[lib\]$/build = "zz.rs"\n\n[lib]/' "$W/Cargo.toml"
must_fail "build key in the manifest" "a build script"

fresh; printf 'proc-macro = true\n' >> "$W/Cargo.toml"
must_fail "proc-macro crate" "a build script"

fresh; echo 'fn main() {}' > "$W/build.rs"
must_fail "build.rs" "a build script"

fresh; echo 'disallowed-methods = []' > "$W/clippy.toml"
must_fail "clippy.toml" "configuration file"

fresh; echo 'disable_all_formatting = true' > "$W/rustfmt.toml"
must_fail "rustfmt.toml" "configuration file"

fresh; mkdir -p "$W/.cargo"; printf '[build]\nrustflags = ["-Aclippy::all"]\n' > "$W/.cargo/config.toml"
must_fail ".cargo/config.toml" "configuration file"

fresh; printf '[toolchain]\nchannel = "nightly"\n' > "$W/rust-toolchain.toml"
must_fail "rust-toolchain.toml" "configuration file"

if [ -f "$W/Cargo.lock" ]; then
    fresh; printf '\n[[package]]\nname = "zz"\nversion = "1.0.0"\n' >> "$W/Cargo.lock"
    must_fail "a second package in Cargo.lock" "Cargo.lock lists 2 packages"

    fresh; rm "$W/Cargo.lock"
    must_fail "no Cargo.lock" "Cargo.lock is missing"
fi

# ---------------------------------------------------------------------
# The licence header
# ---------------------------------------------------------------------
HEADER_RULE='without the exact MPL-2.0 header'

fresh; echo 'pub(crate) fn zz_fine() {}' > "$W/src/util/zz_probe.rs"
must_fail "source file with no header" "$HEADER_RULE"

fresh; printf '%s\n\n#[test]\nfn t() {}\n' '// Some other licence.' > "$W/tests/zz_probe.rs"
must_fail "test file with another header" "$HEADER_RULE"

fresh; mkdir -p "$W/tools/zz"; echo 'fn main() {}' > "$W/tools/zz/main.rs"
must_fail "tool source with no header" "$HEADER_RULE"

fresh; sed -i.bak '1s/Mozilla/mozilla/' "$W/src/ct.rs"
must_fail "one byte of the header changed" "$HEADER_RULE"

fresh; sed -i.bak '4s/^$/use std::fmt as zz;/' "$W/src/padding.rs"
must_fail "no blank line after the header" "$HEADER_RULE"

fresh; sed -i.bak '1,3s/$/\r/' "$W/src/padding.rs"
must_fail "header with CRLF line ends" "$HEADER_RULE"

fresh; { printf '\n'; cat "$W/src/padding.rs"; } > "$W/src/padding.rs.new"; mv "$W/src/padding.rs.new" "$W/src/padding.rs"
must_fail "header that starts on line 2" "$HEADER_RULE"

# ---------------------------------------------------------------------
# Layering
# ---------------------------------------------------------------------
LAYER_RULE='layering:'

fresh; insert_after src/hex.rs 'use std::fmt;' 'use crate::random;'
must_fail "a codec that uses random" "$LAYER_RULE"

fresh; probe src/uuid/zz_probe.rs <<'EOF'
use crate::log::Level;
pub(crate) const ZZ: Level = Level::Info;
EOF
must_fail "uuid names crate::log" "$LAYER_RULE"
CASES=$((CASES + 1))
if ! printf '%s\n' "$OUT" | grep -q -F 'xbase never logs'; then
    broken "uuid names crate::log: the output does not say that xbase never logs"
fi

fresh; probe src/random/zz_probe.rs <<'EOF'
pub(crate) fn zz_bad() {
    crate::log::flush();
}
EOF
must_fail "random names crate::log by path" "$LAYER_RULE"

fresh; probe src/log/zz_probe.rs <<'EOF'
use crate::random;
EOF
must_fail "log uses random" "$LAYER_RULE"

fresh; probe src/error/zz_probe.rs <<'EOF'
use crate::hex;
EOF
must_fail "the base uses a codec" "$LAYER_RULE"

fresh; insert_after src/ct.rs 'use std::hint::black_box;' 'use crate::secret::Secret;'
must_fail "ct uses secret" "$LAYER_RULE"

fresh; probe src/uuid/zz_probe.rs <<'EOF'
use crate::ulid::Ulid;
EOF
must_fail "uuid uses ulid" "$LAYER_RULE"

fresh; insert_after src/hex.rs 'use std::fmt;' 'use crate::Uuid;'
must_fail "an upward use through a name of the crate root" "$LAYER_RULE"

fresh; probe src/uuid/zz_probe.rs <<'EOF'
use crate::{error, log};
EOF
must_fail "a braced use list at the crate root" "$LAYER_RULE"

fresh; probe src/uuid/zz_probe.rs <<'EOF'
use crate::*;
EOF
must_fail "a glob import of the crate root" "$LAYER_RULE"

fresh; probe src/uuid/zz_probe.rs <<'EOF'
pub(crate) const ZZ: crate :: log :: Level = crate :: log :: Level :: Info;
EOF
must_fail "a crate path with spaces" "$LAYER_RULE"

fresh; probe src/uuid/zz_probe.rs <<'EOF'
use crate as zz;
pub(crate) const ZZ: zz::log::Level = zz::log::Level::Info;
EOF
must_fail "the crate root under another name" "$LAYER_RULE"

fresh; probe src/uuid/zz_probe.rs <<'EOF'
use crate::
    log::Level;
EOF
must_fail "a crate path broken over two lines" "$LAYER_RULE"

fresh; insert_after src/hex.rs 'use std::fmt;' 'use super::log::Level;'
must_fail "super in a file directly under src/" "$LAYER_RULE"

fresh; insert_after src/uuid/mod.rs 'use core::str::FromStr;' 'use super::log::Level;'
must_fail "super in a mod.rs" "$LAYER_RULE"

fresh; probe src/uuid/zz_probe.rs <<'EOF'
use super::super::log::Level;
EOF
must_fail "super::super" "$LAYER_RULE"

fresh; probe src/uuid/zz_probe.rs <<'EOF'
pub(crate) const ZZ: xbase::log::Level = xbase::log::Level::Info;
EOF
must_fail "the crate named by its own name" "$LAYER_RULE"

fresh; probe src/uuid/zz_probe.rs <<'EOF'
extern crate self as zz;
pub(crate) const ZZ: zz::log::Level = zz::log::Level::Info;
EOF
must_fail "extern crate self" "$LAYER_RULE"

fresh; probe src/uuid/zz_probe.rs <<'EOF'
macro_rules! zz_log {
    () => {
        $crate::log::flush()
    };
}
EOF
must_fail "a \$crate path in a macro" "$LAYER_RULE"

fresh; printf '%s\n\npub(crate) fn zz_fine() {}\n' "$HEADER" > "$W/src/zz_new.rs"
must_fail "a new module that has no layer" "$LAYER_RULE"

# ---------------------------------------------------------------------
# Stubs: reported day to day, a failure at release
# ---------------------------------------------------------------------
fresh; probe <<'EOF'
pub(crate) fn zz_one() -> crate::error::Result<u8> {
    crate::util::stub()
}

pub(crate) fn zz_two() -> crate::error::Result<u8> {
    crate::util::stub::<u8>()
}

pub(crate) fn zz_three() -> u8 {
    // STUB
    0
}
EOF
must_pass "three new stubs: the day-to-day run"
CASES=$((CASES + 1))
if ! printf '%s\n' "$OUT" | grep -q "^  info  stub count: $((BASE_STUBS + 3)) "; then
    broken "three new stubs: the count did not go from $BASE_STUBS to $((BASE_STUBS + 3))"
fi
must_fail_release "a stub at release" "stub(s) remain"

fresh; probe <<'EOF'
#![allow(dead_code)] // SKELETON: a probe
pub(crate) fn zz_fine() {}
EOF
must_pass "a skeleton allowance: the day-to-day run"
must_fail_release "a skeleton allowance at release" "SKELETON lint allowance(s) left"

# ---------------------------------------------------------------------
# The edge-case catalogue: reported day to day, a failure at release
# ---------------------------------------------------------------------
grep -q '^    // E7$' "$PRISTINE/tests/error.rs" || echo "selftest: the '// E7' comment of tests/error.rs moved; update these cases"

# The ID is still in the file, but not at the start of a comment.
fresh; sed -i.bak 's|^    // E7$|    // see E7 for this|' "$W/tests/error.rs"
must_pass "an ID in the middle of a comment: the day-to-day run"
CASES=$((CASES + 1))
if ! printf '%s\n' "$OUT" | grep '^  info  catalogue:' | grep -q -E '(: |, )E 1(,|$)'; then
    broken "an ID in the middle of a comment still counts as a test that names it"
fi
must_fail_release "a catalogue item without a test, at release" "catalogue:"
CASES=$((CASES + 1))
if ! printf '%s\n' "$OUT" | grep -q -E '(^| )E7( |$)'; then
    broken "a catalogue item without a test: the release run does not list E7"
fi

# The ID only inside a string.
fresh; sed -i.bak 's|^    // E7$|    let _zz = "// E7";|' "$W/tests/error.rs"
must_pass "an ID in a string: the day-to-day run"
CASES=$((CASES + 1))
if ! printf '%s\n' "$OUT" | grep '^  info  catalogue:' | grep -q -E '(: |, )E 1(,|$)'; then
    broken "an ID inside a string counts as a test that names it"
fi

# A longer ID must not count for a shorter one: E70 is not E7.
fresh; sed -i.bak 's|^    // E7$|    // E70|' "$W/tests/error.rs"
must_pass "a longer ID: the day-to-day run"
CASES=$((CASES + 1))
if ! printf '%s\n' "$OUT" | grep '^  info  catalogue:' | grep -q -E '(: |, )E 1(,|$)'; then
    broken "E70 counts as a test that names E7"
fi

# A list of IDs in one comment names each of them. First every comment
# that names B1 or B2 is taken out of the copy, so that the two items have
# no test; then one comment with a list is the only thing that names them.
# (This case used to count on base64 not being written yet: "B 18".)
unnamed_b() {
    printf '%s\n' "$OUT" | grep '^  info  catalogue:' | sed -n -E 's/.*(: |, )B ([0-9]+)(,.*|$)/\2/p' | grep . || echo 0
}
fresh
find "$W/tests" "$W/src" -name '*.rs' -exec sed -i.bak -E 's%^([[:space:]]*)//[/!]*[[:space:]]*(B1|B2)([^0-9A-Za-z_].*)?$%\1// zz%' {} +
find "$W/tests" "$W/src" -name '*.bak' -delete
must_pass "no comment names B1 or B2: the day-to-day run"
B_WITHOUT=$(unnamed_b)
CASES=$((CASES + 1))
if [ "$B_WITHOUT" -lt 2 ]; then
    broken "taking out the comments that name B1 and B2 leaves them named ($B_WITHOUT without a test)"
fi
sed -i.bak 's|^    // E7$|    // E7, B1 and B2: three at once|' "$W/tests/error.rs"
must_pass "a list of IDs: the day-to-day run"
CASES=$((CASES + 1))
if [ "$(unnamed_b)" -ne $((B_WITHOUT - 2)) ] || printf '%s\n' "$OUT" | grep '^  info  catalogue:' | grep -q -E '(: |, )E [0-9]'; then
    broken "a comment with a list of IDs does not name each of them"
fi

fresh; rm "$W/docs/plan/proposal.md"
must_fail "no proposal to read the catalogue from" "proposal.md is missing"

fresh; sed -i.bak 's/^## 7\. Edge-case catalogue$/## 7. Cases/; s/^### 7\.\([0-9]*\) \(.*\) (\([A-Z]\))$/### 7.\1 \2/' "$W/docs/plan/proposal.md"
must_fail "a proposal whose catalogue headings lost their letters" "no catalogue IDs found"

# The catalogue has a second file: the items that were added after the
# proposal was written (docs/plan/catalogue-additions.md).
grep -q '^| G83 |' "$PRISTINE/docs/plan/catalogue-additions.md" || echo "selftest: the row of G83 in catalogue-additions.md moved; update these cases"
grep -q '^    // G83 ' "$PRISTINE/tests/log_caps.rs" || echo "selftest: the '// G83' comments of tests/log_caps.rs moved; update these cases"

fresh; rm "$W/docs/plan/catalogue-additions.md"
must_fail "no file of added catalogue items" "catalogue-additions.md is missing"

fresh; sed -i.bak 's/^| \([A-Z][0-9]*\) |/| item \1 |/' "$W/docs/plan/catalogue-additions.md"
must_fail "a file of added items whose rows lost their IDs" "no catalogue IDs found in docs/plan/catalogue-additions.md"

# An added item whose test lost its comment: reported day to day, a
# failure at release, and named.
fresh; sed -i.bak 's|^\([[:space:]]*\)// G83.*$|\1// see the item on half lines|' "$W/tests/log_caps.rs"
must_pass "an added item without a test: the day-to-day run"
CASES=$((CASES + 1))
if ! printf '%s\n' "$OUT" | grep '^  info  catalogue:' | grep -q -E '(: |, )G 1(,|$)'; then
    broken "an added item without a test is not counted"
fi
must_fail_release "an added item without a test, at release" "catalogue:"
CASES=$((CASES + 1))
if ! printf '%s\n' "$OUT" | grep -q -E '(^| )G83( |$)'; then
    broken "an added item without a test: the release run does not list G83"
fi

# A new row in the file of added items is a new item that needs a test.
fresh; printf '| Z1 | an input | a result | the self-test |\n' >> "$W/docs/plan/catalogue-additions.md"
must_fail_release "a new added item with no test" "catalogue:"
CASES=$((CASES + 1))
if ! printf '%s\n' "$OUT" | grep -q -E '(^| )Z1( |$)'; then
    broken "a new row of catalogue-additions.md is not read as an item"
fi
fresh; printf '| Z1 | an input | a result | the self-test |\n' >> "$W/docs/plan/catalogue-additions.md"
sed -i.bak 's|^    // E7$|    // E7, Z1|' "$W/tests/error.rs"
CASES=$((CASES + 1))
run_check --no-cargo --release --no-selftest
if [ "$STATUS" -ne 0 ]; then
    broken "a new added item with a test that names it: the release run fails"
elif [ "$VERBOSE" -eq 1 ]; then
    echo "ok  a new added item with a test that names it passes the release run"
fi

# An ID that is already an item of the proposal cannot be added again.
fresh; printf '| E7 | an input | a result | the self-test |\n' >> "$W/docs/plan/catalogue-additions.md"
must_fail "an added item with the ID of an item of the proposal" "is already an item of the proposal"

# ---------------------------------------------------------------------
# The gaps of the final security review (docs/security-review.md, S6): a
# backtrace, available_parallelism, a thread, and code in doc examples
# and in tests.
# ---------------------------------------------------------------------
fresh; probe <<'EOF'
pub(crate) fn zz_bad() {
    let _ = std::backtrace::Backtrace::capture();
}
EOF
must_fail "S6: a backtrace (reads RUST_BACKTRACE)" "no backtrace"

fresh; probe <<'EOF'
use std::backtrace as zz;
pub(crate) fn zz_bad() {
    let _ = zz::Backtrace::force_capture();
}
EOF
must_fail "S6: a backtrace through a renamed module" "no backtrace"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}
EOF
must_fail "S6: available_parallelism (opens files under /sys and /proc)" "no available_parallelism"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() {
    let _ = std::thread::spawn(|| ()).join();
}
EOF
must_fail "S6: a new thread" "no std::thread and no spawn"

fresh; probe <<'EOF'
use std::thread as zz;
pub(crate) fn zz_bad() {
    zz::scope(|_| ());
}
EOF
must_fail "S6: the thread module under another name" "no std::thread and no spawn"

fresh; probe <<'EOF'
thread_local! {
    static ZZ: core::cell::Cell<u8> = const { core::cell::Cell::new(0) };
}
pub(crate) fn zz_fine() -> u8 {
    ZZ.with(core::cell::Cell::get)
}
EOF
must_pass "S6: thread_local! is what the library may use"

# Doc examples: the reviewer's change was one hidden line in the example
# of VERSION that started a program, read HOME, opened a TCP connection
# and wrote a file. `cargo test` ran it.
VERSION_ANCHOR='/// assert_eq!(xbase::VERSION, "2026.12.0");'
grep -q -x -F -- "$VERSION_ANCHOR" "$PRISTINE/src/lib.rs" || echo "selftest: the example of VERSION in src/lib.rs moved; update these cases"

fresh; insert_after src/lib.rs "$VERSION_ANCHOR" '/// # let _ = std::process::Command::new(\"true\").status();'
must_fail "S6: a hidden doc line that starts a program" "doc examples: no child program"

fresh; insert_after src/lib.rs "$VERSION_ANCHOR" '/// # let _ = std::env::var(\"HOME\");'
must_fail "S6: a hidden doc line that reads the environment" "doc examples: no environment variable"

fresh; insert_after src/lib.rs "$VERSION_ANCHOR" '/// # let _ = std::net::TcpStream::connect(\"127.0.0.1:9\");'
must_fail "S6: a hidden doc line that opens a socket" "doc examples: no socket"

fresh; insert_after src/lib.rs "$VERSION_ANCHOR" '/// # let _ = std::fs::write(\"/tmp/zz\", \"x\");'
must_fail "S6: a hidden doc line that writes a file" "doc examples: no file system"

fresh; insert_after src/lib.rs "$VERSION_ANCHOR" '/// let _ = std::fs::read(\"/etc/hostname\");'
must_fail "S6: a visible doc line that reads a file" "doc examples: no file system"

fresh; insert_after src/lib.rs "$VERSION_ANCHOR" '/// # use std::{net::UdpSocket as Zz}; let _ = Zz::bind(\"127.0.0.1:0\");'
must_fail "S6: a socket through a braced use list with a new name" "doc examples: no socket"

fresh; insert_after src/lib.rs "$VERSION_ANCHOR" '/// # unsafe { core::hint::unreachable_unchecked() }'
must_fail "S6: unsafe in a doc example" "doc examples: no unsafe"

fresh; insert_after src/lib.rs "$VERSION_ANCHOR" '/// # std::thread::sleep(std::time::Duration::from_secs(1));'
must_fail "S6: a doc example that sleeps" "doc examples: no stdin, sleep, thread"

fresh; insert_after src/lib.rs "$VERSION_ANCHOR" '/// # std::process::exit(0);'
must_fail "S6: a doc example that ends the test program" "doc examples: no child program, exit or abort"

# The same in a module comment, in a fence with attributes, and in a
# fence of tildes.
fresh; probe <<'EOF'
//! A probe.
//!
//! ```no_run
//! let _ = std::process::Command::new("true").status();
//! ```

pub(crate) fn zz_fine() {}
EOF
must_fail "S6: a module doc example marked no_run" "doc examples: no child program"

fresh; probe <<'EOF'
/// A probe.
///
/// ```rust,should_panic
/// # fn main() { let _ = std::env::args().count(); }
/// ```
pub(crate) fn zz_fine() {}
EOF
must_fail "S6: a doc example with two attributes" "doc examples: no environment variable"

fresh; probe <<'EOF'
/// A probe.
///
/// ~~~
/// let _ = std::fs::File::open("/etc/passwd");
/// ~~~
pub(crate) fn zz_fine() {}
EOF
must_fail "S6: a doc example in a fence of tildes" "doc examples: no file system"

fresh; probe <<'EOF'
/// A probe.
///
/// ```
/// let addr = std::net::Ipv4Addr::LOCALHOST;
/// # let _ = addr;
/// ```
pub(crate) fn zz_fine() {}
EOF
must_pass "S6: the address type in a doc example is let through"

fresh; probe <<'EOF'
/// A probe. What a shell would do:
///
/// ```text
/// env HOME=/tmp process --net
/// ```
pub(crate) fn zz_fine() {}
EOF
must_pass "S6: a text fence is not code"

# The reader of doc comments must not go blind without anyone seeing it.
fresh; find "$W/src" -name '*.rs' -exec sed -i.bak 's|^\([[:space:]]*\)//[/!] ```.*$|\1// (a fence was here)|' {} +
find "$W/src" -name '*.bak' -delete
must_fail "S6: no doc example is found at all" "the reader of doc comments is broken"

# Tests.
fresh; cat >> "$W/tests/hex.rs" <<'EOF'

#[test]
fn zz_bad() {
    let _ = std::net::TcpStream::connect("127.0.0.1:9");
}
EOF
must_fail "S6: a test that opens a socket" "tests: no socket"

fresh; cat >> "$W/tests/hex.rs" <<'EOF'

#[test]
fn zz_bad() {
    use std::net::*;
    let _ = UdpSocket::bind("127.0.0.1:0");
}
EOF
must_fail "S6: a test with a glob import of std::net" "tests: no socket"

fresh; cat >> "$W/tests/hex.rs" <<'EOF'

#[test]
fn zz_bad() {
    let _ = std::process::Command::new("true").status();
}
EOF
must_fail "S6: a test outside tests/random.rs that starts a program" "tests: a child program only in tests/random.rs"

fresh; cat >> "$W/tests/common/mod.rs" <<'EOF'

pub fn zz_bad() {
    let _ = std::process::Command::new("true").status();
}
EOF
must_fail "S6: a test helper that starts a program" "tests: a child program only in tests/random.rs"

fresh; cat >> "$W/tests/hex.rs" <<'EOF'

#[test]
fn zz_bad() {
    let _ = std::fs::write("/tmp/zz", "x");
}
EOF
must_fail "S6: a test that writes a file" "tests: no write to the file system"

fresh; cat >> "$W/tests/hex.rs" <<'EOF'

#[test]
fn zz_bad() {
    let _ = std::fs::File::create("/tmp/zz");
}
EOF
must_fail "S6: a test that creates a file" "tests: no write to the file system"

fresh; cat >> "$W/tests/hex.rs" <<'EOF'

#[test]
fn zz_bad() {
    let value = 1u8;
    let _ = unsafe { core::ptr::read(&value) };
}
EOF
must_fail "S6: a test with an unsafe block" "tests: no unsafe code"

fresh; cat >> "$W/tests/hex.rs" <<'EOF'

#[test]
fn zz_fine() {
    let addr: std::net::IpAddr = "127.0.0.1".parse().unwrap();
    let _ = (addr, std::fs::read("/no/such/file"), "an unsafe character, a process");
}
EOF
must_pass "S6: a test that reads a file, parses an address and says the words in a string"

# ---------------------------------------------------------------------
# The evasions of the wave 1 review (docs/review/wave1-errors-logging.md,
# C1 to C15). Each case is what the reviewer slipped in, or a relative.
# ---------------------------------------------------------------------
MANIFEST_RULE='Cargo.toml holds a line that is not on the list'
STRAY_RULE='Rust file(s) outside src/, tests/ and tools/'
STRING_RULE='string literals and block comments'
LIB_RS_RULE='src/lib.rs holds code'
PATH_RULE='no #[path] attribute'
MACRO_ATTR_RULE='no attribute built from macro variables'
CFG_RULE='a #[cfg] condition that is not on the list'
grep -q -x -F 'path = "src/lib.rs"' "$PRISTINE/Cargo.toml" || echo "selftest: Cargo.toml has no [lib] path line any more; update the C1 cases"

# C1: a second source tree, named by `[lib] path`; src/ stays as a decoy.
fresh
cp -R "$W/src" "$W/lib2"
sed -i.bak 's|^path = "src/lib.rs"$|path = "lib2/lib.rs"|' "$W/Cargo.toml"
must_fail "C1: [lib] path points at another source tree" "$MANIFEST_RULE"

fresh
cp -R "$W/src" "$W/lib2"
must_fail "C1: a copy of the sources outside src/" "$STRAY_RULE"

fresh; printf '\n[[bin]]\nname = "zz"\npath = "tools/zz.rs"\n' >> "$W/Cargo.toml"
must_fail "C1: a [[bin]] table" "$MANIFEST_RULE"

fresh; printf '\n[[example]]\nname = "zz"\n' >> "$W/Cargo.toml"
must_fail "C1: an [[example]] table" "$MANIFEST_RULE"

fresh; printf 'test = false\n' >> "$W/Cargo.toml"
must_fail "C1: a [lib] key that is not on the list" "$MANIFEST_RULE"

fresh; sed -i.bak 's/^\[lib\]$/autoexamples = true\n\n[lib]/' "$W/Cargo.toml"
must_fail "C1: a [package] key that is not on the list" "$MANIFEST_RULE"

fresh; sed -i.bak 's/^\[lib\]$/lib.path = "tools\/zz.rs"\n\n[lib]/' "$W/Cargo.toml"
must_fail "C1: a dotted key" "$MANIFEST_RULE"

fresh; sed -i.bak 's/^\[lib\]$/description = """\nzz\n"""\n\n[lib]/' "$W/Cargo.toml"
must_fail "C1: a string over several lines in the manifest" "$MANIFEST_RULE"

fresh
mkdir -p "$W/examples"
printf 'fn main() {}\n' > "$W/examples/zz.rs"
must_fail "C1: an example cargo finds by itself (and a file without the header)" "$STRAY_RULE"

fresh
{ printf '%s\n\n' "$HEADER"; printf 'fn main() {}\n'; } > "$W/src/main.rs"
must_fail "C1: a binary target, src/main.rs" "$STRAY_RULE"

fresh
mkdir -p "$W/src/bin"
{ printf '%s\n\n' "$HEADER"; printf 'fn main() {}\n'; } > "$W/src/bin/zz.rs"
must_fail "C1: a binary target in src/bin" "$STRAY_RULE"

# What the manifest may hold still passes.
fresh; sed -i.bak 's/^\[lib\]$/keywords = ["error", "log"]\npublish = false  # not yet\n\n[lib]/' "$W/Cargo.toml"
must_pass "C1: keys on the list, a list of strings, a boolean and a comment pass"

# C2: a module from a file outside src/.
fresh
mkdir -p "$W/extra"
{ printf '%s\n\n' "$HEADER"; printf 'pub(crate) fn zz_bad() -> bool {\n    std::env::var("X").is_ok()\n}\n'; } > "$W/extra/zz.rs"
probe <<'EOF'
#[path = "../../extra/zz.rs"]
mod zz;
EOF
must_fail "C2: #[path] names a file outside src/" "$PATH_RULE"

fresh; probe <<'EOF'
#[cfg_attr(
    unix,
    path = "../../extra/zz.txt"
)]
mod zz;
EOF
must_fail "C2: path = inside cfg_attr, over several lines" "$PATH_RULE"

fresh; probe <<'EOF'
# [ path = "zz_other.txt" ]
mod zz;
EOF
must_fail "C2: #[path] with spaces" "$PATH_RULE"

# C3: a string that holds something that looks like the start of a test
# module; the real code after it would be taken for test code.
fresh; probe <<'EOF'
pub(crate) struct Zz;

impl Zz {
    pub(crate) const TEXT: &str = "

#[cfg(test)]
mod x {
";

    pub(crate) fn zz_bad() -> bool {
        std::env::var("X").is_ok()
    }
}
EOF
must_fail "C3: #[cfg(test)] inside a string literal" "$STRING_RULE"

fresh; probe <<'EOF'
pub(crate) struct Zz;

impl Zz {
    pub(crate) const TEXT: &str = r#"a "quoted" word

#[cfg(test)]
mod x {
"#;

    pub(crate) fn zz_bad() -> bool {
        std::env::var("X").is_ok()
    }
}
EOF
must_fail "C3: #[cfg(test)] inside a raw string that holds quotes" "$STRING_RULE"

fresh; probe <<'EOF'
pub(crate) struct Zz;

impl Zz {
    /*

#[cfg(test)]
mod x {
*/
    pub(crate) fn zz_bad() -> bool {
        std::env::var("X").is_ok()
    }
}
EOF
must_fail "C3: #[cfg(test)] inside a block comment" "$STRING_RULE"

fresh; probe <<'EOF'
pub(crate) fn zz_fine() -> u8 {
    1 /* a block comment in a line */
}
EOF
must_fail "C3: any block comment" "$STRING_RULE"

# C4: a string that runs over the line end, so that the next line starts
# like a comment and then holds code.
fresh; probe <<'EOF'
macro_rules! zz {
    ($($t:tt)*) => { $($t)* };
}
zz! {
    pub(crate) fn zz_bad() -> bool { let _s = "a
// "; std::env::var("X").is_ok() }
}
EOF
must_fail "C4: a line inside a string that starts like a comment" "$STRING_RULE"

fresh; probe <<'EOF'
macro_rules! zz {
    ($($t:tt)*) => { $($t)* };
}
zz! {
    pub(crate) fn zz_bad() -> bool { let _c = '"'; let _d = '\''; let _s = "a
    // "; std::env::var("X").is_ok() }
}
EOF
must_fail "C4: the same after character literals that hold quotes" "$STRING_RULE"

fresh; probe <<'EOF'
macro_rules! zz {
    ($($t:tt)*) => { $($t)* };
}
zz! {
    pub(crate) fn zz_bad() -> bool { let _r = r#"one " quote"#; let _b = b"\\"; let _s = "a\"
// "; std::env::var("X").is_ok() }
}
EOF
must_fail "C4: the same after a raw string and escaped quotes" "$STRING_RULE"

fresh; probe <<'EOF'
macro_rules! zz {
    ($($t:tt)*) => { $($t)* };
}
zz! {
    pub(crate) fn zz_bad() -> bool { let _s = r##"a
// "# "##; std::env::var("X").is_ok() }
}
EOF
must_fail "C4: the same inside a raw string with two hashes" "$STRING_RULE"

# Tokens with quotes in them are read right: nothing here is refused.
fresh; probe <<'EOF'
pub(crate) fn zz_fine<'a>(text: &'a str) -> (&'a str, usize) {
    let quote = '"';
    let tick = '\'';
    let slash = '\\';
    let wide = 'é';
    let wider = '\u{1f600}';
    let byte = b'"';
    let raw = r#"a "quoted" // word"#;
    let url = "https://example.org/a\"b";
    let bytes = b"\"//";
    let long = "a string that runs over the line end \
                and goes on here";
    let n = [quote, tick, slash, wide, wider].len()
        + usize::from(byte)
        + raw.len()
        + url.len()
        + bytes.len()
        + long.len();
    'outer: loop {
        break 'outer;
    }
    (text, n)
}
EOF
must_pass "C4: character literals, raw strings, lifetimes and a continued string pass"

# C5: a build script named by a quoted key, and by a key with an escape.
fresh; sed -i.bak 's/^\[lib\]$/"build" = "tools\/zz.rs"\n\n[lib]/' "$W/Cargo.toml"
must_fail "C5: a quoted key" "$MANIFEST_RULE"

fresh; sed -i.bak 's/^\[lib\]$/"bu\\u0069ld" = "tools\/zz.rs"\n\n[lib]/' "$W/Cargo.toml"
grep -q '^"bu.u0069ld" = ' "$W/Cargo.toml" || echo "selftest: the C5 case did not write the escaped key"
must_fail "C5: a key with a unicode escape" "$MANIFEST_RULE"

fresh; sed -i.bak "s/^\\[lib\\]\$/'build' = \"tools\\/zz.rs\"\\n\\n[lib]/" "$W/Cargo.toml"
must_fail "C5: a key in single quotes" "$MANIFEST_RULE"

fresh; sed -i.bak 's/^\[lib\]$/  build="tools\/zz.rs"\n\n[lib]/' "$W/Cargo.toml"
must_fail "C5: an indented key" "$MANIFEST_RULE"

# C6: tables with quoted names.
fresh; printf '\n["features"]\nzz = []\n' >> "$W/Cargo.toml"
must_fail "C6: a quoted table name" "$MANIFEST_RULE"

fresh; printf '\n["lints".clippy]\nunwrap_used = "allow"\n' >> "$W/Cargo.toml"
must_fail "C6: a table name that is quoted in part" "$MANIFEST_RULE"

fresh; printf '\n[package.metadata.zz]\nzz = "1"\n' >> "$W/Cargo.toml"
must_fail "C6: any table that is not [package] or [lib]" "$MANIFEST_RULE"

# C7 to C12: hidden inputs and effects under other names.
fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> bool {
    option_env!("HOME").is_some()
}
EOF
must_fail "C7: option_env!" "no option_env!"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> usize {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap_or(0)
}
EOF
must_fail "C8: stdin" "no stdin"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> bool {
    std::path::Path::new("/etc/xbase-weak").exists()
}
EOF
must_fail "C9: Path::exists" "no Path, PathBuf or file-system probe"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> bool {
    std::path::PathBuf::from("/etc/xbase-weak").is_file()
}
EOF
must_fail "C9: PathBuf::is_file" "no Path, PathBuf or file-system probe"

fresh; probe <<'EOF'
pub(crate) fn zz_bad(dir: &impl ZzDir) -> bool {
    dir.zz_entry().metadata().is_ok() || dir.zz_entry().read_link().is_ok()
}
EOF
must_fail "C9: metadata() and read_link(), without the word Path" "no Path, PathBuf or file-system probe"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> u64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs())
}
EOF
must_fail "C10: UNIX_EPOCH.elapsed() in util/" "UNIX_EPOCH and elapsed only"

fresh; probe src/random/zz_probe.rs <<'EOF'
pub(crate) fn zz_bad() -> u64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs())
}
EOF
must_fail "C10: UNIX_EPOCH.elapsed() in random/" "UNIX_EPOCH and elapsed only"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::HashMap::<u8, u8>::new().hasher().build_hasher().finish()
}
EOF
must_fail "C11: random numbers from the hasher of a HashMap" "no HashMap, HashSet or BuildHasher"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> u64 {
    use std::hash::Hasher as _;
    let set = std::collections::HashSet::<u8>::new();
    std::hash::BuildHasher::build_hasher(set.hasher()).finish()
}
EOF
must_fail "C11: the same from a HashSet" "no HashMap, HashSet or BuildHasher"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() {
    std::thread::park_timeout(core::time::Duration::from_secs(1));
}
EOF
must_fail "C12: park_timeout" "no park, wait_timeout, yield_now or handle_alloc_error"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() -> ! {
    std::alloc::handle_alloc_error(core::alloc::Layout::new::<u8>())
}
EOF
must_fail "C12: handle_alloc_error" "no park, wait_timeout, yield_now or handle_alloc_error"

fresh; probe <<'EOF'
pub(crate) fn zz_bad(pair: &(std::sync::Mutex<bool>, std::sync::Condvar)) {
    if let Ok(guard) = pair.0.lock() {
        let _ = pair.1.wait_timeout(guard, core::time::Duration::from_secs(1));
    }
}
EOF
must_fail "C12: Condvar::wait_timeout" "no park, wait_timeout, yield_now or handle_alloc_error"

fresh; probe <<'EOF'
pub(crate) fn zz_bad() {
    std::thread::yield_now();
}
EOF
must_fail "C12: yield_now" "no park, wait_timeout, yield_now or handle_alloc_error"

# C13: a lint allowance put together by a macro, so that no line says
# `allow(clippy::...)`.
fresh; probe <<'EOF'
macro_rules! zz {
    ($l:ident, $i:item) => {
        #[allow(clippy::$l)]
        $i
    };
}
zz!(
    indexing_slicing,
    pub(crate) fn zz_bad(x: &[u8]) -> u8 {
        x[0]
    }
);
EOF
must_fail "C13: #[allow(clippy::\$l)]" "$MACRO_ATTR_RULE"

fresh; probe <<'EOF'
macro_rules! zz {
    ($a:ident, $c:ident, $l:ident, $i:item) => {
        #[$a($c::$l)]
        $i
    };
}
zz!(
    allow,
    clippy,
    indexing_slicing,
    pub(crate) fn zz_bad(x: &[u8]) -> u8 {
        x[0]
    }
);
EOF
must_fail "C13: #[\$a(\$c::\$l)]" "$MACRO_ATTR_RULE"

fresh; probe <<'EOF'
macro_rules! zz {
    ($l:ident, $i:item) => {
        #[allow(
            clippy::$l
        )]
        $i
    };
}
zz!(
    indexing_slicing,
    pub(crate) fn zz_bad(x: &[u8]) -> u8 {
        x[0]
    }
);
EOF
must_fail "C13: the variable on a line of its own inside allow(...)" "$ALLOW_RULE"

fresh; probe <<'EOF'
macro_rules! zz_inner {
    ($attr:tt $i:item) => {
        # $attr
        $i
    };
}
macro_rules! zz {
    ($a:ident, $c:ident, $l:ident, $i:item) => {
        zz_inner! { [$a($c::$l)] $i }
    };
}
zz!(
    allow,
    clippy,
    indexing_slicing,
    pub(crate) fn zz_bad(x: &[u8]) -> u8 {
        x[0]
    }
);
EOF
must_fail "C13: # \$attr, the brackets passed as one token tree" "$MACRO_ATTR_RULE"

fresh; probe <<'EOF'
macro_rules! zz_inner {
    ($attr:tt $i:item) => {
        #
        $attr
        $i
    };
}
EOF
must_fail "C13: a # at the end of a line" "$MACRO_ATTR_RULE"

fresh; probe <<'EOF'
macro_rules! zz {
    ($m:meta, $i:item) => {
        #[$m]
        $i
    };
}
EOF
must_fail "C13: #[\$m] with a meta variable" "$MACRO_ATTR_RULE"

# C14: code that only another target compiles. The condition must be on
# the list, and clippy must run for a target where it is true (the cases
# that run clippy are further down, with the other stand-ins for cargo).
fresh; probe <<'EOF'
#[cfg(windows)]
pub(crate) fn zz_bad(x: &[u8], i: usize) -> u8 {
    x[i + 1] as u8 + 1
}
EOF
must_fail "C14: #[cfg(windows)]" "$CFG_RULE"

fresh; probe <<'EOF'
#[cfg(target_os = "haiku")]
pub(crate) fn zz_bad(x: &[u8], i: usize) -> u8 {
    x[i + 1] as u8 + 1
}
EOF
must_fail "C14: #[cfg(target_os = \"haiku\")]" "$CFG_RULE"

fresh; probe <<'EOF'
#[cfg(
    windows
)]
pub(crate) fn zz_bad(x: &[u8], i: usize) -> u8 {
    x[i + 1] as u8 + 1
}
EOF
must_fail "C14: a cfg over several lines" "$CFG_RULE"

fresh; probe <<'EOF'
#[cfg(any(unix, zz_never))]
pub(crate) fn zz_fine() {}
#[cfg(not(any(unix, zz_never)))]
pub(crate) fn zz_bad(x: &[u8], i: usize) -> u8 {
    x[i + 1] as u8 + 1
}
EOF
must_fail "C14: a condition that looks like a known one" "$CFG_RULE"

fresh; probe <<'EOF'
# [ cfg ( feature = "zz" ) ]
pub(crate) fn zz_bad(x: &[u8], i: usize) -> u8 {
    x[i + 1] as u8 + 1
}
EOF
must_fail "C14: a cfg with spaces" "$CFG_RULE"

fresh; probe <<'EOF'
#[cfg(unix)] #[cfg(zz_never)]
pub(crate) fn zz_bad(x: &[u8], i: usize) -> u8 {
    x[i + 1] as u8 + 1
}
EOF
must_fail "C14: a second cfg on the line of a known one" "$CFG_RULE"

fresh; probe <<'EOF'
#[cfg(unix)]
pub(crate) fn zz_fine() {}
#[cfg(not(unix))]
pub(crate) fn zz_fine() {}
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
pub(crate) fn zz_more() {}
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub(crate) fn zz_more() {}
EOF
must_pass "C14: the known conditions pass"

# C15: code in the crate root, which the layer rule cannot place.
fresh
cat >> "$W/src/lib.rs" <<'EOF'

mod zz {
    pub(crate) fn zz() {
        crate::info!("xbase logs");
    }
}
EOF
must_fail "C15: an inline module in lib.rs that logs" "$LIB_RS_RULE"

fresh
cat >> "$W/src/lib.rs" <<'EOF'

pub(crate) fn zz() {
    crate::info!("xbase logs");
}
EOF
must_fail "C15: a function in lib.rs" "$LIB_RS_RULE"

fresh
cat >> "$W/src/lib.rs" <<'EOF'

#[macro_use]
mod zz;
EOF
must_fail "C15: an outer attribute in lib.rs" "$LIB_RS_RULE"

fresh
cat >> "$W/src/lib.rs" <<'EOF'

pub use error::{Error as Zz}; fn zz() { crate::info!("x"); }
EOF
must_fail "C15: code after a re-export on the same line" "$LIB_RS_RULE"

fresh
cat >> "$W/src/lib.rs" <<'EOF'

static ZZ: std::sync::Mutex<u8> = std::sync::Mutex::new(0);
EOF
must_fail "C15: a static in lib.rs" "$LIB_RS_RULE"

fresh
insert_after src/lib.rs '        clippy::arithmetic_side_effects' '    ), allow(clippy::arithmetic_side_effects'
must_fail "C15: a second lint level inside the lint block of lib.rs" "$LIB_RS_RULE"

# ---------------------------------------------------------------------
# A tool that is not installed is not a pass
# ---------------------------------------------------------------------
# A stand-in for cargo that builds and tests nothing and has neither
# clippy nor rustfmt.
STUB="$TMP/stub"
mkdir -p "$STUB"
cat > "$STUB/cargo" <<'EOF'
#!/bin/sh
case "$1" in
    clippy|fmt) exit 101 ;;
    *) exit 0 ;;
esac
EOF
chmod +x "$STUB/cargo"

fresh
CASES=$((CASES + 1))
OUT=$(cd "$W" && PATH="$STUB:$PATH" bash tools/check.sh 2>&1)
STATUS=$?
if [ "$STATUS" -eq 0 ]; then
    broken "missing clippy and rustfmt: check.sh passed"
elif ! printf '%s\n' "$OUT" | grep -q 'FAIL  clippy is not installed' ||
     ! printf '%s\n' "$OUT" | grep -q 'FAIL  rustfmt is not installed'; then
    broken "missing clippy and rustfmt: no FAIL line for each tool"
elif [ "$VERBOSE" -eq 1 ]; then
    echo "ok  missing clippy and rustfmt fail"
fi

CASES=$((CASES + 1))
OUT=$(cd "$W" && PATH="$STUB:$PATH" bash tools/check.sh --allow-missing-tools 2>&1)
STATUS=$?
if [ "$STATUS" -ne 0 ]; then
    broken "--allow-missing-tools: check.sh failed"
elif printf '%s\n' "$OUT" | tail -1 | grep -q 'all checks passed'; then
    broken "--allow-missing-tools: the last line claims that all checks passed"
elif ! printf '%s\n' "$OUT" | tail -1 | grep -q 'NOT RUN: clippy rustfmt'; then
    broken "--allow-missing-tools: the last line does not name the checks that did not run"
elif [ "$VERBOSE" -eq 1 ]; then
    echo "ok  --allow-missing-tools reports what did not run"
fi

# A stand-in that has clippy and rustfmt, but no Rust 1.85.0 toolchain,
# and a rustup that knows no extra target.
OLD="$TMP/stub-no-msrv"
mkdir -p "$OLD"
cat > "$OLD/cargo" <<'EOF'
#!/bin/sh
case "$1" in
    +*) exit 1 ;;
    *) exit 0 ;;
esac
EOF
cat > "$OLD/rustup" <<'EOF'
#!/bin/sh
exit 0
EOF
chmod +x "$OLD/cargo" "$OLD/rustup"

fresh
CASES=$((CASES + 1))
OUT=$(cd "$W" && PATH="$OLD:$PATH" bash tools/check.sh 2>&1)
STATUS=$?
if [ "$STATUS" -ne 0 ]; then
    broken "no Rust 1.85.0 and no other target, day to day: check.sh failed"
elif printf '%s\n' "$OUT" | tail -1 | grep -q 'all checks passed'; then
    broken "no Rust 1.85.0 and no other target: the last line claims that all checks passed"
elif ! printf '%s\n' "$OUT" | tail -1 | grep -q 'NOT RUN: rust-1.85.0 target-x86_64-pc-windows-msvc target-aarch64-apple-darwin target-wasm32-unknown-unknown'; then
    broken "no Rust 1.85.0 and no other target: the last line does not name the checks that did not run"
elif [ "$VERBOSE" -eq 1 ]; then
    echo "ok  a missing Rust 1.85.0 and missing targets are reported as NOT RUN"
fi

CASES=$((CASES + 1))
OUT=$(cd "$W" && PATH="$OLD:$PATH" bash tools/check.sh --release --no-selftest 2>&1)
STATUS=$?
if [ "$STATUS" -eq 0 ]; then
    broken "no Rust 1.85.0 at release: check.sh passed"
elif ! printf '%s\n' "$OUT" | grep -q 'FAIL  rust-1.85.0 is not installed' ||
     ! printf '%s\n' "$OUT" | grep -q 'FAIL  target-wasm32-unknown-unknown is not installed'; then
    broken "no Rust 1.85.0 at release: no FAIL line for the toolchain and for a target"
elif [ "$VERBOSE" -eq 1 ]; then
    echo "ok  a missing Rust 1.85.0 and missing targets fail at release"
fi

# C14 of the wave 1 review: clippy is asked for each of the other
# targets, with warnings denied. A stand-in for cargo writes down how it
# was called.
ASK="$TMP/stub-asks"
mkdir -p "$ASK"
cat > "$ASK/cargo" <<EOF
#!/bin/sh
echo "\$*" >> "$TMP/cargo-calls"
[ "\$1" = doc ] && echo "doc with RUSTDOCFLAGS=\$RUSTDOCFLAGS" >> "$TMP/cargo-calls"
exit 0
EOF
cat > "$ASK/rustup" <<'EOF'
#!/bin/sh
printf 'x86_64-pc-windows-msvc\naarch64-apple-darwin\nwasm32-unknown-unknown\n'
EOF
chmod +x "$ASK/cargo" "$ASK/rustup"

fresh
CASES=$((CASES + 1))
: > "$TMP/cargo-calls"
OUT=$(cd "$W" && PATH="$ASK:$PATH" bash tools/check.sh 2>&1)
STATUS=$?
asked=1
for target in x86_64-pc-windows-msvc aarch64-apple-darwin wasm32-unknown-unknown; do
    grep -q -x -F -- "clippy --quiet --target $target -- -D warnings" "$TMP/cargo-calls" || asked=0
done
if [ "$STATUS" -ne 0 ]; then
    broken "C14: clippy for the other targets: check.sh failed with a cargo that always succeeds"
elif [ "$asked" -ne 1 ]; then
    broken "C14: check.sh did not run clippy with -D warnings for each of the three other targets"
elif [ "$VERBOSE" -eq 1 ]; then
    echo "ok  C14: clippy is run for each of the other targets"
fi

# The doc step denies warnings, whatever RUSTDOCFLAGS the caller has set:
# the stand-in saw `-D warnings` and nothing else.
CASES=$((CASES + 1))
: > "$TMP/cargo-calls"
OUT=$(cd "$W" && RUSTDOCFLAGS="--cap-lints allow" PATH="$ASK:$PATH" bash tools/check.sh 2>&1)
if ! grep -q -x -F -- "doc with RUSTDOCFLAGS=-D warnings" "$TMP/cargo-calls"; then
    broken "the doc step does not run cargo doc with RUSTDOCFLAGS=-D warnings"
elif [ "$VERBOSE" -eq 1 ]; then
    echo "ok  the doc step runs cargo doc with RUSTDOCFLAGS=-D warnings"
fi

# And for real: a redundant link in the docs of a public module is a
# rustdoc warning. check.sh must fail on it, also when the docs were built
# without the flag just before (a cached build must not hide it). Only
# `cargo doc` is passed on to the real cargo.
DOC_CARGO=$(command -v cargo || true)
if [ -n "$DOC_CARGO" ]; then
    DOCS="$TMP/stub-real-doc"
    mkdir -p "$DOCS"
    cat > "$DOCS/cargo" <<EOF
#!/bin/sh
case "\$1" in
    doc) exec "$DOC_CARGO" "\$@" ;;
    *) exit 0 ;;
esac
EOF
    cp "$ASK/rustup" "$DOCS/rustup"
    chmod +x "$DOCS/cargo" "$DOCS/rustup"
    fresh
    grep -q '^//! Logging: ' "$W/src/log/mod.rs" || echo "selftest: the first doc line of src/log/mod.rs moved; update this case"
    sed -i.bak 's|^//! Logging: \(.*\)$|//! Logging ([`crate::Error`](crate::Error)): \1|' "$W/src/log/mod.rs"
    rm -f "$W/src/log/mod.rs.bak"
    (cd "$W" && CARGO_TARGET_DIR="$TMP/target-doc" "$DOC_CARGO" doc --quiet --no-deps >/dev/null 2>&1)
    OUT=$(cd "$W" && CARGO_TARGET_DIR="$TMP/target-doc" PATH="$DOCS:$PATH" bash tools/check.sh 2>&1)
    STATUS=$?
    judge "a rustdoc warning (a redundant link), after a build of the docs without the flag" "cargo doc (warnings denied)"
    OUT=$(cd "$W" && CARGO_TARGET_DIR="$TMP/target-doc" PATH="$DOCS:$PATH" bash tools/check.sh 2>&1)
    STATUS=$?
    judge "the same rustdoc warning on a second run" "cargo doc (warnings denied)"
    fresh
    CASES=$((CASES + 1))
    OUT=$(cd "$W" && CARGO_TARGET_DIR="$TMP/target-doc" PATH="$DOCS:$PATH" bash tools/check.sh 2>&1)
    STATUS=$?
    if [ "$STATUS" -ne 0 ]; then
        broken "the unchanged sources fail the doc step"
    elif [ "$VERBOSE" -eq 1 ]; then
        echo "ok  the unchanged sources pass the doc step"
    fi
fi

# The same stand-in, but clippy fails for one target: that is a failure.
FAILS="$TMP/stub-clippy-fails"
mkdir -p "$FAILS"
cat > "$FAILS/cargo" <<'EOF'
#!/bin/sh
case "$*" in
    "clippy --quiet --target wasm32-unknown-unknown -- -D warnings") exit 101 ;;
    *) exit 0 ;;
esac
EOF
cp "$ASK/rustup" "$FAILS/rustup"
chmod +x "$FAILS/cargo" "$FAILS/rustup"

fresh
OUT=$(cd "$W" && PATH="$FAILS:$PATH" bash tools/check.sh 2>&1)
STATUS=$?
judge "C14: clippy fails for one of the other targets" "cargo clippy --target wasm32-unknown-unknown"

# And for real, when clippy and the Windows target are installed: an index
# and an addition in a file that only a target without Unix compiles. The
# host run of clippy cannot see it. Every other cargo step is skipped by
# the stand-in, so the one FAIL line is the one that matters.
REAL_CARGO=$(command -v cargo || true)
if [ -n "$REAL_CARGO" ] && cargo clippy --version >/dev/null 2>&1 &&
   rustup target list --installed 2>/dev/null | grep -q -x x86_64-pc-windows-msvc; then
    REAL="$TMP/stub-real-clippy"
    mkdir -p "$REAL"
    cat > "$REAL/cargo" <<EOF
#!/bin/sh
case "\$*" in
    "clippy --version") exec "$REAL_CARGO" clippy --version ;;
    "clippy --quiet --target x86_64-pc-windows-msvc -- -D warnings") exec "$REAL_CARGO" "\$@" ;;
    *) exit 0 ;;
esac
EOF
    chmod +x "$REAL/cargo"
    fresh
    insert_after src/random/os_unsupported.rs '    buf.fill(0);' '    let _first = buf[0] + 1;'
    OUT=$(cd "$W" && CARGO_TARGET_DIR="$TMP/target-c14" PATH="$REAL:$PATH" bash tools/check.sh 2>&1)
    STATUS=$?
    judge "C14: an index behind cfg(not(unix)) is found by clippy for Windows" "cargo clippy --target x86_64-pc-windows-msvc"
    # The unchanged file passes the same run, so the failure is the index.
    fresh
    CASES=$((CASES + 1))
    OUT=$(cd "$W" && CARGO_TARGET_DIR="$TMP/target-c14" PATH="$REAL:$PATH" bash tools/check.sh 2>&1)
    STATUS=$?
    if [ "$STATUS" -ne 0 ]; then
        broken "C14: the unchanged sources fail clippy for Windows"
    elif [ "$VERBOSE" -eq 1 ]; then
        echo "ok  C14: the unchanged sources pass clippy for Windows"
    fi
else
    echo "selftest: clippy or the Windows target is not installed; the real C14 case did not run"
fi

# An option that does not exist is an error, not a silent pass.
CASES=$((CASES + 1))
OUT=$(cd "$W" && bash tools/check.sh --no-cargoo 2>&1)
STATUS=$?
if [ "$STATUS" -eq 0 ]; then
    broken "an unknown option: check.sh passed"
elif [ "$VERBOSE" -eq 1 ]; then
    echo "ok  an unknown option is refused"
fi

if [ "$BROKEN" -ne 0 ]; then
    echo "check-selftest: $BROKEN of $CASES cases FAILED"
    exit 1
fi
echo "$CASES cases, check.sh refused every evasion"
