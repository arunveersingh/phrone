#!/bin/sh
# T1 — tests for scripts/ci.sh (requirements R1–R9, specs/T1/).
#
# Every case copies the repo (without target/ and .git/) into a fresh temp dir,
# applies one mutation there, runs scripts/ci.sh and checks exit code + output.
# The real repo is never modified.
#
# Usage: sh tests/ci/ci_gates_test.sh
set -u

REPO_ROOT=$(cd "$(dirname "$0")/../.." && pwd)
WORK=$(mktemp -d "${TMPDIR:-/tmp}/ci_gates_test.XXXXXX")
# Shared target dir so builds are reused across cases.
CARGO_TARGET_DIR="$WORK/shared-target"
export CARGO_TARGET_DIR
trap 'rm -rf "$WORK"' EXIT INT TERM

PASSED=0
FAILED=0
CASE_N=0

# --- helpers ---------------------------------------------------------------

# fresh_copy NAME -> prints path of a new copy of the repo
fresh_copy() {
    dest="$WORK/$1/repo"
    mkdir -p "$dest"
    rsync -a --exclude '/target/' --exclude '/.git/' --exclude '/.git' \
        "$REPO_ROOT/" "$dest/"
    # Fresh mtimes: the shared CARGO_TARGET_DIR must never reuse a build from
    # another case (rsync -a preserves mtimes, which fooled cargo's fingerprints).
    find "$dest" -type f -exec touch {} +
    printf '%s\n' "$dest"
}

# run_ci DIR [args...] ; sets OUT (file) and RC
run_ci() {
    dir=$1
    shift
    OUT="$dir/../ci-output.txt"
    if [ ! -f "$dir/scripts/ci.sh" ]; then
        printf 'scripts/ci.sh does not exist\n' >"$OUT"
        RC=127
        return
    fi
    # Review finding 3: a ci.sh run from this harness is nested; it must not
    # re-run the harness gate (which would recurse into this file).
    # specs/T9d R5 (decision 072): the copies skip the load-sensitive tests.
    (cd "$dir" && PHRONE_CI_NESTED=1 PHRONE_SKIP_LOAD_SENSITIVE=1 sh scripts/ci.sh "$@") >"$OUT" 2>&1
    RC=$?
}

# has_line REGEX -> true if OUT contains a line matching REGEX (ERE)
has_line() {
    grep -Eq "$1" "$OUT"
}

ok() {
    PASSED=$((PASSED + 1))
    printf 'ok %d - %s\n' "$CASE_N" "$1"
}

not_ok() {
    FAILED=$((FAILED + 1))
    printf 'not ok %d - %s\n' "$CASE_N" "$1"
    printf '#   reason: %s\n' "$2"
    printf '#   exit code: %s\n' "$RC"
    sed 's/^/#   | /' "$OUT" | tail -n 40
}

# expect_fail NAME GATE_REGEX — non-zero exit and a FAIL line for the gate
expect_fail() {
    name=$1
    pattern=$2
    if [ "$RC" -eq 0 ]; then
        not_ok "$name" "expected non-zero exit"
    elif ! has_line "$pattern"; then
        not_ok "$name" "expected output line matching: $pattern"
    else
        ok "$name"
    fi
}

lib_rs() {
    printf '%s/core/src/lib.rs\n' "$1"
}

# --- cases -----------------------------------------------------------------

