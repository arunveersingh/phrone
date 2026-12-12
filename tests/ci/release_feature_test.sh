#!/bin/sh
# specs/D1 R20 (backlog note, C2b review F5, C2b R4) — a build of `phroned`
# alone never reaches `phrone_core::keys::testing`.
#
#   case 1: `cargo tree -p phroned` over normal and build edges (dev edges
#           excluded: tests may enable `testing`) shows no
#           `phrone-core feature "testing"`;
#   case 2: a throwaway crate OUTSIDE the workspace that depends on phroned
#           and phrone-core by path, no features, cannot import
#           `keys::testing` (feature unification through phroned would let it);
#   case 3: control: the same crate with phrone-core features=["testing"]
#           compiles, so case 2 fails for the right reason.
# Offline only: never touches the network.
#
# Usage: sh tests/ci/release_feature_test.sh
set -u

REPO_ROOT=$(cd "$(dirname "$0")/../.." && pwd)
WORK=$(mktemp -d "${TMPDIR:-/tmp}/release_feature_test.XXXXXX")
trap 'rm -rf "$WORK"' EXIT INT TERM
# Share the repo's build cache unless the caller chose one.
CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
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

offline_problem() {
    grep -Eq 'offline|no matching package|failed to (download|load source)|registry index' "$OUT"
}

case_tree_has_no_testing() {
    CASE_N=$((CASE_N + 1))
    name="cargo tree -p phroned (normal, build): no phrone-core feature \"testing\""
    (cd "$REPO_ROOT" && cargo tree -p phroned -e normal,build,features --offline) >"$OUT" 2>&1
    RC=$?
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "cargo tree failed"
    elif ! grep -q 'phrone-core' "$OUT"; then
        not_ok "$name" "phrone-core not in the tree (unexpected output)"
    elif grep -q 'phrone-core feature "testing"' "$OUT"; then
        not_ok "$name" "phroned enables phrone-core/testing outside dev-dependencies"
    else
        ok "$name"
    fi
}

# make_crate DIR FEATURES_TOML -> a crate at DIR importing keys::testing
make_crate() {
    dir=$1
    features=$2
    mkdir -p "$dir/src"
    cat >"$dir/Cargo.toml" <<EOF
[package]
name = "phroned-release-probe"
version = "0.0.0"
edition = "2024"
publish = false

[dependencies]
phroned = { path = "$REPO_ROOT/daemon" }
phrone-core = { path = "$REPO_ROOT/core"$features }

# Its own workspace: never pulled into the repo's.
[workspace]
EOF
    cat >"$dir/src/lib.rs" <<'EOF'
#[allow(unused_imports)]
use phrone_core::keys::testing::FixedMasterKey;
EOF
    cp "$REPO_ROOT/Cargo.lock" "$dir/Cargo.lock"
}

check() {
    (cd "$1" && cargo check --release --offline --quiet) >"$OUT" 2>&1
    RC=$?
}

case_probe_has_no_testing() {
    CASE_N=$((CASE_N + 1))
    name="phroned without features: keys::testing is not reachable"
    d="$WORK/default"
    make_crate "$d" ""
    check "$d"
    if [ "$RC" -eq 0 ]; then
        not_ok "$name" "cargo check succeeded: phroned's build reaches keys::testing"
    elif offline_problem; then
        not_ok "$name" "cargo check --offline could not resolve dependencies (not cached?)"
    elif ! grep -q 'testing' "$OUT"; then
        not_ok "$name" "failed, but not because of keys::testing"
    else
        ok "$name"
    fi
}

case_control_compiles() {
    CASE_N=$((CASE_N + 1))
    name="control: phrone-core features = [\"testing\"] compiles"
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

# D1b (final D1 review): phroned's own `testing` feature (the writer's test
# seams) is absent from a release build of phroned too. The forward tree never
# lists the root package's own features, so the inverted tree (-i phroned) is
# used: it lists them, including any that `default` turns on (D1b review H1).
tree_own_features() {
    (cd "$REPO_ROOT" && cargo tree -p phroned -i phroned -e normal,build,features --offline "$@") >"$OUT" 2>&1
    RC=$?
}

case_tree_has_no_phroned_testing() {
    CASE_N=$((CASE_N + 1))
    name="cargo tree -i phroned (normal, build): no phroned feature \"testing\""
    tree_own_features
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "cargo tree failed"
    elif ! grep -q 'phroned feature "default"' "$OUT"; then
        not_ok "$name" "phroned's own features are not listed (unexpected output)"
    elif grep -q 'phroned feature "testing"' "$OUT"; then
        not_ok "$name" "a release build of phroned enables its own testing feature"
    else
        ok "$name"
    fi
}

# Control for case 4 (review M1): the same command with the feature turned
# on shows it, so case 4 fails when a build of phroned enables `testing`.
case_control_tree_shows_phroned_testing() {
    CASE_N=$((CASE_N + 1))
    name="control: cargo tree -i phroned -F testing shows phroned feature \"testing\""
    tree_own_features -F testing
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "cargo tree failed"
    elif grep -q 'phroned feature "testing"' "$OUT"; then
        ok "$name"
    else
        not_ok "$name" "the testing feature is on, but the inverted tree does not show it"
    fi
}

printf 'TAP version 13\n1..5\n'
case_tree_has_no_testing
case_probe_has_no_testing
case_control_compiles
case_tree_has_no_phroned_testing
case_control_tree_shows_phroned_testing

printf '# summary: %d passed, %d failed, %d total\n' "$PASSED" "$FAILED" "$CASE_N"
[ "$FAILED" -eq 0 ]
