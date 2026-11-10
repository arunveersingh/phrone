#!/bin/sh
# C2b R4 — a default build of phrone-core has no `keys::testing`
# (FixedMasterKey, SeqRandom exist only with the cargo feature `testing`).
#
# Integration tests cannot show this (dev-dependencies enable `testing`), so
# this builds a throwaway crate OUTSIDE the workspace that depends on
# phrone-core by path:
#   case 1: no features      -> `use phrone_core::keys::testing::...` fails;
#   case 2: features=testing -> the same code compiles (control).
# Offline only: never touches the network.
#
# Usage: sh tests/ci/feature_gate_test.sh
set -u

REPO_ROOT=$(cd "$(dirname "$0")/../.." && pwd)
WORK=$(mktemp -d "${TMPDIR:-/tmp}/feature_gate_test.XXXXXX")
trap 'rm -rf "$WORK"' EXIT INT TERM
# Share the repo's build cache (phrone-core and its deps are already built).
CARGO_TARGET_DIR="$REPO_ROOT/target"
export CARGO_TARGET_DIR

PASSED=0
FAILED=0
CASE_N=0
RC=0
OUT="$WORK/out.txt"
: >"$OUT"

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

# make_crate DIR FEATURES_TOML -> a crate at DIR importing keys::testing
make_crate() {
    dir=$1
    features=$2
    mkdir -p "$dir/src"
    cat >"$dir/Cargo.toml" <<EOF
[package]
name = "phrone-feature-gate-probe"
version = "0.0.0"
edition = "2024"
publish = false

[dependencies]
phrone-core = { path = "$REPO_ROOT/core"$features }

# Its own workspace: never pulled into the repo's.
[workspace]
EOF
    cat >"$dir/src/lib.rs" <<'EOF'
#[allow(unused_imports)]
use phrone_core::keys::testing::FixedMasterKey;
EOF
    # Same dependency versions as the repo, so --offline finds them cached.
    cp "$REPO_ROOT/Cargo.lock" "$dir/Cargo.lock"
}

# check DIR ; sets RC and OUT
check() {
    (cd "$1" && cargo check --offline --quiet) >"$OUT" 2>&1
    RC=$?
}

offline_problem() {
    grep -Eq 'offline|no matching package|failed to (download|load source)|registry index' "$OUT"
}

case_default_has_no_testing() {
    CASE_N=$((CASE_N + 1))
    name="default build: keys::testing does not exist"
    d="$WORK/default"
    make_crate "$d" ""
    check "$d"
    if [ "$RC" -eq 0 ]; then
        not_ok "$name" "cargo check succeeded: keys::testing is in the default build"
    elif offline_problem; then
        not_ok "$name" "cargo check --offline could not resolve dependencies (not cached?)"
    elif ! grep -Eq 'unresolved import|could not find .*testing|`testing`' "$OUT" \
        || ! grep -q 'testing' "$OUT"; then
        not_ok "$name" "failed, but not because of keys::testing"
    else
        ok "$name"
    fi
}

case_feature_enables_testing() {
    CASE_N=$((CASE_N + 1))
    name="control: features = [\"testing\"] compiles"
    d="$WORK/with-testing"
    make_crate "$d" ', features = ["testing"]'
    check "$d"
    if [ "$RC" -ne 0 ]; then
        if offline_problem; then
            not_ok "$name" "cargo check --offline could not resolve dependencies (not cached?)"
        else
            not_ok "$name" "expected cargo check to succeed with the testing feature"
        fi
    else
        ok "$name"
    fi
}

# --- main ------------------------------------------------------------------

printf 'TAP version 13\n1..2\n'
case_default_has_no_testing
case_feature_enables_testing

printf '# summary: %d passed, %d failed, %d total\n' "$PASSED" "$FAILED" "$CASE_N"
[ "$FAILED" -eq 0 ]