# R1, R2: clean tree -> exit 0, all four PASS lines, no FAIL line.
case_clean() {
    CASE_N=$((CASE_N + 1))
    name="clean tree passes all gates (R1, R2)"
    d=$(fresh_copy clean)
    run_ci "$d"
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "expected exit 0"
        return
    fi
    for g in fmt clippy deny; do
        if ! has_line "^PASS $g\$"; then
            not_ok "$name" "missing line: PASS $g"
            return
        fi
    done
    # T9d review M1: a nested run's test gate names its load-sensitive skips.
    if ! has_line '^PASS test \([1-9][0-9]* load-sensitive skipped\)$'; then
        not_ok "$name" "missing line: PASS test (N load-sensitive skipped)"
        return
    fi
    if has_line '^FAIL'; then
        not_ok "$name" "unexpected FAIL line"
        return
    fi
    # Review finding 3: the nested run says it skipped harness (no recursion).
    if ! has_line '^SKIP harness'; then
        not_ok "$name" "nested run did not report SKIP harness"
        return
    fi
    # Order fmt -> clippy -> test -> deny. T9d M1: the test gate's line
    # carries its load-sensitive skip count, checked above.
    order=$(grep -E '^PASS (fmt|clippy|deny)$|^PASS test( \([1-9][0-9]* load-sensitive skipped\))?$' "$OUT" | awk '{print $2}' | tr '\n' ' ')
    if [ "$order" != "fmt clippy test deny " ]; then
        not_ok "$name" "gates not in order fmt clippy test deny (got: $order)"
        return
    fi
    ok "$name"
}

# R3: a badly formatted (but otherwise valid, lint-free) function.
case_fmt() {
    CASE_N=$((CASE_N + 1))
    name="misformatted Rust file -> FAIL fmt (R3)"
    d=$(fresh_copy fmt)
    f=$(lib_rs "$d")
    [ -f "$f" ] || { RC=1; OUT=/dev/null; not_ok "$name" "core/src/lib.rs missing in copy"; return; }
    printf '\npub   fn   t1_badly_formatted ( )->i32{   1 }\n' >>"$f"
    run_ci "$d"
    expect_fail "$name" '^FAIL fmt(:.*)?$'
}

# R4: clippy::eq_op (deny-by-default), rustfmt-clean.
case_clippy() {
    CASE_N=$((CASE_N + 1))
    name="clippy lint -> FAIL clippy (R4)"
    d=$(fresh_copy clippy)
    f=$(lib_rs "$d")
    [ -f "$f" ] || { RC=1; OUT=/dev/null; not_ok "$name" "core/src/lib.rs missing in copy"; return; }
    cat >>"$f" <<'EOF'

pub fn t1_self_compare(x: i32) -> bool {
    x == x
}
EOF
    run_ci "$d"
    expect_fail "$name" '^FAIL clippy(:.*)?$'
}

# R5: a failing unit test, rustfmt- and clippy-clean.
case_test() {
    CASE_N=$((CASE_N + 1))
    name="failing test -> FAIL test (R5)"
    d=$(fresh_copy test)
    f=$(lib_rs "$d")
    [ -f "$f" ] || { RC=1; OUT=/dev/null; not_ok "$name" "core/src/lib.rs missing in copy"; return; }
    cat >>"$f" <<'EOF'

#[cfg(test)]
mod t1_deliberate_failure {
    #[test]
    fn always_fails() {
        panic!("deliberate failure injected by ci_gates_test.sh");
    }
}
EOF
    run_ci "$d"
    expect_fail "$name" '^FAIL test(:.*)?$'
}

# R6, R9: core depends on a GPL-3.0-only path crate.
# The crate lives outside the workspace directory (sibling of the copy), so it
# is not a workspace member and the root Cargo.toml needs no edit.
case_deny() {
    CASE_N=$((CASE_N + 1))
    name="GPL-3.0-only dependency -> FAIL deny (R6, R9)"
    d=$(fresh_copy deny)
    toml="$d/core/Cargo.toml"
    [ -f "$toml" ] || { RC=1; OUT=/dev/null; not_ok "$name" "core/Cargo.toml missing in copy"; return; }
    g="$d/../gplcrate"
    mkdir -p "$g/src"
    cat >"$g/Cargo.toml" <<'EOF'
[package]
name = "gplcrate"
version = "0.1.0"
edition = "2024"
license = "GPL-3.0-only"
description = "test fixture: copyleft-licensed crate"

[lib]
path = "src/lib.rs"
EOF
    printf 'pub fn gpl() {}\n' >"$g/src/lib.rs"
    if grep -Eq '^\[dependencies\][[:space:]]*$' "$toml"; then
        awk '{ print } /^\[dependencies\][[:space:]]*$/ { print "gplcrate = { path = \"../../gplcrate\" }" }' \
            "$toml" >"$toml.new" && mv "$toml.new" "$toml"
    else
        printf '\n[dependencies]\ngplcrate = { path = "../../gplcrate" }\n' >>"$toml"
    fi
    run_ci "$d"
    # Review finding 4: it must fail because of the license, not e.g. an
    # advisory-db fetch error.
    if [ "$RC" -ne 0 ] && ! grep -q 'licenses FAILED' "$OUT"; then
        not_ok "$name" "deny failed, but not on licenses"
        return
    fi
    expect_fail "$name" '^FAIL deny(:.*)?$'
}

