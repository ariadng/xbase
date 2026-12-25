#!/usr/bin/env bash
# xbase repository checks (PLAN.md sections 2, 5 and 9; proposal section 8.6).
#
#   tools/check.sh             build, test, doc, clippy, fmt, Rust 1.85.0, the three
#                              other targets, rule checks; stubs and catalogue items
#                              without a test are reported
#   tools/check.sh --release   as above; a remaining stub, a catalogue item without a
#                              test and a check that could not run are failures, and
#                              the self-test of this script (tools/check-selftest.sh) runs
#   tools/check.sh --no-cargo  rule checks only (fast; no build, test, clippy or fmt)
#   tools/check.sh --verbose   also list every stub and every catalogue item without a test
#   tools/check.sh --allow-missing-tools
#                              a missing clippy or rustfmt is reported, not a failure
#   tools/check.sh --no-selftest
#                              with --release: do not run the self-test (the self-test
#                              uses this to run the release rules on its copies)
#
# Exit status is 0 only when every check passes. A check that could not run
# (clippy or rustfmt not installed) is a failure unless --allow-missing-tools
# is given, and the last line then says which checks did not run. The Rust
# 1.85.0 toolchain and the three other targets are optional day to day and
# required with --release.
#
# What the rule checks look at, and what they do not:
#
# - "Library code" is every line of src/**/*.rs that is not a `//` comment
#   line and not inside a test module. A test module is exactly:
#       <blank line>
#       #[cfg(test)]
#       mod <name> {            (or `pub(crate) mod <name> {`)
#           ...lines that are blank or indented...
#       }
#   at column 0, with nothing but comments and further such modules after
#   it. Anything else is refused (see test_module_errors), so nothing can
#   hide behind a `#[cfg(test)]` line. `rustfmt::skip` is refused from the
#   first test module on, and `cargo fmt --check` keeps the layout.
# - Words are matched with word boundaries on the whole line, strings
#   included: `unwrap` is refused as a method, as a path (`Option::unwrap`),
#   in a `use` list and in a string. That is deliberate; reword the string.
#   Doc comments are comments to these rules.
# - The examples inside doc comments are code all the same: `cargo test`
#   runs each of them on the machine of whoever tests the crate, also the
#   lines that a leading `#` hides from the rendered page. So
#   doc_example_code() reads every line inside a code fence of a `///` or
#   `//!` comment (hidden lines included, fences marked `text` left out),
#   and a short word list is refused there: nothing that starts a program,
#   opens a socket, reads the environment or touches a file. tests/ gets a
#   rule of the same kind (test_code): no socket anywhere, no write to the
#   file system, no `unsafe`, and a child program only in the one file
#   that needs it. (Final security review, S6.)
# - Indexing, slicing, casts and arithmetic cannot be found by a grep. They
#   are left to clippy, and this script makes sure clippy is really asked:
#   the `deny(...)` block of src/lib.rs must be there verbatim, and every
#   `allow`/`expect` attribute that names a clippy lint must be listed, with
#   its file and count, in tools/clippy-allow.txt.
# - Layering reads `crate::<name>` paths. So that it can read all of them,
#   the forms it cannot read are refused: `crate::{...}`, `crate::*`,
#   `crate ::`, `use crate as`, `super::` in a file that sits directly under
#   src/ or is a `mod.rs`, `super::super`, `extern crate` and the crate's
#   own name as a path.
# - The rules above read lines. So that a line always is what it looks
#   like, string_errors() reads library code token by token (strings, raw
#   strings, character literals, `//` comments) and refuses a string
#   literal that carries a comment-like or `#[cfg`-like line inside it, and
#   every block comment.
# - src/lib.rs is not skipped: it may hold only inner attributes, module
#   declarations, `pub use` lines and the `VERSION` constant
#   (lib_rs_errors), so no code can live there unseen by the layer rule.
# - Cargo.toml is read against a list of the tables and keys it may hold
#   (manifest_errors); everything else in it is refused, however it is
#   spelled.

set -u
cd "$(dirname "$0")/.."

RELEASE=0
RUN_CARGO=1
VERBOSE=0
ALLOW_MISSING_TOOLS=0
RUN_SELFTEST=1
for arg in "$@"; do
    case "$arg" in
        --release) RELEASE=1 ;;
        --no-cargo) RUN_CARGO=0 ;;
        --verbose) VERBOSE=1 ;;
        --allow-missing-tools) ALLOW_MISSING_TOOLS=1 ;;
        --no-selftest) RUN_SELFTEST=0 ;;
        *) echo "unknown option: $arg" >&2; exit 2 ;;
    esac
done

MSRV=1.85.0
OTHER_TARGETS="x86_64-pc-windows-msvc aarch64-apple-darwin wasm32-unknown-unknown"

FAILED=0
NOT_RUN=""
pass() { printf '  ok    %s\n' "$1"; }
fail() { printf '  FAIL  %s\n' "$1"; FAILED=1; }
info() { printf '  info  %s\n' "$1"; }
show() { printf '%s\n' "$1" | sed 's/^/          /' | head -"${2:-20}"; }

# The line that starts a test module, and the line that must follow it.
# No backslash in either: `awk -v` reads escapes, and mawk and gawk differ there.
TEST_ATTR='^#[[]cfg[(]test[)][]][[:space:]]*$'
TEST_MOD='^(pub[(]crate[)] )?mod [A-Za-z_0-9]+ [{][[:space:]]*$'

