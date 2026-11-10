#!/bin/sh
# T5 — tests for scripts/coverage-map.py (requirements R1–R9, specs/T5/).
#
# Every case builds a throwaway fixture tree under $TMPDIR with a tiny
# formal-model §11 table (docs/foundations/formal-model.md), a tiny models
# file (tests/models/mod.rs, same syntax as the real one) and test files with
# `// covers:` tags, then runs `python3 scripts/coverage-map.py --root <fixture>`.
# The last cases run it on the real repository (read-only).
#
# Fixture universe (R1), in universe order:
#   I1 I2 Alpha#1 Alpha#2 Alpha#3 BetaFlag#1 BetaFlag#2      (7 items)
# Alpha#2 has two source states (one item, not two).
#
# Usage: sh tests/ci/coverage_map_test.sh
set -u

REPO_ROOT=$(cd "$(dirname "$0")/../.." && pwd)
MAP="$REPO_ROOT/scripts/coverage-map.py"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/coverage_map_test.XXXXXX")
trap 'rm -rf "$WORK"' EXIT INT TERM

PASSED=0
FAILED=0
CASE_N=0
OUT=/dev/null
RC=0

BASE_ORDER="I1 I2 Alpha#1 Alpha#2 Alpha#3 BetaFlag#1 BetaFlag#2"

# --- helpers ---------------------------------------------------------------

write_formal_model() {
    # write_formal_model ROOT [EXTRA_ROW...]
    root=$1
    shift
    mkdir -p "$root/docs/foundations"
    {
        printf '# Formal model (fixture)\n\n## 10. Something else\n\nNot an invariant: | x | y |\n\n'
        printf '## 11. Invariants a verifier checks\n\n'
        printf '| # | Invariant | Check |\n'
        printf '|---|---|---|\n'
        printf '| I1 | Chain integrity | recompute every hash |\n'
        printf '| I2 | Link signatures | every link matches (§4) |\n'
        for row in "$@"; do
            printf '%s\n' "$row"
        done
        printf '\n## 12. Next section\n\nText mentioning I7 and I8 outside the table.\n'
    } >"$root/docs/foundations/formal-model.md"
}

write_models() {
    # write_models ROOT [EXTRA_ALPHA_TRANSITION_LINE]
    root=$1
    extra=${2:-}
    mkdir -p "$root/tests/models"
    {
        cat <<'EOF'
//! Reference lifecycle machines (fixture).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    Alpha,
    BetaFlag,
}

pub struct Transition {
    pub n: u8,
    pub from: &'static str,
    pub to: &'static str,
    pub actor: Actor,
}

pub const NONE: &str = "∅";

impl Machine {
    pub fn step(&self, from: &str, n: u8) -> Result<&'static str, String> {
        self.transitions
            .iter()
            .find(|t| t.n == n && t.from == from)
            .map(|t| t.to)
            .ok_or_else(|| format!("no transition #{n}"))
    }
}

use Actor::{Phrone, World, You, YouDelete};

const fn t(n: u8, from: &'static str, to: &'static str, actor: Actor) -> Transition {
    Transition { n, from, to, actor }
}

static ALPHA: Machine = Machine {
    kind: ObjectKind::Alpha,
    states: &[
        "A",
        "B",
        "C",
    ],
    initial: &["A"],
    in_use: &["B"],
    transitions: &[
        t(1, NONE, "A", Phrone),
        t(2, "A", "B", You),
        t(2, "C", "B", You),
        t(3, "B", "C", World),
EOF
        if [ -n "$extra" ]; then
            printf '        %s\n' "$extra"
        fi
        cat <<'EOF'
    ],
};

static BETA_FLAG: Machine = Machine {
    kind: ObjectKind::BetaFlag,
    states: &["Raised", "Cleared"],
    initial: &["Raised"],
    in_use: &[],
    transitions: &[t(1, NONE, "Raised", Phrone), t(2, "Raised", "Cleared", You)],
};

pub fn machine(kind: ObjectKind) -> &'static Machine {
    match kind {
        ObjectKind::Alpha => &ALPHA,
        ObjectKind::BetaFlag => &BETA_FLAG,
    }
}
EOF
    } >"$root/tests/models/mod.rs"
}

write_tests_a() {
    # Covers I1, I2, Alpha#1, Alpha#2, Alpha#3 — one test each.
    mkdir -p "$1/tests/properties"
    cat >"$1/tests/properties/a.rs" <<'EOF'
//! Fixture tests.

use proptest::prelude::*;

// covers: I1
#[test]
fn covers_i1() {}

fn helper_not_a_test() {}

proptest! {
    #![proptest_config(ProptestConfig::default())]

    /// A property.
    // covers: I2
    #[test]
    fn prop_i2(x in 0..1u8) {
        let _ = x;
    }
}

#[cfg(test)]
mod inner {
    // covers: Alpha#1, Alpha#2
    #[test]
    pub fn alpha_one_two() {}

    // covers: Alpha#3
    #[test]
    async fn alpha_three() {}
}
EOF
}

write_tests_beta() {
    # Covers BetaFlag#1 and BetaFlag#2 with one test.
    mkdir -p "$1/tests/properties"
    cat >"$1/tests/properties/beta.rs" <<'EOF'
// covers: BetaFlag#1 BetaFlag#2
#[test]
fn beta_both() {}
EOF
}

# new_fixture NAME -> prints path of a fully covered fixture tree
new_fixture() {
    root="$WORK/$1"
    mkdir -p "$root"
    write_formal_model "$root"
    write_models "$root"
    write_tests_a "$root"
    write_tests_beta "$root"
    printf '%s\n' "$root"
}