# R7: cargo-deny missing from PATH, cargo toolchain still available.
case_tool_missing() {
    CASE_N=$((CASE_N + 1))
    name="cargo-deny missing -> FAIL deny: tool missing (R7)"
    d=$(fresh_copy toolmissing)
    bin="$WORK/toolmissing/bin"
    mkdir -p "$bin"
    for t in cargo rustc rustdoc cargo-clippy clippy-driver rustfmt cargo-fmt; do
        p=$(command -v "$t" 2>/dev/null) || continue
        ln -sf "$p" "$bin/$t"
    done
    # Isolate CARGO_HOME so cargo cannot find cargo-deny in $CARGO_HOME/bin.
    chome="$WORK/toolmissing/cargo-home"
    mkdir -p "$chome"
    OUT="$d/../ci-output.txt"
    if [ ! -f "$d/scripts/ci.sh" ]; then
        printf 'scripts/ci.sh does not exist\n' >"$OUT"
        RC=127
    else
        (cd "$d" && PATH="$bin:/usr/bin:/bin" CARGO_HOME="$chome" sh scripts/ci.sh) >"$OUT" 2>&1
        RC=$?
    fi
    expect_fail "$name" '^FAIL deny: tool missing$'
}

# R8: --gate fmt runs only fmt.
case_gate_fmt() {
    CASE_N=$((CASE_N + 1))
    name="--gate fmt runs only the fmt gate (R8)"
    d=$(fresh_copy gatefmt)
    run_ci "$d" --gate fmt
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "expected exit 0 on clean tree"
    elif ! has_line '^PASS fmt$'; then
        not_ok "$name" "missing line: PASS fmt"
    elif has_line '^(PASS|FAIL) (clippy|test|deny)'; then
        not_ok "$name" "other gates ran"
    else
        ok "$name"
    fi
}

# Review finding 1: a caller's stray PHRONE_CI_NESTED (any value but "1") must
# not drop the harness gate; with "1" the skip must be visible.
case_nested_env() {
    CASE_N=$((CASE_N + 1))
    name="stray PHRONE_CI_NESTED never silently drops harness (R7)"
    d=$(fresh_copy nestedenv)
    rm -f "$d/tests/ci/ci_gates_test.sh"
    printf '#!/bin/sh\nexit 1\n' >"$d/tests/ci/zz_broken.sh"
    OUT="$d/../ci-output.txt"
    (cd "$d" && PHRONE_CI_NESTED=yes sh scripts/ci.sh) >"$OUT" 2>&1
    RC=$?
    if [ "$RC" -eq 0 ] || ! has_line '^FAIL harness$'; then
        not_ok "$name" "PHRONE_CI_NESTED=yes: expected FAIL harness"
        return
    fi
    (cd "$d" && PHRONE_CI_NESTED=1 sh scripts/ci.sh) >"$OUT" 2>&1
    RC=$?
    if ! has_line '^SKIP harness'; then
        not_ok "$name" "PHRONE_CI_NESTED=1: skip not reported"
        return
    fi
    ok "$name"
}