# Prints the library code of every source file as "path:line:text": no test
# modules, no `//` comment lines, and no trailing `// ...` comment (cut only
# when no double quote follows it, so a `//` inside a string literal stays).
#
# Test code is everything from the first line that is exactly `#[cfg(test)]`.
# That such a line really starts a test module, and that the module really
# is the rest of the file, is checked by test_module_errors.
library_code() {
    find src -name '*.rs' -print0 | sort -z | xargs -0 awk -v test_attr="$TEST_ATTR" '
        FNR == 1 { in_tests = 0 }
        $0 ~ test_attr { in_tests = 1 }
        in_tests { next }
        /^[[:space:]]*\/\// { next }
        {
            line = $0
            sub(/[[:space:]]\/\/[^"]*$/, "", line)
            printf "%s:%d:%s\n", FILENAME, FNR, line
        }
    '
}

# Prints "path:line: reason" for every place where the shape of a test
# module is not the one described at the top of this file:
#
# - `#[cfg(test)]` at column 0 that is not alone on its line, not preceded
#   by a blank line, or not followed by the `mod <name> {` line;
# - inside the module, a line that is neither blank nor indented (the module
#   ends at the first `}` at column 0, so such a line would be code that
#   library_code() takes for test code);
# - after the module, anything but blank lines, comments and another module;
# - a module that is not closed before the file ends;
# - the word `rustfmt` at or after the first test module, or `#![rustfmt`
#   anywhere (an unformatted region could keep an early closing brace
#   indented, which is the one way around the rules above).
test_module_errors() {
    find src -name '*.rs' -print0 | sort -z | xargs -0 awk -v test_attr="$TEST_ATTR" -v test_mod="$TEST_MOD" '
        function report(why) { printf "%s:%d: %s: %s\n", FILENAME, FNR, why, $0 }
        function at_end() {
            if (state == 1) printf "%s: `#[cfg(test)]` is the last line\n", last_file
            if (state == 2) printf "%s: the test module is not closed by a `}` at column 0\n", last_file
        }
        FNR == 1 { at_end(); state = 0; seen = 0; prev = ""; last_file = FILENAME }
        /#!\[[[:space:]]*rustfmt/ { report("file-wide rustfmt attribute") }
        seen && /rustfmt/ { report("rustfmt attribute in or after a test module") }
        state == 1 {
            if ($0 ~ test_mod) { state = 2 } else { report("`#[cfg(test)]` is not followed by `mod <name> {`"); state = 3 }
            prev = $0; next
        }
        state == 2 {
            if ($0 ~ /^\}[[:space:]]*$/) { state = 3 }
            else if ($0 !~ /^[[:space:]]*$/ && $0 !~ /^[ \t]/) { report("unindented line inside a test module") }
            prev = $0; next
        }
        /^[[:space:]]*#\[cfg\(test\)\]/ && $0 !~ test_attr { report("`#[cfg(test)]` must be alone on its line, at column 0") }
        $0 ~ test_attr {
            if (FNR > 1 && prev !~ /^[[:space:]]*$/) report("`#[cfg(test)]` is not preceded by a blank line")
            state = 1; seen = 1; prev = $0; next
        }
        state == 3 {
            if ($0 !~ /^[[:space:]]*$/ && $0 !~ /^[[:space:]]*\/\//) report("code after a test module")
        }
        { prev = $0 }
        END { at_end() }
    '
}

# Prints "path:line:lint" for every lint named inside an `allow(...)` or
# `expect(...)` in library code, also when the attribute runs over several
# lines or sits inside `cfg_attr(...)`. Only lints that matter here are
# printed: every `clippy::` lint or group, and the rustc lints that would
# switch a whole class of checks off.
lint_allowances() {
    library_code | awk '
        # Scans `text` for allow(...)/expect(...) groups. Returns 0 when
        # every group is closed, 1 when the last one needs more lines.
        # With emit, prints the lints of every closed group.
        function scan(text, emit, where,    rest, i, n, c, depth, group, lint) {
            rest = text
            while (match(rest, /(allow|expect)[[:space:]]*\(/)) {
                i = RSTART + RLENGTH
                n = length(rest)
                depth = 1
                group = ""
                while (i <= n && depth > 0) {
                    c = substr(rest, i, 1)
                    if (c == "(") depth++
                    else if (c == ")") depth--
                    if (depth > 0) group = group c
                    i++
                }
                if (depth > 0) return 1
                if (emit) {
                    # A macro variable inside the group could stand for
                    # any lint (wave 1 review, evasion C13).
                    if (index(group, "$")) printf "%s:macro-variable-in-a-lint-attribute\n", where
                    while (match(group, /clippy[[:space:]]*::[[:space:]]*[A-Za-z0-9_]+/)) {
                        lint = substr(group, RSTART, RLENGTH)
                        gsub(/[[:space:]]/, "", lint)
                        printf "%s:%s\n", where, lint
                        group = substr(group, RSTART + RLENGTH)
                    }
                    if (group ~ /(^|[^A-Za-z0-9_:])(warnings|unsafe_code|missing_docs|unused_must_use|arithmetic_overflow|unconditional_panic)([^A-Za-z0-9_]|$)/)
                        printf "%s:rustc-lint-that-must-stay-on\n", where
                }
                rest = substr(rest, i)
            }
            return 0
        }
        function flush() {
            if (pending != "") scan(pending, 1, where)
            pending = ""
            lines = 0
        }
        {
            # "path:line:text"; a path holds no colon.
            first = index($0, ":")
            path = substr($0, 1, first - 1)
            rest = substr($0, first + 1)
            second = index(rest, ":")
            number = substr(rest, 1, second - 1)
            text = substr(rest, second + 1)
            if (pending != "" && path != pending_path) flush()
            if (pending == "") {
                if (text !~ /(allow|expect)[[:space:]]*\(/) next
                pending = text
                pending_path = path
                where = path ":" number
                lines = 1
            } else {
                pending = pending " " text
                lines++
            }
            # An attribute never runs over more than a few lines.
            if (scan(pending, 0, where) == 0 || lines >= 40) flush()
        }
        END { flush() }
    '
}

# Prints "path:line: reason: text" for every place where the line-based
# readers above could be told a wrong story by a string literal or a block
# comment (wave 1 review, evasions C3 and C4):
#
# - a line that begins inside a string literal and starts like a `//`
#   comment (library_code() would drop it, with the code that follows the
#   closing quote on the same line);
# - a line that begins inside a string literal and starts like a `#[cfg`
#   attribute (a `#[cfg(test)]` there would end the library code for
#   library_code());
# - a block comment (`/* ... */`): no reader here understands one;
# - a string literal that is still open where the test module starts, or
#   at the end of the file.
#
# It reads library code only (up to the first real `#[cfg(test)]` line)
# and knows the token forms of Rust that hold a double quote: "...",
# b"...", c"...", r"...", r#"..."#, br#"..."#, cr#"..."#, and the
# character literals '"' and '\"'. Bytes are read as bytes (LC_ALL=C), so
# a character of several bytes cannot shift a position.
string_errors() {
    find src -name '*.rs' -print0 | sort -z | LC_ALL=C xargs -0 awk -v test_attr="$TEST_ATTR" '
        function report(why) { printf "%s:%d: %s: %s\n", FILENAME, FNR, why, $0 }
        function at_end() {
            if (state != 0 && last_file != "") printf "%s: a string literal is still open where the library code ends\n", last_file
        }
        FNR == 1 { at_end(); state = 0; in_tests = 0; last_file = FILENAME }
        in_tests { next }
        state == 0 && $0 ~ test_attr { in_tests = 1; next }
        {
            line = $0
            n = length(line)
            if (state != 0) {
                if (line ~ /^[[:space:]]*\/\//) report("a line inside a string literal starts like a comment")
                if (line ~ /^[[:space:]]*#[[:space:]]*!?[[:space:]]*\[[[:space:]]*cfg/) report("a line inside a string literal starts like a `#[cfg` attribute")
            }
            i = 1
            while (i <= n) {
                c = substr(line, i, 1)
                if (state == 1) {
                    # In "...": a backslash takes the next byte with it.
                    if (c == "\\") { i += 2; continue }
                    if (c == "\"") state = 0
                    i++
                    continue
                }
                if (state == 2) {
                    # In r#"..."#: only the quote with its hashes ends it.
                    if (c == "\"" && substr(line, i + 1, hashes) == closing) { state = 0; i += 1 + hashes; continue }
                    i++
                    continue
                }
                if (c == "/") {
                    d = substr(line, i + 1, 1)
                    if (d == "/") break
                    if (d == "*") { report("a block comment (write `//`; the rule checks cannot read `/* */`)"); break }
                }
                if (c == "\"") {
                    # The hashes and the letters right before the quote
                    # say whether this is a raw string.
                    j = i - 1
                    hashes = 0
                    while (j >= 1 && substr(line, j, 1) == "#") { hashes++; j-- }
                    e = j
                    while (j >= 1 && substr(line, j, 1) ~ /[A-Za-z0-9_]/) j--
                    prefix = substr(line, j + 1, e - j)
                    if (prefix == "r" || prefix == "br" || prefix == "cr") {
                        state = 2
                        closing = ""
                        for (k = 0; k < hashes; k++) closing = closing "#"
                    } else {
                        state = 1
                    }
                    i++
                    continue
                }
                if (c == "\047") {
                    d = substr(line, i + 1, 1)
                    if (d == "\\") {
                        # An escaped character literal: it ends at the
                        # first quote after the escaped byte.
                        j = i + 3
                        while (j <= n && substr(line, j, 1) != "\047") j++
                        i = j + 1
                        continue
                    }
                    # A literal of one character (one ASCII byte, or two
                    # to four bytes that are not ASCII); else a lifetime.
                    for (len = 1; len <= 4; len++) if (substr(line, i + 1 + len, 1) == "\047") break
                    if (len == 1 || (len <= 4 && substr(line, i + 1, len) !~ /[ -~]/)) { i += len + 2; continue }
                }
                i++
            }
        }
        END { at_end() }
    '
}

# Prints "line: reason: text" for every line of src/lib.rs that is not one
# of the few things the crate root may hold (wave 1 review, evasion C15):
# inner attributes (`#![...]`), `mod x;` and `pub mod x;`, `pub use ...;`
# and the one `VERSION` constant. The layer rule cannot give lib.rs a
# layer, so lib.rs may hold no code at all: no function, no inline module,
# no macro call, no outer attribute (`#[path]`, `#[cfg]`, `#[macro_use]`).
lib_rs_errors() {
    awk '
        function report(why) { printf "src/lib.rs:%d: %s: %s\n", NR, why, $0 }
        /^[[:space:]]*\/\// { next }
        /^[[:space:]]*$/ { next }
        attr {
            # Inside a `#![...]` that runs over several lines: only lint
            # names, `not(test)`, `deny(` and closing brackets.
            if ($0 ~ /\]/) { attr = 0; if ($0 !~ /^[[:space:]]*\)*\][[:space:]]*$/) report("text after the end of an attribute") }
            else if ($0 !~ /^[[:space:]]*(not\(test\),|deny\(|clippy::[a-z_]+,?|\),?)[[:space:]]*$/) report("not a line of the lint block")
            next
        }
        /^#!\[[^]]*\][[:space:]]*$/ { next }
        /^#!\[cfg_attr\($/ { attr = 1; next }
        /^(pub )?mod [a-z][a-z0-9_]*;[[:space:]]*$/ { next }
        /^pub use [a-z][a-z0-9_]*::(\{[A-Za-z0-9_, ]+\}|[A-Za-z][A-Za-z0-9_]*);[[:space:]]*$/ { next }
        /^pub const VERSION: &str = env!\("CARGO_PKG_VERSION"\);[[:space:]]*$/ { next }
        { report("the crate root may hold only inner attributes, `mod`, `pub use` and `VERSION`") }
        END { if (attr) print "src/lib.rs: an attribute is not closed" }
    ' src/lib.rs
}

# Prints "line: reason: text" for every line of Cargo.toml that is not on
# the list of what the manifest may hold (wave 1 review, evasions C1, C5
# and C6). The older checks search the manifest for forbidden words; a
# quoted key ("build"), a key with an escape ("bu\u0069ld") and a quoted
# table name (["features"]) spell the same things without the words. So
# this one works the other way round: a line is either
#     [package]   or   [lib]
#     <key on the list> = "<text without quote or backslash>"
#     <key on the list> = true | false | ["...", "..."]
# or it is refused. `path` is allowed in [lib] with the one value
# "src/lib.rs": any other value would build a tree that no check reads.
manifest_errors() {
    awk '
        function report(why) { printf "%d: %s: %s\n", NR, why, $0 }
        {
            line = $0
            if (line ~ /\\/) { report("a backslash (escapes can spell a forbidden key)"); next }
            sub(/[[:space:]]*#.*$/, "", line)
            if (line ~ /^[[:space:]]*$/) next
            if (line == "[package]") { table = "package"; next }
            if (line == "[lib]") { table = "lib"; next }
            if (line ~ /^[[:space:]]*\[/) { table = "?"; report("a table other than [package] and [lib]"); next }
            if (!match(line, /^[a-z][a-z-]*[[:space:]]*=[[:space:]]*/)) { report("not a plain `key = value` line (a quoted, dotted or indented key is refused)"); next }
            key = substr(line, 1, RLENGTH)
            sub(/[[:space:]]*=[[:space:]]*$/, "", key)
            value = substr(line, RLENGTH + 1)
            if (value !~ /^"[^"]*"$/ && value !~ /^(true|false)$/ && value !~ /^\[("[^"]*"(,[[:space:]]*"[^"]*")*)?\]$/) { report("a value that is not one plain string, a boolean or a list of plain strings"); next }
            if (table == "package" && key ~ /^(name|version|edition|rust-version|description|license|repository|homepage|documentation|readme|keywords|categories|authors|publish|exclude)$/) next
            if (table == "lib" && key == "name") next
            if (table == "lib" && key == "path") { if (value != "\"src/lib.rs\"") report("[lib] path must be \"src/lib.rs\""); next }
            report("a key that is not on the list for its table")
        }
    ' Cargo.toml
}

# check_absent <description> <extended regex> [<regex of paths to exempt>]
# Prints "path:line:text" for every line of code inside a doc comment of a
# source file: the lines between two fence lines (```) of a run of `///`
# or `//!` lines. A line that starts with `# ` is hidden from the rendered
# page and still compiled and run, so it is printed like any other. A
# fence that names something that is not Rust (```text, ```sh) is not
# code and is left out; a fence with no name, or with one of the rustdoc
# attributes, is Rust. A run of doc lines that ends inside a fence ends
# the fence.
doc_example_code() {
    find src -name '*.rs' -print0 | sort -z | xargs -0 awk '
        FNR == 1 { fence = 0; rust = 0 }
        {
            line = $0
            if (line !~ /^[[:space:]]*\/\/[\/!]/) { fence = 0; next }
            sub(/^[[:space:]]*\/\/[\/!] ?/, "", line)
            if (line ~ /^[[:space:]]*(```|~~~)/) {
                if (!fence) {
                    fence = 1
                    tag = line
                    sub(/^[[:space:]]*(```|~~~)[`~]*/, "", tag)
                    gsub(/[[:space:]{}.]/, "", tag)
                    rust = (tag == "" || tag ~ /^(rust|no_run|should_panic|compile_fail|ignore|test_harness|edition[0-9]+|standalone_crate|E[0-9]+)(,(rust|no_run|should_panic|compile_fail|ignore|test_harness|edition[0-9]+|standalone_crate|E[0-9]+))*$/)
                } else {
                    fence = 0
                }
                next
            }
            if (fence && rust) printf "%s:%d:%s\n", FILENAME, FNR, line
        }
    '
}

# Prints "path:line:text" for every line of tests/**/*.rs that is not a
# `//` comment line.
test_code() {
    [ -d tests ] || return 0
    find tests -name '*.rs' -print0 | sort -z | xargs -0 awk '
        /^[[:space:]]*\/\// { next }
        { printf "%s:%d:%s\n", FILENAME, FNR, $0 }
    '
}

# check_absent_in <text> <label> <extended regex> [<allowed path regex>]:
# as check_absent, for other code than the library code (doc examples,
# tests).
check_absent_in() {
    local hits
    hits=$(printf '%s\n' "$1" | grep -E -- "$3" || true)
    if [ -n "${4:-}" ]; then
        hits=$(printf '%s\n' "$hits" | grep -v -E -- "$4" || true)
    fi
    if [ -z "$hits" ]; then
        pass "$2"
    else
        fail "$2"
        show "$hits"
    fi
}

check_absent() {
    local hits
    hits=$(printf '%s\n' "$LIB" | grep -E -- "$2" || true)
    if [ -n "${3:-}" ]; then
        hits=$(printf '%s\n' "$hits" | grep -v -E -- "$3" || true)
    fi
    if [ -z "$hits" ]; then
        pass "$1"
    else
        fail "$1"
        show "$hits"
    fi
}

# not_run <name> <what is not checked>: an optional check that cannot run.
# It is reported, named on the last line, and a failure with --release.
not_run() {
    NOT_RUN="$NOT_RUN $1"
    if [ "$RELEASE" -eq 1 ]; then
        fail "$1 is not installed: $2 cannot be checked (required with --release)"
    else
        info "$1 is not installed: $2 NOT RUN"
    fi
}

echo "== cargo =="
if [ "$RUN_CARGO" -eq 1 ]; then
    run() {
        local name="$1"; shift
        local log
        if log=$("$@" 2>&1); then
            pass "$name"
        else
            fail "$name"
            printf '%s\n' "$log" | tail -40 | sed 's/^/          /'
        fi
    }
    missing_tool() {
        NOT_RUN="$NOT_RUN $1"
        if [ "$ALLOW_MISSING_TOOLS" -eq 1 ]; then
            info "$1 is not installed: $2 NOT checked (--allow-missing-tools)"
        else
            fail "$1 is not installed: $2 cannot be checked (install it, or pass --allow-missing-tools)"
        fi
    }
    run "cargo build" cargo build --quiet
    run "cargo test" cargo test --quiet
    # The flag is handed over with `env`, not as an assignment in front of
    # the shell function `run`: whether such an assignment reaches the
    # programs a function starts differs between shells, and without the
    # flag a rustdoc warning (a broken or redundant link) would pass. It
    # also replaces a RUSTDOCFLAGS of the caller, so that this step is
    # exactly `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps`. A change of
    # the flag makes cargo document the crate again, so a cached build
    # cannot hide a warning either (tools/check-selftest.sh runs that case).
    run "cargo doc (warnings denied)" env RUSTDOCFLAGS="-D warnings" cargo doc --quiet --no-deps
    if cargo clippy --version >/dev/null 2>&1; then
        run "cargo clippy --all-targets (warnings denied)" cargo clippy --quiet --all-targets -- -D warnings
    else
        missing_tool clippy "the lint set of proposal 8.6 (indexing, slicing, casts, arithmetic)"
    fi
    if cargo fmt --version >/dev/null 2>&1; then
        run "cargo fmt --check" cargo fmt --check
    else
        missing_tool rustfmt "formatting"
    fi

    echo "== Rust $MSRV (the oldest supported compiler) =="
    if cargo "+$MSRV" --version >/dev/null 2>&1; then
        run "cargo +$MSRV build" cargo "+$MSRV" build --quiet
        run "cargo +$MSRV test" cargo "+$MSRV" test --quiet
    else
        not_run "rust-$MSRV" "the build and the tests on the oldest supported compiler"
    fi

    echo "== other targets (type check and lints only; nothing is run there) =="
    # Clippy runs for each target too (wave 1 review, evasion C14): code
    # behind `#[cfg(windows)]` or `#[cfg(not(unix))]` is not compiled for
    # the host, so the host run of clippy never sees it, and the no-panic
    # lints (indexing, arithmetic, casts) would not be asked there.
    installed_targets=$(rustup target list --installed 2>/dev/null || true)
    have_clippy=0
    cargo clippy --version >/dev/null 2>&1 && have_clippy=1
    for target in $OTHER_TARGETS; do
        if printf '%s\n' "$installed_targets" | grep -q -x -- "$target"; then
            run "cargo check --target $target (type check only)" cargo check --quiet --target "$target"
            if [ "$have_clippy" -eq 1 ]; then
                run "cargo clippy --target $target (warnings denied)" cargo clippy --quiet --target "$target" -- -D warnings
            fi
        else
            not_run "target-$target" "the type check and the lints for $target"
        fi
    done
else
    info "cargo steps skipped (--no-cargo): build, tests, doc, clippy, fmt, Rust $MSRV and the other targets NOT checked"
    NOT_RUN="$NOT_RUN cargo"
fi

echo "== dependencies =="
if [ -f Cargo.lock ]; then
    packages=$(grep -c '^\[\[package\]\]' Cargo.lock)
    if [ "$packages" -eq 1 ]; then pass "Cargo.lock lists one package"; else fail "Cargo.lock lists $packages packages"; fi
else
    fail "Cargo.lock is missing (it is committed; run cargo build)"
fi
# The manifest without comments. Nothing in it needs the word
# "dependencies", a target, patch, replace, workspace, lints or features
# table or a build script; so each of them is refused wherever and however
# it is written (indented header, dotted key, inline table).
manifest=$(sed 's/[[:space:]]*#.*$//' Cargo.toml)
manifest_hits=$(printf '%s\n' "$manifest" | grep -n -E '\bdependencies\b|^[[:space:]]*\[+[[:space:]]*(target|patch|replace|workspace|lints|features)\b|^[[:space:]]*(target|patch|replace|workspace|lints|features)[[:space:]]*[.=]' || true)
if [ -z "$manifest_hits" ]; then
    pass "Cargo.toml declares no dependencies, targets, patches, workspace, lints or features tables"
else
    fail "Cargo.toml declares dependencies (or a target, patch, replace, workspace, lints or features table)"
    show "$manifest_hits"
fi
build_hits=$(printf '%s\n' "$manifest" | grep -n -E '(^|[^A-Za-z0-9_-])build[[:space:]]*=|\blinks[[:space:]]*=|\bproc-macro\b|\bproc_macro\b' || true)
if [ -e build.rs ] || [ -n "$build_hits" ]; then
    fail "a build script (or a links key, or a proc-macro crate) exists"
    [ -n "$build_hits" ] && show "$build_hits"
else
    pass "no build script, no links key, no proc macro"
fi
config_files=""
for f in .cargo/config .cargo/config.toml clippy.toml .clippy.toml rustfmt.toml .rustfmt.toml rust-toolchain rust-toolchain.toml; do
    [ -e "$f" ] && config_files="$config_files $f"
done
if [ -z "$config_files" ]; then
    pass "no cargo, clippy, rustfmt or toolchain configuration file changes what the checks mean"
else
    fail "configuration file(s) that can change lints, formatting or the compiler:$config_files"
fi

# The manifest against the list of what it may hold, and the files that
# cargo would build without being told (wave 1 review, C1, C5, C6).
manifest_list_errors=$(manifest_errors)
if [ -z "$manifest_list_errors" ]; then
    pass "Cargo.toml holds only [package] and [lib] with the keys on the list (no quoted key, no escape, [lib] path is src/lib.rs)"
else
    fail "Cargo.toml holds a line that is not on the list of allowed tables and keys"
    show "$manifest_list_errors"
fi
# Every Rust file is in src/, tests/ or tools/. Anything else is either a
# target cargo finds by itself (examples/, benches/, a second source tree
# named by a `path` key or a `#[path]` attribute) or a file no check reads.
stray_rust=$(find . -name '*.rs' -not -path './src/*' -not -path './tests/*' -not -path './tools/*' -not -path './target/*' -not -path './.git/*' | sort)
auto_targets=""
for f in src/main.rs src/bin; do [ -e "$f" ] && auto_targets="$auto_targets $f"; done
if [ -z "$stray_rust" ] && [ -z "$auto_targets" ]; then
    pass "no Rust file outside src/, tests/ and tools/, and no binary target"
else
    fail "Rust file(s) outside src/, tests/ and tools/, or a binary target (code that no check reads)"
    [ -n "$stray_rust" ] && show "$stray_rust"
    [ -n "$auto_targets" ] && show "$auto_targets"
fi

echo "== licence header =="
# The three MPL-2.0 lines, byte for byte, then a blank line, at the top of
# every Rust file.
HEADER='// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.'
header_dirs=""
for d in src tests tools; do [ -d "$d" ] && header_dirs="$header_dirs $d"; done
no_header=""
rust_files=0
# shellcheck disable=SC2086
while IFS= read -r f; do
    rust_files=$((rust_files + 1))
    if [ "$(head -n 3 "$f")" != "$HEADER" ] || [ -n "$(sed -n 4p "$f")" ]; then
        no_header="$no_header$f"$'\n'
    fi
done < <(find $header_dirs -name '*.rs' | sort)
if [ -z "$no_header" ]; then
    pass "all $rust_files Rust files start with the MPL-2.0 header and a blank line"
else
    fail "Rust file(s) without the exact MPL-2.0 header"
    show "$no_header"
fi

echo "== forbidden constructs in library code =="
module_errors=$(test_module_errors)
if [ -z "$module_errors" ]; then
    pass "every test module is \`#[cfg(test)] mod <name> { ... }\` at the end of its file"
else
    fail "test module layout (code could escape the checks below)"
    show "$module_errors"
fi
RAW_LIB=$(library_code)
# A few exact forms are not uses of the forbidden words. Each is taken out
# here, and only in the file that is allowed to hold it:
# - the lint names of the `deny(...)` block and of reviewed allowances;
# - the one compile-time read of the package version, in lib.rs;
# - the type `std::net::AddrParseError`, in the conversions of error/convert.rs
#   (a parse error, not networking);
# - the one import of the unwind guard, in log/guard.rs;
# - `TextSink::stderr()` and its three relatives, in log/global.rs;
# - the one read of the ID of the running program, in uuid/v7.rs: the line
#   `std::process::id()` with nothing else on it (wave 2 review, C1: a
#   generator state copied by fork must be told from the original).
LIB=$(printf '%s\n' "$RAW_LIB" | sed -E \
    -e 's/clippy[[:space:]]*::[[:space:]]*[A-Za-z0-9_]+/clippy-lint/g' \
    -e '/^src\/lib\.rs:/ s/env!\("CARGO_PKG_VERSION"\)/package-version/g' \
    -e '/^src\/error\/convert\.rs:/ s/std::net::AddrParseError/std-addr-parse-error/g' \
    -e '/^src\/log\/guard\.rs:/ s/^([^:]*:[0-9]+:)use std::panic::\{(AssertUnwindSafe, catch_unwind|catch_unwind, AssertUnwindSafe)\};$/\1unwind-guard-import/' \
    -e '/^src\/log\/global\.rs:/ s/(TextSink|JsonSink)::(stderr|stdout)\(\)/sink-on-a-standard-stream/g' \
    -e '/^src\/uuid\/v7\.rs:/ s/^([^:]*:[0-9]+:)[[:space:]]*std::process::id\(\)$/\1program-id-read/')
check_absent "no unsafe" '\bunsafe\b'
check_absent "no unwrap (method, path or import)" '\bunwrap\b|\bunwrap_unchecked\b'
check_absent "no expect (method, path, import or attribute)" '\bexpect\b|\bexpect_err\b'
check_absent "no panic (macro or std::panic; the one guarded import is in log/guard.rs)" '\bpanic\b|\bpanic_any\b|\bresume_unwind\b'
check_absent "no todo!" '\btodo\b'
check_absent "no unimplemented!" '\bunimplemented\b'
check_absent "no unreachable!" '\bunreachable\b|\bunreachable_unchecked\b'
check_absent "no assert! outside tests" '\b(debug_)?assert(_eq|_ne)?\b'
check_absent "no std::process, exit or abort (but the program ID read in uuid/v7.rs)" '\bprocess\b|\bexit\b|\babort\b'
check_absent "no include!, include_str! or include_bytes!" '\binclude(_str|_bytes)?\b'
check_absent "no std::env and no env! (but the package version in lib.rs)" '\benv\b'
check_absent "no println!, eprintln!, print!, eprint! or dbg!" '\b(e?println|e?print|dbg)\b'
check_absent "no sleep" '\bsleep\b'
check_absent "no static mut" '\bstatic[[:space:]]+mut\b'
check_absent "no RandomState or DefaultHasher" '\bRandomState\b|\bDefaultHasher\b'
check_absent "no std::net (but the AddrParseError conversion in error/convert.rs)" '\bnet\b'
check_absent "no Instant" '\bInstant\b'

echo "== words allowed in one place only =="
check_absent "catch_unwind and AssertUnwindSafe only in log/guard.rs" '\bcatch_unwind\b|\bAssertUnwindSafe\b' '^src/log/guard\.rs:'
check_absent "std::fs only in random/os_unix.rs" '\bfs\b' '^src/random/os_unix\.rs:'
check_absent "SystemTime only in util/clock.rs, util/civil.rs and log/" '\bSystemTime\b' '^src/(util/clock\.rs|util/civil\.rs|log/[a-z_]+\.rs):'
check_absent "the clock is read only in util/clock.rs and log/ (no \`now\` elsewhere)" '\bnow\b' '^src/(util/clock\.rs|log/[a-z_]+\.rs):'
check_absent "black_box only in ct.rs and secret.rs" '\bblack_box\b' '^src/(ct|secret)\.rs:'
check_absent "stderr and stdout only in log/text.rs and log/json.rs" '\b([Ss]tderr|[Ss]tdout)\b' '^src/log/(text|json)\.rs:'

echo "== crate attributes =="
# Read from the file itself with white space removed, so that a changed
# level (`allow(`, `warn(`), a changed condition or a missing lint cannot
# pass.
lib_flat=$(sed 's://.*$::' src/lib.rs | tr -d '[:space:]')
case "$lib_flat" in
    *'#![forbid(unsafe_code)]'*) pass "lib.rs forbids unsafe code" ;;
    *) fail "lib.rs does not carry #![forbid(unsafe_code)]" ;;
esac
case "$lib_flat" in
    *'#![deny(missing_docs,rust_2018_idioms,unused_must_use)]'*) pass "lib.rs denies missing_docs, rust_2018_idioms and unused_must_use" ;;
    *) fail "lib.rs does not carry #![deny(missing_docs, rust_2018_idioms, unused_must_use)]" ;;
esac
deny_block=$(printf '%s' "$lib_flat" | grep -o -E '#!\[cfg_attr\(not\(test\),deny\([A-Za-z0-9_:,]*\)\)\]' || true)
if [ -z "$deny_block" ]; then
    fail "lib.rs has no #![cfg_attr(not(test), deny(...))] block of clippy lints"
elif [ "$(printf '%s\n' "$deny_block" | wc -l)" -ne 1 ]; then
    fail "lib.rs has more than one #![cfg_attr(not(test), deny(...))] block"
else
    missing=""
    for lint in unwrap_used expect_used panic todo unimplemented unreachable indexing_slicing string_slice \
                cast_possible_truncation cast_sign_loss cast_possible_wrap arithmetic_side_effects; do
        case "$deny_block" in
            *"(clippy::$lint,"*|*",clippy::$lint,"*|*",clippy::$lint)"*|*"(clippy::$lint)"*) ;;
            *) missing="$missing clippy::$lint" ;;
        esac
    done
    if [ -z "$missing" ]; then
        pass "lib.rs denies the lint set of proposal 8.6"
    else
        fail "lib.rs does not deny:$missing"
    fi
fi

echo "== ways around the rules (wave 1 review, C1 to C15) =="
# Each check here closes one way that was found to slip code past the
# checks above. tools/check-selftest.sh holds a case for every one.
string_problems=$(string_errors)
if [ -z "$string_problems" ]; then
    pass "no string literal hides a comment-like or cfg-like line, and no block comment"
else
    fail "string literals and block comments: a line the rule checks would misread"
    show "$string_problems"
fi
lib_rs_problems=$(lib_rs_errors)
if [ -z "$lib_rs_problems" ]; then
    pass "src/lib.rs holds only attributes, module declarations, re-exports and VERSION"
else
    fail "src/lib.rs holds code (the crate root has no layer, so nothing may live there)"
    show "$lib_rs_problems"
fi
check_absent "no #[path] attribute (a module from a file that no check reads)" '#[[:space:]]*!?[[:space:]]*\[[^]]*\bpath\b|\bpath[[:space:]]*=[[:space:]]*"'
check_absent "no option_env!" '\boption_env\b'
check_absent "no stdin (a hidden input)" '\b[Ss]tdin\b'
check_absent "no Path, PathBuf or file-system probe outside random/os_unix.rs" '\b(Path|PathBuf|exists|try_exists|metadata|symlink_metadata|read_dir|read_link|canonicalize|is_file|is_dir|is_symlink)\b' '^src/random/os_unix\.rs:'
check_absent "UNIX_EPOCH and elapsed only in util/clock.rs, util/civil.rs and log/" '\bUNIX_EPOCH\b|\belapsed\b' '^src/(util/clock\.rs|util/civil\.rs|log/[a-z_]+\.rs):'
check_absent "no HashMap, HashSet or BuildHasher (their hasher is seeded with random numbers)" '\b(HashMap|HashSet|BuildHasher|BuildHasherDefault|hasher|build_hasher)\b'
check_absent "no park, wait_timeout, yield_now or handle_alloc_error (a sleep or an abort by another name)" '\b(park|park_timeout|park_timeout_ms|wait_timeout|wait_timeout_ms|wait_timeout_while|yield_now|handle_alloc_error)\b'
# An attribute put together by a macro: `#[$attr]`, `# $attr`, a `#` at
# the end of a line, or a macro variable on a line that names a lint
# level. (A variable inside a group that runs over several lines is found
# by lint_allowances, as macro-variable-in-a-lint-attribute.)
check_absent "no attribute built from macro variables" '#[[:space:]]*!?[[:space:]]*(\[[[:space:]]*)?\$|#[[:space:]]*!?[[:space:]]*$|\$.*\b(allow|expect|warn|deny|forbid|cfg_attr)[[:space:]]*\(|\b(allow|expect|warn|deny|forbid|cfg_attr)[[:space:]]*\(.*\$'
# Conditional code: clippy runs for the host and for the three other
# targets, so every `#[cfg(...)]` must be true on one of them. The known
# conditions are listed; a new one is a reviewed addition to this list
# (and, if no checked target makes it true, a new target for clippy).
cfg_hits=$(printf '%s\n' "$LIB" | grep -E '(^|[^A-Za-z0-9_])cfg(_attr)?[[:space:]]*\(' | grep -v -E '^[^:]*:[0-9]+:[[:space:]]*#\[cfg\((unix|not\(unix\)|any\(not\(unix\), test\)|all\(target_family = "wasm", target_os = "unknown"\)|not\(all\(target_family = "wasm", target_os = "unknown"\)\))\)\][[:space:]]*$' | grep -v -E '^src/lib\.rs:[0-9]+:#!\[cfg_attr\($' || true)
if [ -z "$cfg_hits" ]; then
    pass "every #[cfg] is one of the known conditions, each true on a target that clippy checks"
else
    fail "a #[cfg] condition that is not on the list (code that clippy may never see)"
    show "$cfg_hits"
fi

echo "== ways around the rules (final security review, S6) =="
# Three things the word rules did not see. A backtrace reads the variables
# RUST_BACKTRACE and RUST_LIB_BACKTRACE. `available_parallelism` opens
# files under /sys and /proc. And the thread module: the library needs
# `thread_local!` and nothing else of it, so the module and `spawn` are
# refused (a new thread is not a hidden input, but nothing in a library
# of this kind should start one).
check_absent "no backtrace (it reads environment variables)" '\b[Bb]acktrace\b'
check_absent "no available_parallelism (it opens files)" '\bavailable_parallelism\b'
check_absent "no std::thread and no spawn (thread_local! is the one thing the library needs)" '\bthread\b|\bspawn\b'
# Doc examples. The one exact form that is let through is the address
# type `std::net::Ipv4Addr`, which a few examples print as "any value
# with a Display"; it opens nothing.
DOC=$(doc_example_code | sed -E 's/std::net::Ipv4Addr/std-ipv4-address/g')
doc_lines=$(printf '%s\n' "$DOC" | grep -c . || true)
if [ "$doc_lines" -lt 100 ]; then
    fail "doc examples: only $doc_lines lines of example code were found (the reader of doc comments is broken)"
else
    pass "doc examples: $doc_lines lines of example code are read, hidden lines included"
fi
check_absent_in "$DOC" "doc examples: no unsafe" '\bunsafe\b'
check_absent_in "$DOC" "doc examples: no child program, exit or abort" '\bprocess\b|\bCommand\b|\bexit\b|\babort\b'
check_absent_in "$DOC" "doc examples: no socket and no std::net (but the address type Ipv4Addr)" '\bnet\b|\bTcp[A-Za-z]*\b|\bUdp[A-Za-z]*\b|\bUnix(Stream|Listener|Datagram)\b|\bToSocketAddrs\b|\bSocketAddr[A-Za-z0-9]*\b'
check_absent_in "$DOC" "doc examples: no environment variable" '\benv\b|\boption_env\b'
check_absent_in "$DOC" "doc examples: no file system" '\bfs\b|\bFile\b|\bOpenOptions\b|\bPath\b|\bPathBuf\b|\bread_dir\b|\binclude(_str|_bytes)?\b'
check_absent_in "$DOC" "doc examples: no stdin, sleep, thread, backtrace or available_parallelism" '\b[Ss]tdin\b|\bsleep\b|\bthread\b|\bspawn\b|\b[Bb]acktrace\b|\bavailable_parallelism\b'
# Tests. They may read files (the sources, the README, /proc) and one
# file runs itself again as a child program; they do not open sockets,
# write to the file system or use `unsafe`.
TESTS=$(test_code)
check_absent_in "$TESTS" "tests: no socket (std::net only for the address and parse-error types)" '\bTcp[A-Za-z]*\b|\bUdp[A-Za-z]*\b|\bUnix(Stream|Listener|Datagram)\b|\bToSocketAddrs\b|\bSocketAddr[A-Za-z0-9]*\b|\bstd[[:space:]]*::[[:space:]]*net[[:space:]]*::[[:space:]]*([^IA]|I[^p]|A[^d])|\buse[[:space:]]+std[[:space:]]*::[[:space:]]*net\b'
check_absent_in "$TESTS" "tests: a child program only in tests/random.rs" '\bCommand\b|\bprocess[[:space:]]*::|::[[:space:]]*process\b' '^tests/random\.rs:'
check_absent_in "$TESTS" "tests: no write to the file system" '\bfs[[:space:]]*::[[:space:]]*(write|create_dir|create_dir_all|remove_file|remove_dir|remove_dir_all|rename|copy|hard_link|set_permissions|soft_link)\b|\bFile[[:space:]]*::[[:space:]]*(create|create_new|options)\b|\bOpenOptions\b|\bsymlink\b'
check_absent_in "$TESTS" "tests: no unsafe code" '\bunsafe[[:space:]]*(\{|fn\b|impl\b|extern\b|trait\b)|#!?\[[^]]*\bunsafe\b'

echo "== lint allowances =="
# Every allow/expect of a clippy lint must be listed in tools/clippy-allow.txt
# as "<path> <lint> <count>". The list is short on purpose: a new entry is a
# reviewed decision, and an entry that no longer matches is a failure too.
ALLOWLIST=tools/clippy-allow.txt
found=$(lint_allowances | sed -E 's/^([^:]*):[0-9]+:(.*)$/\1 \2/' | sort | uniq -c | awk '{ print $2 " " $3 " " $1 }')
if [ -f "$ALLOWLIST" ]; then
    listed=$(sed 's/[[:space:]]*#.*$//' "$ALLOWLIST" | awk 'NF == 3 { print $1 " " $2 " " $3 } NF != 0 && NF != 3 { print "malformed-line " NR " 0" }' | sort)
    listed=$(printf '%s\n' "$listed" | grep . || true)
else
    listed=""
    fail "$ALLOWLIST is missing"
fi
found_sorted=$(printf '%s\n' "$found" | grep . | sort || true)
if [ "$found_sorted" = "$listed" ]; then
    count=$(printf '%s\n' "$found_sorted" | awk '{ n += $3 } END { print n + 0 }')
    pass "every allow/expect of a clippy lint is listed in $ALLOWLIST ($count in all)"
else
    fail "allow/expect attributes naming clippy lints differ from $ALLOWLIST"
    echo "          in the code (path lint count):"
    show "${found_sorted:-(none)}"
    echo "          in $ALLOWLIST:"
    show "${listed:-(none)}"
    if [ "$VERBOSE" -eq 1 ]; then lint_allowances | sed 's/^/          /'; fi
fi
# Every allowance of the arithmetic lint needs a range proof right above it.
unproven=""
while IFS=: read -r file line lint; do
    [ "$lint" = "clippy::arithmetic_side_effects" ] || continue
    from=$((line > 12 ? line - 12 : 1))
    # The proof is the nearest comment block above, with no blank line between.
    if ! sed -n "${from},${line}p" "$file" | awk '
            /^[[:space:]]*$/ { proof = 0 }
            /^[[:space:]]*\/\/ Range proof:/ { proof = 1 }
            END { exit proof ? 0 : 1 }'; then
        unproven="$unproven$file:$line"$'\n'
    fi
done < <(lint_allowances)
if [ -z "$unproven" ]; then
    pass "every allowance of clippy::arithmetic_side_effects carries a range proof"
else
    fail "allowance of clippy::arithmetic_side_effects without a '// Range proof:' comment above it"
    show "$unproven"
fi
skeleton=$(grep -rc 'SKELETON' src --include='*.rs' | awk -F: '{ n += $2 } END { print n + 0 }')
if [ "$skeleton" -eq 0 ]; then
    pass "no SKELETON lint allowances left"
elif [ "$RELEASE" -eq 1 ]; then
    fail "$skeleton SKELETON lint allowance(s) left (allow(dead_code)/allow(unused_variables) from the skeleton)"
else
    info "$skeleton SKELETON lint allowance(s) left; owners remove them as files are implemented"
fi

echo "== layering (PLAN.md 5.1) =="
# A module may use only modules on a strictly lower layer. The three base
# modules (error, limits, util) may use each other; files of one module may
# use each other. Two orders inside a layer of the plan are fixed here,
# because the public API needs them: secret uses ct (`Secret::eq_ct`), and
# ulid uses uuid (the conversions between the two). Nothing outside
# src/log/ names crate::log, so xbase itself never logs.
#
# The layer numbers below: error, limits, util 0; ct, padding 1; secret 2;
# hex, base64, base32 3; random, log 4; uuid 5; ulid 6. lib.rs is the root
# and has no layer; lib_rs_errors (above) makes sure it holds no code.
layer_errors=$(printf '%s\n' "$RAW_LIB" | awk '
    function layer_of(name) {
        if (name == "error" || name == "limits" || name == "util") return 0
        if (name == "ct" || name == "padding") return 1
        if (name == "secret") return 2
        if (name == "hex" || name == "base64" || name == "base32") return 3
        if (name == "random" || name == "log") return 4
        if (name == "uuid") return 5
        if (name == "ulid") return 6
        return -1
    }
    # The module that a name at the crate root belongs to.
    function module_of(name) {
        if (name == "Error" || name == "ErrorKind" || name == "Result" || name == "Attr" || name == "Context" || name == "Report") return "error"
        if (name == "Secret" || name == "Wipe") return "secret"
        if (name == "Uuid") return "uuid"
        if (name == "Ulid") return "ulid"
        if (name == "VERSION") return "limits"
        return name
    }
    function report(why) { printf "%s:%s: %s: %s\n", path, number, why, text }
    {
        first = index($0, ":")
        path = substr($0, 1, first - 1)
        rest = substr($0, first + 1)
        second = index(rest, ":")
        number = substr(rest, 1, second - 1)
        text = substr(rest, second + 1)
        if (path == "src/lib.rs") next

        own = path
        sub(/^src\//, "", own)
        sub(/\/.*$/, "", own)
        sub(/\.rs$/, "", own)
        own_layer = layer_of(own)
        if (own_layer < 0) { if (!(own in unknown_own)) { unknown_own[own] = 1; report("file of a module that has no layer (add it to layer_of)") } next }

        if (text ~ /(^|[^A-Za-z0-9_])extern[[:space:]]+crate([^A-Za-z0-9_]|$)/) report("`extern crate` hides a path from the layer check")
        if (text ~ /(^|[^A-Za-z0-9_])xbase[[:space:]]*::/) report("the name of the crate used as a path; write `crate::`")
        if (text ~ /(^|[^A-Za-z0-9_])super[[:space:]]*::[[:space:]]*super([^A-Za-z0-9_]|$)/) report("`super::super` hides a path from the layer check; write `crate::`")
        else if (text ~ /(^|[^A-Za-z0-9_])super([^A-Za-z0-9_]|$)/ && (path ~ /^src\/[^\/]+\.rs$/ || path ~ /\/mod\.rs$/)) report("`super` in a file whose parent is the crate root; write `crate::`")

        # Pad the line, so that the word always has a neighbour on each side.
        t = " " text " "
        gsub(/pub[[:space:]]*\([[:space:]]*crate[[:space:]]*\)/, "", t)
        gsub(/\$crate/, "crate", t)
        while (match(t, /[^A-Za-z0-9_]crate[^A-Za-z0-9_]/)) {
            # What follows the word; the search goes on from there.
            after = substr(t, RSTART + 6)
            t = " " after
            if (!match(after, /^::[A-Za-z_][A-Za-z0-9_]*/)) { report("a crate path the layer check cannot read (write `crate::name`, one path per `use`)"); continue }
            name = substr(after, 3, RLENGTH - 2)
            target = module_of(name)
            target_layer = layer_of(target)
            if (target_layer < 0) { report("crate::" name " is not a known module (add it to layer_of)"); continue }
            if (target == own) continue
            if (target == "log") { report("crate::log named outside src/log/ (xbase never logs)"); continue }
            if (own_layer == 0 && target_layer == 0) continue
            if (target_layer >= own_layer) report(own " (layer " own_layer ") uses " target " (layer " target_layer ")")
        }
    }
')
if [ -z "$layer_errors" ]; then
    pass "every crate path points strictly downward, and nothing outside log/ names crate::log"
else
    fail "layering: a reference that is not strictly downward, or one the check cannot read"
    show "$layer_errors" 40
fi

echo "== stubs =="
# Fallible stubs are calls of util::stub() in code (comments do not count);
# infallible stubs are marked with a `// STUB` comment line.
stub_calls=$(printf '%s\n' "$LIB" | grep -E '\bstub[[:space:]]*(::[[:space:]]*<[^>]*>[[:space:]]*)?\(' | grep -v '^src/util/mod\.rs:' || true)
stub_marks=$(grep -rnE '^[[:space:]]*//[[:space:]]*STUB\b|[;{})][[:space:]]*//[[:space:]]*STUB\b' src --include='*.rs' || true)
fallible=$(printf '%s' "$stub_calls" | grep -c . || true)
infallible=$(printf '%s' "$stub_marks" | grep -c . || true)
total=$((fallible + infallible))
if [ "$VERBOSE" -eq 1 ] && [ "$total" -gt 0 ]; then
    { printf '%s\n' "$stub_calls"; printf '%s\n' "$stub_marks"; } | grep . | cut -d: -f1 | sort | uniq -c | sed 's/^/          /'
fi
if [ "$total" -eq 0 ]; then
    pass "no stubs"
elif [ "$RELEASE" -eq 1 ]; then
    fail "$total stub(s) remain ($fallible util::stub(), $infallible // STUB)"
else
    info "stub count: $total ($fallible util::stub() + $infallible // STUB); must be 0 at release"
fi

echo "== edge-case catalogue (proposal section 7, and the additions) =="
# Every numbered item of the catalogue needs a test that names it: a
# comment that starts with the ID (`// E12`, `// B8, B9`, `// G45: ...`) in
# tests/ or in src/, with no string before it on its line. An ID further
# inside a comment does not count, so prose that mentions an item is not
# taken for its test.
#
# The IDs are read from two files. The proposal: the letter in the heading
# of each list (`### 7.1 Errors (E)`) and the numbers of its items. And
# docs/plan/catalogue-additions.md, which lists every item that was added
# after the proposal was written (the proposal itself is not edited): each
# row of a table whose first cell is an ID, `| E25 | input | result |`.
CATALOGUE=docs/plan/proposal.md
ADDITIONS=docs/plan/catalogue-additions.md
if [ ! -f "$CATALOGUE" ]; then
    fail "$CATALOGUE is missing: the catalogue IDs cannot be read"
elif [ ! -f "$ADDITIONS" ]; then
    fail "$ADDITIONS is missing: the IDs of the added catalogue items cannot be read"
else
    proposal_ids=$(awk '
        /^## 7\. / { inside = 1; next }
        /^## / { inside = 0 }
        !inside { next }
        /^### 7\.[0-9]+ / {
            prefix = ""
            if (match($0, /\([A-Z]\)[[:space:]]*$/)) prefix = substr($0, RSTART + 1, 1)
            next
        }
        prefix != "" && /^[0-9]+\. / { n = $1; sub(/\.$/, "", n); print prefix n }
    ' "$CATALOGUE" | sort -u)
    added_ids=$(awk -F'|' '
        /^\|[[:space:]]*[A-Z][0-9]+[[:space:]]*\|/ { id = $2; gsub(/[[:space:]]/, "", id); print id }
    ' "$ADDITIONS" | sort -u)
    proposal_total=$(printf '%s\n' "$proposal_ids" | grep -c . || true)
    added_total=$(printf '%s\n' "$added_ids" | grep -c . || true)
    twice=$(comm -12 <(printf '%s\n' "$proposal_ids" | grep . || true) <(printf '%s\n' "$added_ids" | grep . || true) | tr '\n' ' ')
    if [ -n "$twice" ]; then
        fail "catalogue: an ID of $ADDITIONS is already an item of the proposal: $twice"
    fi
    if [ "$added_total" -eq 0 ]; then
        fail "no catalogue IDs found in $ADDITIONS (its tables changed)"
    fi
    catalogue_ids=$(printf '%s\n%s\n' "$proposal_ids" "$added_ids" | grep . | sort -u)
    id_dirs=""
    for d in tests src; do [ -d "$d" ] && id_dirs="$id_dirs $d"; done
    # shellcheck disable=SC2086
    named_ids=$(find $id_dirs -name '*.rs' -print0 | xargs -0 awk '
        {
            at = index($0, "//")
            if (!at) next
            # Not a comment when a string starts before it on the line.
            if (index(substr($0, 1, at - 1), "\"")) next
            t = substr($0, at + 2)
            sub(/^[\/!]*[[:space:]]*/, "", t)
            while (match(t, /^[A-Z][0-9]+/)) {
                id = substr(t, 1, RLENGTH)
                rest = substr(t, RLENGTH + 1)
                if (rest ~ /^[A-Za-z0-9_]/) break
                print id
                if (match(rest, /^[[:space:]]*,[[:space:]]*/) || match(rest, /^[[:space:]]+and[[:space:]]+/)) t = substr(rest, RLENGTH + 1)
                else break
            }
        }
    ' | sort -u)
    catalogue_total=$(printf '%s\n' "$catalogue_ids" | grep -c . || true)
    unnamed=$(comm -23 <(printf '%s\n' "$catalogue_ids" | grep . || true) <(printf '%s\n' "$named_ids" | grep . || true))
    unnamed_total=$(printf '%s\n' "$unnamed" | grep -c . || true)
    named_total=$((catalogue_total - unnamed_total))
    if [ "$proposal_total" -eq 0 ]; then
        fail "no catalogue IDs found in $CATALOGUE (its section 7 moved, or its headings changed)"
    elif [ "$unnamed_total" -eq 0 ]; then
        pass "all $catalogue_total catalogue items are named in a test ($proposal_total of the proposal, $added_total added)"
    else
        # "E 3, G 51": how many items of each list have no test yet.
        summary=$(printf '%s\n' "$unnamed" | sed -E 's/[0-9]+$//' | sort | uniq -c | awk '{ printf "%s%s %s", sep, $2, $1; sep = ", " }')
        if [ "$RELEASE" -eq 1 ]; then
            fail "catalogue: $unnamed_total of $catalogue_total items have no test that names them ($summary)"
        else
            info "catalogue: $named_total of $catalogue_total items are named in a test; without one, per list: $summary"
        fi
        if [ "$VERBOSE" -eq 1 ] || [ "$RELEASE" -eq 1 ]; then
            show "$(printf '%s\n' "$unnamed" | sort -V | tr '\n' ' ' | fold -s -w 100)" 40
        fi
    fi
fi

if [ "$RELEASE" -eq 1 ] && [ "$RUN_SELFTEST" -eq 1 ]; then
    echo "== self-test of this script =="
    # Applies every known way around the rules to a copy of the sources and
    # requires this script to fail on each (tools/check-selftest.sh).
    if log=$(bash tools/check-selftest.sh 2>&1); then
        pass "tools/check-selftest.sh: $(printf '%s\n' "$log" | tail -1)"
    else
        fail "tools/check-selftest.sh"
        printf '%s\n' "$log" | tail -40 | sed 's/^/          /'
    fi
fi

echo
if [ "$FAILED" -ne 0 ]; then
    echo "check.sh: FAILED"
elif [ -n "$NOT_RUN" ]; then
    echo "check.sh: the checks that ran passed; NOT RUN:$NOT_RUN"
else
    echo "check.sh: all checks passed"
fi
exit "$FAILED"