# run_map ROOT [args...] ; sets OUT (file) and RC
run_map() {
    root=$1
    shift
    OUT="$WORK/out.$CASE_N.txt"
    if [ ! -f "$MAP" ]; then
        printf 'scripts/coverage-map.py does not exist\n' >"$OUT"
        RC=127
        return
    fi
    python3 "$MAP" --root "$root" "$@" >"$OUT" 2>&1
    RC=$?
}

has_line() {
    grep -Eq "$1" "$OUT"
}

count_lines() {
    grep -Ec "$1" "$OUT"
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

# item ids in output order (COVERED/PENDING/UNCOVERED lines), space separated
item_order() {
    grep -E '^(COVERED|PENDING|UNCOVERED) ' "$OUT" | awk '{print $2}' | tr '\n' ' ' | sed 's/ $//'
}

# summary RE for given counts
summary_re() {
    printf '^coverage: %s/%s covered, %s pending, %s uncovered, %s errors$' "$1" "$2" "$3" "$4" "$5"
}

# last_line_is RE — the summary is the final line of output (R7)
last_line_is() {
    tail -n 1 "$OUT" | grep -Eq "$1"
}

# error_at FILE LINE — an ERROR line for FILE:LINE (path may be relative to
# the root or absolute; message non-empty)
error_at() {
    f=$(printf '%s' "$1" | sed 's/[].[\*^$()+?{}|/]/\\&/g')
    has_line "^ERROR (.*/)?$f:$2: .+"
}

# --- cases: R1 universe, R7 format, R8 exit 0 --------------------------------

case_all_covered() {
    CASE_N=$((CASE_N + 1))
    name="all items covered -> exit 0, COVERED lines, summary (R1, R7, R8)"
    d=$(new_fixture all)
    run_map "$d"
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "expected exit 0"
        return
    fi
    for id in I1 I2 Alpha#1 Alpha#2 Alpha#3 BetaFlag#1 BetaFlag#2; do
        if ! has_line "^COVERED $id 1 test\\(s\\)\$"; then
            not_ok "$name" "expected line: COVERED $id 1 test(s)"
            return
        fi
    done
    if has_line '^(UNCOVERED|PENDING|ERROR) '; then
        not_ok "$name" "unexpected UNCOVERED/PENDING/ERROR line"
    elif ! last_line_is "$(summary_re 7 7 0 0 0)"; then
        not_ok "$name" "last line must be: coverage: 7/7 covered, 0 pending, 0 uncovered, 0 errors"
    else
        ok "$name"
    fi
}

case_universe_order() {
    CASE_N=$((CASE_N + 1))
    name="one line per item, universe order: invariants then transitions (R1, R7)"
    d=$(new_fixture order)
    run_map "$d"
    got=$(item_order)
    if [ "$got" != "$BASE_ORDER" ]; then
        not_ok "$name" "item order: expected '$BASE_ORDER', got '$got'"
    else
        ok "$name"
    fi
}

case_multi_source_dedup() {
    CASE_N=$((CASE_N + 1))
    name="transition with several source states is one item (R1)"
    d=$(new_fixture dedup)
    run_map "$d"
    n=$(count_lines '^(COVERED|PENDING|UNCOVERED) Alpha#2( |$)')
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "expected exit 0"
    elif [ "$n" -ne 1 ]; then
        not_ok "$name" "expected exactly one Alpha#2 line, got $n"
    else
        ok "$name"
    fi
}

case_not_hardcoded() {
    CASE_N=$((CASE_N + 1))
    name="new invariant row and new transition become new items (R1)"
    d="$WORK/newitems"
    mkdir -p "$d"
    write_formal_model "$d" '| I3 | Brand new | check it |'
    write_models "$d" 't(4, "C", "A", Phrone),'
    write_tests_a "$d"
    write_tests_beta "$d"
    run_map "$d"
    got=$(item_order)
    want="I1 I2 I3 Alpha#1 Alpha#2 Alpha#3 Alpha#4 BetaFlag#1 BetaFlag#2"
    if [ "$RC" -ne 1 ]; then
        not_ok "$name" "expected exit 1 (two new uncovered items)"
    elif ! has_line '^UNCOVERED I3$' || ! has_line '^UNCOVERED Alpha#4$'; then
        not_ok "$name" "expected UNCOVERED I3 and UNCOVERED Alpha#4"
    elif [ "$got" != "$want" ]; then
        not_ok "$name" "item order: expected '$want', got '$got'"
    elif ! last_line_is "$(summary_re 7 9 0 2 0)"; then
        not_ok "$name" "last line must be: coverage: 7/9 covered, 0 pending, 2 uncovered, 0 errors"
    else
        ok "$name"
    fi
}

# --- cases: uncovered (R7, R8) ------------------------------------------------

case_one_uncovered() {
    CASE_N=$((CASE_N + 1))
    name="one uncovered item -> exit 1 with UNCOVERED line (R7, R8)"
    d=$(new_fixture uncovered)
    cat >"$d/tests/properties/beta.rs" <<'EOF'
// covers: BetaFlag#1
#[test]
fn beta_one() {}
EOF
    run_map "$d"
    if [ "$RC" -ne 1 ]; then
        not_ok "$name" "expected exit 1"
    elif ! has_line '^UNCOVERED BetaFlag#2$'; then
        not_ok "$name" "expected line: UNCOVERED BetaFlag#2"
    elif ! has_line '^COVERED BetaFlag#1 1 test\(s\)$'; then
        not_ok "$name" "expected line: COVERED BetaFlag#1 1 test(s)"
    elif ! last_line_is "$(summary_re 6 7 0 1 0)"; then
        not_ok "$name" "last line must be: coverage: 6/7 covered, 0 pending, 1 uncovered, 0 errors"
    else
        ok "$name"
    fi
}

case_uncovered_invariant() {
    CASE_N=$((CASE_N + 1))
    name="untagged invariant -> UNCOVERED I1, exit 1 (R1, R8)"
    d=$(new_fixture uncov_inv)
    sed 's/^\/\/ covers: I1$/\/\/ (no tag here)/' "$d/tests/properties/a.rs" >"$d/a.tmp" \
        && mv "$d/a.tmp" "$d/tests/properties/a.rs"
    run_map "$d"
    if [ "$RC" -ne 1 ]; then
        not_ok "$name" "expected exit 1"
    elif ! has_line '^UNCOVERED I1$'; then
        not_ok "$name" "expected line: UNCOVERED I1"
    elif ! last_line_is "$(summary_re 6 7 0 1 0)"; then
        not_ok "$name" "last line must be: coverage: 6/7 covered, 0 pending, 1 uncovered, 0 errors"
    else
        ok "$name"
    fi
}

case_counts_tests() {
    CASE_N=$((CASE_N + 1))
    name="several tests covering one item are counted (R7)"
    d=$(new_fixture counts)
    cat >"$d/tests/properties/more.rs" <<'EOF'
// covers: I1
#[test]
fn again_i1() {}

// covers: I1, BetaFlag#2
#[test]
fn and_again_i1() {}
EOF
    run_map "$d"
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "expected exit 0"
    elif ! has_line '^COVERED I1 3 test\(s\)$'; then
        not_ok "$name" "expected line: COVERED I1 3 test(s)"
    elif ! has_line '^COVERED BetaFlag#2 2 test\(s\)$'; then
        not_ok "$name" "expected line: COVERED BetaFlag#2 2 test(s)"
    else
        ok "$name"
    fi
}

# --- cases: R2 tag syntax -----------------------------------------------------

case_range_expands() {
    CASE_N=$((CASE_N + 1))
    name="range Kind#a-b expands inclusively (R2)"
    d=$(new_fixture range)
    cat >"$d/tests/properties/a.rs" <<'EOF'
// covers: I1, I2
#[test]
fn invariants() {}

// covers: Alpha#1-3
#[test]
fn whole_alpha() {}
EOF
    run_map "$d"
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "expected exit 0"
        return
    fi
    for id in Alpha#1 Alpha#2 Alpha#3; do
        if ! has_line "^COVERED $id 1 test\\(s\\)\$"; then
            not_ok "$name" "expected line: COVERED $id 1 test(s)"
            return
        fi
    done
    if ! last_line_is "$(summary_re 7 7 0 0 0)"; then
        not_ok "$name" "last line must be: coverage: 7/7 covered, 0 pending, 0 uncovered, 0 errors"
    else
        ok "$name"
    fi
}

case_partial_range() {
    CASE_N=$((CASE_N + 1))
    name="range covers only its own numbers (R2)"
    d=$(new_fixture partrange)
    cat >"$d/tests/properties/a.rs" <<'EOF'
// covers: I1, I2
#[test]
fn invariants() {}

// covers: Alpha#2-3
#[test]
fn most_of_alpha() {}
EOF
    run_map "$d"
    if [ "$RC" -ne 1 ]; then
        not_ok "$name" "expected exit 1 (Alpha#1 uncovered)"
    elif ! has_line '^UNCOVERED Alpha#1$'; then
        not_ok "$name" "expected line: UNCOVERED Alpha#1"
    elif ! has_line '^COVERED Alpha#2 1 test\(s\)$' || ! has_line '^COVERED Alpha#3 1 test\(s\)$'; then
        not_ok "$name" "expected COVERED Alpha#2 and Alpha#3"
    else
        ok "$name"
    fi
}

case_multiple_ids() {
    CASE_N=$((CASE_N + 1))
    name="several ids per tag, commas and/or spaces (R2)"
    d=$(new_fixture multi)
    cat >"$d/tests/properties/a.rs" <<'EOF'
// covers: I1,I2 Alpha#1 , Alpha#2,  Alpha#3
#[test]
fn everything_alpha() {}
EOF
    cat >"$d/tests/properties/beta.rs" <<'EOF'
//covers:BetaFlag#1,BetaFlag#2
#[test]
fn beta_both() {}
EOF
    run_map "$d"
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "expected exit 0"
        return
    fi
    for id in I1 I2 Alpha#1 Alpha#2 Alpha#3 BetaFlag#1 BetaFlag#2; do
        if ! has_line "^COVERED $id 1 test\\(s\\)\$"; then
            not_ok "$name" "expected line: COVERED $id 1 test(s)"
            return
        fi
    done
    ok "$name"
}

case_multiple_tag_lines() {
    CASE_N=$((CASE_N + 1))
    name="two tag lines above one test both count (R2, R3)"
    d=$(new_fixture twotags)
    cat >"$d/tests/properties/beta.rs" <<'EOF'
/// Doc comment.
// covers: BetaFlag#1
// covers: BetaFlag#2
#[test]
fn beta_both() {}
EOF
    run_map "$d"
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "expected exit 0"
    elif ! has_line '^COVERED BetaFlag#1 1 test\(s\)$' || ! has_line '^COVERED BetaFlag#2 1 test\(s\)$'; then
        not_ok "$name" "expected COVERED BetaFlag#1 and BetaFlag#2"
    else
        ok "$name"
    fi
}

# --- cases: R3 tag must be on a test ------------------------------------------

case_tag_not_on_test() {
    CASE_N=$((CASE_N + 1))
    name="tag on a non-test fn -> ERROR file:line, exit 1 (R3)"
    d=$(new_fixture notest)
    cat >"$d/tests/properties/bad.rs" <<'EOF'
// covers: BetaFlag#2
fn helper() {}

#[test]
fn later_test() {}
EOF
    run_map "$d"
    if [ "$RC" -ne 1 ]; then
        not_ok "$name" "expected exit 1"
    elif ! error_at tests/properties/bad.rs 1; then
        not_ok "$name" "expected line: ERROR tests/properties/bad.rs:1: <message>"
    elif ! has_line '^COVERED BetaFlag#2 1 test\(s\)$'; then
        not_ok "$name" "the misplaced tag must not count: expected COVERED BetaFlag#2 1 test(s)"
    elif ! last_line_is "$(summary_re 7 7 0 0 1)"; then
        not_ok "$name" "last line must be: coverage: 7/7 covered, 0 pending, 0 uncovered, 1 errors"
    else
        ok "$name"
    fi
}

case_misplaced_tag_does_not_cover() {
    CASE_N=$((CASE_N + 1))
    name="misplaced tag does not cover its item (R3)"
    d=$(new_fixture notest2)
    cat >"$d/tests/properties/beta.rs" <<'EOF'
// covers: BetaFlag#1
#[test]
fn beta_one() {}

// covers: BetaFlag#2
pub fn not_a_test() {}

#[test]
fn unrelated() {}
EOF
    run_map "$d"
    if [ "$RC" -ne 1 ]; then
        not_ok "$name" "expected exit 1"
    elif ! has_line '^UNCOVERED BetaFlag#2$'; then
        not_ok "$name" "expected line: UNCOVERED BetaFlag#2"
    elif ! error_at tests/properties/beta.rs 5; then
        not_ok "$name" "expected line: ERROR tests/properties/beta.rs:5: <message>"
    elif ! last_line_is "$(summary_re 6 7 0 1 1)"; then
        not_ok "$name" "last line must be: coverage: 6/7 covered, 0 pending, 1 uncovered, 1 errors"
    else
        ok "$name"
    fi
}

case_tag_without_fn() {
    CASE_N=$((CASE_N + 1))
    name="tag with no fn after it -> ERROR file:line (R3)"
    d=$(new_fixture nofn)
    cat >"$d/tests/properties/tail.rs" <<'EOF'
#[test]
fn a_test() {}
// covers: I1
EOF
    run_map "$d"
    if [ "$RC" -ne 1 ]; then
        not_ok "$name" "expected exit 1"
    elif ! error_at tests/properties/tail.rs 3; then
        not_ok "$name" "expected line: ERROR tests/properties/tail.rs:3: <message>"
    else
        ok "$name"
    fi
}

case_errors_after_items() {
    CASE_N=$((CASE_N + 1))
    name="ERROR lines come after all item lines, summary last (R7)"
    d=$(new_fixture errorder)
    cat >"$d/tests/properties/bad.rs" <<'EOF'
// covers: I2
fn helper() {}
EOF
    run_map "$d"
    last_item=$(grep -nE '^(COVERED|PENDING|UNCOVERED) ' "$OUT" | tail -n 1 | cut -d: -f1)
    first_err=$(grep -nE '^ERROR ' "$OUT" | head -n 1 | cut -d: -f1)
    if [ -z "$last_item" ] || [ -z "$first_err" ]; then
        not_ok "$name" "expected both item lines and an ERROR line"
    elif [ "$first_err" -le "$last_item" ]; then
        not_ok "$name" "ERROR line $first_err is before item line $last_item"
    elif ! last_line_is '^coverage: '; then
        not_ok "$name" "summary must be the last line"
    else
        ok "$name"
    fi
}

# --- cases: R4 unknown ids ----------------------------------------------------

# case_unknown ID LABEL — a tag with one bad id on a real test is an ERROR at
# that file and line; nothing else changes; exit 1.
case_unknown() {
    CASE_N=$((CASE_N + 1))
    bad=$1
    name="unknown id '$bad' ($2) -> ERROR file:line, exit 1 (R4)"
    d=$(new_fixture "unknown$CASE_N")
    {
        printf '#[test]\nfn first() {}\n\n'
        printf '// covers: %s\n' "$bad"
        printf '#[test]\nfn bad_tag() {}\n'
    } >"$d/tests/properties/unknown.rs"
    run_map "$d"
    if [ "$RC" -ne 1 ]; then
        not_ok "$name" "expected exit 1"
    elif ! error_at tests/properties/unknown.rs 4; then
        not_ok "$name" "expected line: ERROR tests/properties/unknown.rs:4: <message>"
    elif has_line '^UNCOVERED '; then
        not_ok "$name" "no item should become uncovered"
    elif ! last_line_is "$(summary_re 7 7 0 0 1)"; then
        not_ok "$name" "last line must be: coverage: 7/7 covered, 0 pending, 0 uncovered, 1 errors"
    else
        ok "$name"
    fi
}

# --- cases: R5 pending --------------------------------------------------------

case_only_ignored() {
    CASE_N=$((CASE_N + 1))
    name="item covered only by ignored test -> PENDING, exit 0 (R5)"
    d=$(new_fixture pending)
    cat >"$d/tests/properties/beta.rs" <<'EOF'
// covers: BetaFlag#1
#[test]
fn beta_one() {}

// covers: BetaFlag#2
#[test]
#[ignore = "pending(X1 something)"]
fn beta_two() {}
EOF
    run_map "$d"
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "expected exit 0 (pending does not fail)"
    elif ! has_line '^PENDING BetaFlag#2 1 test\(s\)$'; then
        not_ok "$name" "expected line: PENDING BetaFlag#2 1 test(s)"
    elif has_line '^COVERED BetaFlag#2 '; then
        not_ok "$name" "BetaFlag#2 must not be COVERED"
    elif ! last_line_is "$(summary_re 6 7 1 0 0)"; then
        not_ok "$name" "last line must be: coverage: 6/7 covered, 1 pending, 0 uncovered, 0 errors"
    else
        ok "$name"
    fi
}

case_ignored_variants() {
    CASE_N=$((CASE_N + 1))
    name="#[ignore] before #[test], several ignored tests -> PENDING n (R5)"
    d=$(new_fixture pending2)
    cat >"$d/tests/properties/beta.rs" <<'EOF'
// covers: BetaFlag#1
#[test]
fn beta_one() {}

// covers: BetaFlag#2
#[ignore]
#[test]
fn beta_two() {}

    // covers: BetaFlag#2
    #[test]
    #[ignore = "pending(Y)"]
    fn beta_two_again() {}
EOF
    run_map "$d"
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "expected exit 0"
    elif ! has_line '^PENDING BetaFlag#2 2 test\(s\)$'; then
        not_ok "$name" "expected line: PENDING BetaFlag#2 2 test(s)"
    else
        ok "$name"
    fi
}

case_mixed_ignored() {
    CASE_N=$((CASE_N + 1))
    name="one ignored and one running test -> COVERED, not PENDING (R5)"
    d=$(new_fixture mixed)
    cat >"$d/tests/properties/beta.rs" <<'EOF'
// covers: BetaFlag#1, BetaFlag#2
#[test]
fn beta_both() {}

// covers: BetaFlag#2
#[test]
#[ignore = "pending(Z)"]
fn beta_two_pending() {}
EOF
    run_map "$d"
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "expected exit 0"
    elif ! has_line '^COVERED BetaFlag#2 [0-9]+ test\(s\)$'; then
        not_ok "$name" "expected line: COVERED BetaFlag#2 <n> test(s)"
    elif has_line '^PENDING '; then
        not_ok "$name" "unexpected PENDING line"
    elif ! last_line_is "$(summary_re 7 7 0 0 0)"; then
        not_ok "$name" "last line must be: coverage: 7/7 covered, 0 pending, 0 uncovered, 0 errors"
    else
        ok "$name"
    fi
}

case_ignore_scope() {
    CASE_N=$((CASE_N + 1))
    name="#[ignore] of the NEXT test does not make a tag pending (R5)"
    d=$(new_fixture ignscope)
    cat >"$d/tests/properties/beta.rs" <<'EOF'
// covers: BetaFlag#1, BetaFlag#2
#[test]
fn beta_both() {}

#[test]
#[ignore = "pending(other)"]
fn other_pending() {}
EOF
    run_map "$d"
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "expected exit 0"
    elif ! has_line '^COVERED BetaFlag#2 1 test\(s\)$'; then
        not_ok "$name" "expected line: COVERED BetaFlag#2 1 test(s)"
    else
        ok "$name"
    fi
}

# --- cases: R6 sources --------------------------------------------------------

case_non_rs_ignored() {
    CASE_N=$((CASE_N + 1))
    name="tags in non-.rs files and outside tests/ harness/ are ignored (R6)"
    d=$(new_fixture nonrs)
    cat >"$d/tests/properties/beta.rs" <<'EOF'
// covers: BetaFlag#1
#[test]
fn beta_one() {}
EOF
    tagged='// covers: BetaFlag#2, Nope#9
#[test]
fn would_cover() {}
'
    mkdir -p "$d/tests/scenarios" "$d/core/src" "$d/docs" "$d/harness"
    printf '%s' "$tagged" >"$d/tests/properties/notes.md"
    printf '%s' "$tagged" >"$d/tests/scenarios/s1.scenario"
    printf '%s' "$tagged" >"$d/tests/properties/beta.rs.txt"
    printf '%s' "$tagged" >"$d/harness/README"
    printf '%s' "$tagged" >"$d/core/src/lib.rs"
    printf '%s' "$tagged" >"$d/docs/example.rs"
    printf '%s' "$tagged" >"$d/top.rs"
    run_map "$d"
    if [ "$RC" -ne 1 ]; then
        not_ok "$name" "expected exit 1 (BetaFlag#2 still uncovered)"
    elif ! has_line '^UNCOVERED BetaFlag#2$'; then
        not_ok "$name" "expected line: UNCOVERED BetaFlag#2"
    elif has_line '^ERROR '; then
        not_ok "$name" "files that are not scanned must not produce errors"
    elif ! last_line_is "$(summary_re 6 7 0 1 0)"; then
        not_ok "$name" "last line must be: coverage: 6/7 covered, 0 pending, 1 uncovered, 0 errors"
    else
        ok "$name"
    fi
}

case_harness_scanned() {
    CASE_N=$((CASE_N + 1))
    name="*.rs under harness/ and nested tests/ dirs are scanned (R6)"
    d=$(new_fixture harness)
    rm -f "$d/tests/properties/beta.rs"
    mkdir -p "$d/harness/src/deep/er" "$d/tests/a/b/c"
    cat >"$d/harness/src/deep/er/x.rs" <<'EOF'
#[cfg(test)]
mod tests {
    // covers: BetaFlag#1
    #[test]
    fn in_harness() {}
}
EOF
    cat >"$d/tests/a/b/c/y.rs" <<'EOF'
// covers: BetaFlag#2
#[test]
fn deep_test() {}
EOF
    run_map "$d"
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "expected exit 0"
    elif ! has_line '^COVERED BetaFlag#1 1 test\(s\)$' || ! has_line '^COVERED BetaFlag#2 1 test\(s\)$'; then
        not_ok "$name" "expected COVERED BetaFlag#1 and BetaFlag#2"
    else
        ok "$name"
    fi
}

# --- cases: R8 exit 2 ---------------------------------------------------------

case_missing_models() {
    CASE_N=$((CASE_N + 1))
    name="missing tests/models/mod.rs -> exit 2 (R8)"
    d=$(new_fixture nomodels)
    rm -f "$d/tests/models/mod.rs"
    run_map "$d"
    if [ "$RC" -ne 2 ]; then
        not_ok "$name" "expected exit 2"
    else
        ok "$name"
    fi
}

case_missing_formal_model() {
    CASE_N=$((CASE_N + 1))
    name="missing docs/foundations/formal-model.md -> exit 2 (R8)"
    d=$(new_fixture noformal)
    rm -f "$d/docs/foundations/formal-model.md"
    run_map "$d"
    if [ "$RC" -ne 2 ]; then
        not_ok "$name" "expected exit 2"
    else
        ok "$name"
    fi
}

case_empty_universe() {
    CASE_N=$((CASE_N + 1))
    name="zero items in universe -> exit 2 (R8)"
    d="$WORK/empty"
    mkdir -p "$d/docs/foundations" "$d/tests/models"
    printf '# nothing\n\n| # | Invariant |\n|---|---|\n' >"$d/docs/foundations/formal-model.md"
    printf '//! no machines here\npub fn nothing() {}\n' >"$d/tests/models/mod.rs"
    run_map "$d"
    if [ "$RC" -ne 2 ]; then
        not_ok "$name" "expected exit 2"
    else
        ok "$name"
    fi
}

case_missing_root() {
    CASE_N=$((CASE_N + 1))
    name="--root that does not exist -> exit 2 (R8, R9)"
    run_map "$WORK/does-not-exist"
    if [ "$RC" -ne 2 ]; then
        not_ok "$name" "expected exit 2"
    else
        ok "$name"
    fi
}

# --- cases: R9 script, real repository ----------------------------------------

case_stdlib_only() {
    CASE_N=$((CASE_N + 1))
    name="script uses the Python standard library only (R9)"
    OUT="$WORK/out.$CASE_N.txt"
    RC=0
    if [ ! -f "$MAP" ]; then
        printf 'scripts/coverage-map.py does not exist\n' >"$OUT"
        RC=127
        not_ok "$name" "script missing"
        return
    fi
    python3 - "$MAP" >"$OUT" 2>&1 <<'EOF'
import ast, sys
src = open(sys.argv[1], encoding="utf-8").read()
tree = ast.parse(src)
names = set()
for node in ast.walk(tree):
    if isinstance(node, ast.Import):
        names.update(a.name.split(".")[0] for a in node.names)
    elif isinstance(node, ast.ImportFrom) and node.module and node.level == 0:
        names.add(node.module.split(".")[0])
std = set(getattr(sys, "stdlib_module_names", ())) | {"__future__"}
if not std:
    print("python3 >= 3.10 needed for sys.stdlib_module_names; skipping strictness")
    sys.exit(0)
bad = sorted(n for n in names if n not in std)
if bad:
    print("non-stdlib imports:", ", ".join(bad))
    sys.exit(1)
EOF
    RC=$?
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "non-standard-library import"
    else
        ok "$name"
    fi
}

case_real_repo() {
    CASE_N=$((CASE_N + 1))
    name="real repository -> exit 0, covered never regresses, pending honest (R5, R8, R11, R12)"
    run_map "$REPO_ROOT"
    # Covered never regresses: this list only grows.
    missing_cov=""
    for id in I1 I2 I6 I7 I8; do
        has_line "^COVERED $id [0-9]+ test\\(s\\)\$" || missing_cov="$missing_cov $id"
    done
    # Pending is honest: PENDING lines are well-formed and match the summary.
    pending_lines=$(count_lines '^PENDING ')
    pending_ok=$(count_lines '^PENDING [^ ]+ [0-9]+ test\(s\)$')
    summary_pending=$(tail -n 1 "$OUT" | sed -nE 's/^coverage: [0-9]+\/[0-9]+ covered, ([0-9]+) pending, .*$/\1/p')
    # Every invariant appears exactly once as COVERED or PENDING.
    bad_inv=""
    for id in $(grep -E '^(COVERED|PENDING|UNCOVERED) I[0-9]+ ' "$OUT" | awk '{print $2}' | sort -u); do
        [ "$(count_lines "^(COVERED|PENDING) $id ")" -eq 1 ] || bad_inv="$bad_inv $id"
    done
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "expected exit 0 on the real repository"
    elif has_line '^(UNCOVERED|ERROR) '; then
        not_ok "$name" "unexpected UNCOVERED or ERROR line"
    elif ! has_line '^COVERED I2 [0-9]+ test\(s\)$' || ! has_line '^COVERED I7 [0-9]+ test\(s\)$'; then
        not_ok "$name" "expected I2 and I7 COVERED (generator properties)"
    elif [ -n "$missing_cov" ]; then
        not_ok "$name" "covered must never regress; not COVERED:$missing_cov"
    elif [ "$pending_lines" -ne "$pending_ok" ]; then
        not_ok "$name" "malformed PENDING line (expected 'PENDING <id> <n> test(s)')"
    elif [ -z "$summary_pending" ] || [ "$pending_lines" -ne "$summary_pending" ]; then
        not_ok "$name" "PENDING lines ($pending_lines) must equal the summary's pending count (${summary_pending:-none})"
    elif [ -n "$bad_inv" ]; then
        not_ok "$name" "each invariant must appear exactly once as COVERED or PENDING:$bad_inv"
    elif ! has_line '^COVERED Decision#6 [0-9]+ test\(s\)$' || ! has_line '^COVERED Link#1 [0-9]+ test\(s\)$' \
        || ! has_line '^COVERED ReviewFlag#2 [0-9]+ test\(s\)$'; then
        not_ok "$name" "expected lifecycle transitions COVERED"
    elif [ "$(count_lines '^(COVERED|PENDING|UNCOVERED) Decision#6( |$)')" -ne 1 ]; then
        not_ok "$name" "Decision#6 (two source states) must be one item"
    elif ! last_line_is '^coverage: [0-9]+/[0-9]+ covered, [0-9]+ pending, 0 uncovered, 0 errors$'; then
        not_ok "$name" "last line must be a summary with 0 uncovered, 0 errors"
    else
        ok "$name"
    fi
}

case_default_root() {
    CASE_N=$((CASE_N + 1))
    name="no --root -> repository root, from any working directory (R9)"
    OUT="$WORK/out.$CASE_N.txt"
    if [ ! -f "$MAP" ]; then
        printf 'scripts/coverage-map.py does not exist\n' >"$OUT"
        RC=127
        not_ok "$name" "script missing"
        return
    fi
    (cd "$WORK" && python3 "$MAP") >"$OUT" 2>&1
    RC=$?
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "expected exit 0"
    elif ! has_line '^COVERED Decision#1 [0-9]+ test\(s\)$'; then
        not_ok "$name" "expected the real universe (COVERED Decision#1 ...)"
    else
        ok "$name"
    fi
}

# --- review regressions (T5 independent review) ------------------------------

# rv_expect NAME RE [RC]: expect a line matching RE (and exit RC if given)
rv_expect() {
    if [ -n "${3:-}" ] && [ "$RC" -ne "$3" ]; then
        not_ok "$1" "expected exit $3"
    elif ! has_line "$2"; then
        not_ok "$1" "expected a line matching $2"
    else
        ok "$1"
    fi
}

drop_i1_tag() {
    sed '/^\/\/ covers: I1$/d' "$1/tests/properties/a.rs" >"$1/x" && mv "$1/x" "$1/tests/properties/a.rs"
}

# R1 finding 1: the tag must sit on the test; no other item may come between.
case_rv_tag_window_item() {
    CASE_N=$((CASE_N + 1))
    d=$(new_fixture rvwin)
    drop_i1_tag "$d"
    cat >"$d/tests/properties/w.rs" <<'EOF'
// covers: I1
struct NotATest;
#[cfg(any())]
mod disabled {
    #[test]
    fn far_away() {}
}
EOF
    run_map "$d"
    if ! error_at tests/properties/w.rs 1 || has_line '^COVERED I1 '; then
        not_ok "tag separated from a test by another item -> ERROR, not COVERED (review 1)" "expected ERROR at w.rs:1 and I1 not covered"
    else
        ok "tag separated from a test by another item -> ERROR, not COVERED (review 1)"
    fi
}

case_rv_tag_const_fn() {
    CASE_N=$((CASE_N + 1))
    d=$(new_fixture rvconst)
    cat >"$d/tests/properties/c.rs" <<'EOF'
// covers: Alpha#2
const fn h() {}
#[test]
fn y() {}
EOF
    run_map "$d"
    if ! error_at tests/properties/c.rs 1; then
        not_ok "tag on a const fn -> ERROR (review 1)" "expected ERROR at c.rs:1"
    else
        ok "tag on a const fn -> ERROR (review 1)"
    fi
}

# R5 finding 2: ignore written on the #[test] line or via cfg_attr.
case_rv_ignore_same_line() {
    CASE_N=$((CASE_N + 1))
    d=$(new_fixture rvign1)
    drop_i1_tag "$d"
    printf '// covers: I1\n#[test] #[ignore = "pending(C1)"]\nfn p() {}\n' >"$d/tests/properties/p.rs"
    run_map "$d"
    rv_expect "#[test] #[ignore] on one line -> PENDING (review 2)" '^PENDING I1 1 test\(s\)$' 0
}

case_rv_ignore_cfg_attr() {
    CASE_N=$((CASE_N + 1))
    d=$(new_fixture rvign2)
    drop_i1_tag "$d"
    printf '// covers: I1\n#[test]\n#[cfg_attr(all(), ignore)]\nfn p() {}\n' >"$d/tests/properties/p.rs"
    run_map "$d"
    rv_expect "cfg_attr(..., ignore) -> PENDING (review 2)" '^PENDING I1 1 test\(s\)$' 0
}

# finding 3: tags inside block comments do not count.
case_rv_block_comment() {
    CASE_N=$((CASE_N + 1))
    d=$(new_fixture rvblock)
    drop_i1_tag "$d"
    printf '/*\n// covers: I1\n#[test]\nfn x() {}\n*/\n/* // covers: I1 */ #[test]\nfn y() {}\n' >"$d/tests/properties/b.rs"
    run_map "$d"
    rv_expect "tag inside a block comment does not count (review 3)" '^UNCOVERED I1$' 1
}

# finding 4: the universe must not shrink silently.
case_rv_transition_spaced() {
    CASE_N=$((CASE_N + 1))
    d=$(new_fixture rvsp)
    write_models "$d" 't (4, "C", "A", You),'
    run_map "$d"
    rv_expect "'t (4, …)' is still a transition (review 4)" '^UNCOVERED Alpha#4$' 1
}

case_rv_transition_after_brace_string() {
    CASE_N=$((CASE_N + 1))
    d=$(new_fixture rvbr)
    write_models "$d" 't(4, "}", "A", You), // } in a comment'
    run_map "$d"
    rv_expect "'}' in a string or comment does not end the machine (review 4)" '^UNCOVERED Alpha#4$' 1
}

case_rv_pub_crate_static() {
    CASE_N=$((CASE_N + 1))
    d=$(new_fixture rvpub)
    sed 's/^static BETA_FLAG/pub(crate) static BETA_FLAG/' "$d/tests/models/mod.rs" >"$d/x" && mv "$d/x" "$d/tests/models/mod.rs"
    run_map "$d"
    rv_expect "pub(crate) static machine is still read (review 4)" '^COVERED BetaFlag#2 ' 0
}

case_rv_unparsed_transition() {
    CASE_N=$((CASE_N + 1))
    d=$(new_fixture rvstray)
    printf 'static STRAY: [Transition; 1] = [t(9, NONE, "A", Phrone)];\n' >>"$d/tests/models/mod.rs"
    run_map "$d"
    if [ "$RC" -ne 2 ]; then
        not_ok "t(…) outside any machine -> exit 2 (review 4)" "expected exit 2"
    else
        ok "t(…) outside any machine -> exit 2 (review 4)"
    fi
}

case_rv_invariant_backticks() {
    CASE_N=$((CASE_N + 1))
    d=$(new_fixture rvbt)
    write_formal_model "$d" '| `I3` | New | check |'
    run_map "$d"
    rv_expect "backticked I3 row is an item (review 4)" '^UNCOVERED I3$' 1
}

case_rv_invariant_odd_row() {
    CASE_N=$((CASE_N + 1))
    d=$(new_fixture rvodd)
    write_formal_model "$d" '| I3 (new) | New | check |'
    run_map "$d"
    if [ "$RC" -ne 2 ]; then
        not_ok "unrecognised §11 row -> exit 2 (review 4)" "expected exit 2"
    else
        ok "unrecognised §11 row -> exit 2 (review 4)"
    fi
}

# finding 6: rows outside §11 are not invariants; I01 is I1.
case_rv_rows_outside_s11() {
    CASE_N=$((CASE_N + 1))
    d=$(new_fixture rvout)
    f="$d/docs/foundations/formal-model.md"
    sed 's/^Not an invariant: | x | y |$/| I10 | other | table |/' "$f" >"$d/x" && mv "$d/x" "$f"
    sed 's/^| I1 | Chain/| I01 | Chain/' "$f" >"$d/x" && mv "$d/x" "$f"
    run_map "$d"
    if [ "$RC" -ne 0 ] || has_line 'I10' || ! has_line '^COVERED I1 '; then
        not_ok "only §11 rows count; I01 is I1 (review 6)" "expected exit 0, no I10, COVERED I1"
    else
        ok "only §11 rows count; I01 is I1 (review 6)"
    fi
}

# finding 7: unreadable (non-UTF-8) universe -> exit 2, no traceback.
case_rv_non_utf8() {
    CASE_N=$((CASE_N + 1))
    d=$(new_fixture rvutf)
    printf '// \377\376\n' >>"$d/tests/models/mod.rs"
    run_map "$d"
    if [ "$RC" -ne 2 ] || has_line 'Traceback'; then
        not_ok "non-UTF-8 models file -> exit 2 (review 7)" "expected exit 2 without traceback"
    else
        ok "non-UTF-8 models file -> exit 2 (review 7)"
    fi
}

# --- main ------------------------------------------------------------------

printf 'TAP version 13\n'
case_all_covered
case_universe_order
case_multi_source_dedup
case_not_hardcoded
case_one_uncovered
case_uncovered_invariant
case_counts_tests
case_range_expands
case_partial_range
case_multiple_ids
case_multiple_tag_lines
case_tag_not_on_test
case_misplaced_tag_does_not_cover
case_tag_without_fn
case_errors_after_items
case_unknown 'I99' 'invariant not in table'
case_unknown 'I3' 'invariant just past the table'
case_unknown 'Gamma#1' 'unknown kind'
case_unknown 'Alpha#4' 'number out of range'
case_unknown 'BetaFlag#0' 'number zero'
case_unknown 'Alpha#3-1' 'reversed range'
case_unknown 'Alpha#2-5' 'range past the last number'
case_unknown 'alpha#1' 'wrong case'
case_unknown 'Alpha' 'missing number'
case_unknown 'Alpha#x' 'non-numeric number'
case_only_ignored
case_ignored_variants
case_mixed_ignored
case_ignore_scope
case_non_rs_ignored
case_harness_scanned
case_missing_models
case_missing_formal_model
case_empty_universe
case_missing_root
case_stdlib_only
case_real_repo
case_default_root
case_rv_tag_window_item
case_rv_tag_const_fn
case_rv_ignore_same_line
case_rv_ignore_cfg_attr
case_rv_block_comment
case_rv_transition_spaced
case_rv_transition_after_brace_string
case_rv_pub_crate_static
case_rv_unparsed_transition
case_rv_invariant_backticks
case_rv_invariant_odd_row
case_rv_rows_outside_s11
case_rv_non_utf8
printf '1..%d\n' "$CASE_N"

printf '# summary: %d passed, %d failed, %d total\n' "$PASSED" "$FAILED" "$CASE_N"
[ "$FAILED" -eq 0 ]