# Review finding 2: a gate's own output containing "FAIL <other>" must not
# replace the real gate name.
case_fail_label() {
    CASE_N=$((CASE_N + 1))
    name="FAIL line names the gate that failed, not text from its output (R5)"
    d=$(fresh_copy faillabel)
    lib=$(lib_rs "$d")
    cat >>"$lib" <<'RS'

#[cfg(test)]
mod t1_fake_fail_line {
    #[test]
    fn prints_fake_fail_line() {
        println!("FAIL fmt");
        panic!("deliberate failure");
    }
}
RS
    run_ci "$d" --gate test
    if [ "$RC" -eq 0 ] || ! has_line '^FAIL test$'; then
        not_ok "$name" "expected the line FAIL test"
    elif grep -E '^FAIL ' "$OUT" | grep -vq '^FAIL test$'; then
        not_ok "$name" "a FAIL line other than FAIL test was printed at top level"
    else
        ok "$name"
    fi
}

# Y12 (owner-approved CI speed-up): a nested run of the test gate skips the
# second "property tests, random seed" pass and says so visibly.
# Note: ci.sh exports PHRONE_CI_NESTED=1 for its own children, so the gate
# must decide from the value the caller passed in, not the exported one.
# Gate output is indented by ci.sh, so these lines may start with spaces.
case_nested_skips_random_seed() {
    CASE_N=$((CASE_N + 1))
    name="nested --gate test skips the random-seed property pass, visibly (Y12)"
    d=$(fresh_copy nestedseed)
    run_ci "$d" --gate test
    # T9d review M1: the skips are counted on the PASS line.
    if [ "$RC" -ne 0 ] || ! has_line '^PASS test \([1-9][0-9]* load-sensitive skipped\)$'; then
        not_ok "$name" "expected exit 0 and PASS test (N load-sensitive skipped)"
    elif ! has_line '^[[:space:]]*SKIP property tests, random seed \(nested run\)$'; then
        not_ok "$name" "missing line: SKIP property tests, random seed (nested run)"
    elif has_line '^[[:space:]]*property tests, random seed:'; then
        not_ok "$name" "the random-seed pass ran in a nested run"
    else
        ok "$name"
    fi
}

# Y12: a top-level (non-nested) run of the test gate still runs the
# random-seed property pass. Reuses the copy and build of the case above.
case_toplevel_runs_random_seed() {
    CASE_N=$((CASE_N + 1))
    name="non-nested --gate test still runs the random-seed property pass (Y12)"
    d="$WORK/nestedseed/repo"
    [ -d "$d" ] || d=$(fresh_copy toplevelseed)
    OUT="$d/../ci-output-toplevel.txt"
    (cd "$d" && env -u PHRONE_CI_NESTED PHRONE_SKIP_LOAD_SENSITIVE=1 sh scripts/ci.sh --gate test) >"$OUT" 2>&1
    RC=$?
    # T9d review M1: the skips are counted on the PASS line.
    if [ "$RC" -ne 0 ] || ! has_line '^PASS test \([1-9][0-9]* load-sensitive skipped\)$'; then
        not_ok "$name" "expected exit 0 and PASS test (N load-sensitive skipped)"
    elif ! has_line '^[[:space:]]*property tests, random seed:'; then
        not_ok "$name" "missing line: property tests, random seed:"
    elif ! sed -n '/^[[:space:]]*property tests, random seed:/,$p' "$OUT" | grep -q 'proptest seed: PHRONE_PROPTEST_SEED='; then
        not_ok "$name" "random-seed pass printed no seed"
    elif has_line '^[[:space:]]*SKIP property tests, random seed'; then
        not_ok "$name" "a top-level run reported the nested skip"
    else
        ok "$name"
    fi
}

# --- main ------------------------------------------------------------------

printf 'TAP version 13\n1..11\n'
case_clean
case_fmt
case_clippy
case_test
case_deny
case_tool_missing
case_gate_fmt
case_nested_env
case_fail_label
case_nested_skips_random_seed
case_toplevel_runs_random_seed

printf '# summary: %d passed, %d failed, %d total\n' "$PASSED" "$FAILED" "$CASE_N"
[ "$FAILED" -eq 0 ]
