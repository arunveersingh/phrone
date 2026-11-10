#!/bin/sh
# T2 — tests for scripts/guard-tests.sh (requirements R1–R8, specs/T2/).
#
# Every case builds a throwaway git repo under $TMPDIR: a base commit on
# `main`, then a branch `work` with the case's commits. guard-tests.sh is run
# from inside that repo (base defaults to main). The real repo is never touched.
#
# Usage: sh tests/ci/guard_tests_test.sh
set -u

REPO_ROOT=$(cd "$(dirname "$0")/../.." && pwd)
GUARD="$REPO_ROOT/scripts/guard-tests.sh"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/guard_tests_test.XXXXXX")
trap 'rm -rf "$WORK"' EXIT INT TERM

# Never read the user's global/system git config (sandbox, reproducibility).
GIT_CONFIG_GLOBAL=/dev/null
GIT_CONFIG_NOSYSTEM=1
export GIT_CONFIG_GLOBAL GIT_CONFIG_NOSYSTEM
unset GUARD_BASE 2>/dev/null || true

TRAILER="Test-change-approved-by: owner"
SUMMARY_RE='^guard: [0-9]+ commits checked, [0-9]+ violations$'

PASSED=0
FAILED=0
CASE_N=0
OUT=/dev/null
RC=0

# --- helpers ---------------------------------------------------------------

# new_repo NAME -> prints path of a fresh repo on branch `work` (base = main)
new_repo() {
    r="$WORK/$1/repo"
    mkdir -p "$r"
    (
        cd "$r" || exit 1
        git init -q -b main
        git config user.name "Guard Test"
        git config user.email "guard-test@example.invalid"
        git config commit.gpgsign false
        mkdir -p tests/scenarios tests/fixtures evals/golden src
        printf 'scenario: s1\ngiven a thing\nthen it holds\n' >tests/scenarios/s1.scenario
        cat >tests/unit.rs <<'EOF'
#[test]
fn adds() {
    let x = 1 + 1;
    assert!(x == 2);
}
EOF
        printf 'fixture line one\nfixture line two\nfixture line three\n' >tests/fixtures/data.txt
        printf '{"case": "g1", "expected": 1}\n' >evals/golden/g1.json
        printf '[thresholds]\nrecall = 0.9\n' >evals/thresholds.toml
        printf 'pub fn f() -> i32 {\n    1\n}\n' >src/lib.rs
        git add -A
        git commit -q -m "base"
        git checkout -q -b work
    ) >/dev/null 2>&1 || { printf 'repo setup failed\n' >&2; }
    printf '%s\n' "$r"
}

# run_guard DIR [args...] ; sets OUT (file) and RC
run_guard() {
    dir=$1
    shift
    OUT="$dir/../guard-output.txt"
    if [ ! -f "$GUARD" ]; then
        printf 'scripts/guard-tests.sh does not exist\n' >"$OUT"
        RC=127
        return
    fi
    (cd "$dir" && sh "$GUARD" "$@") >"$OUT" 2>&1
    RC=$?
}

# in_repo DIR CMD... — run a command inside the repo, quietly
in_repo() {
    dir=$1
    shift
    (cd "$dir" && "$@") >/dev/null 2>&1
}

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

# escape a path for use inside an ERE
re_escape() {
    printf '%s' "$1" | sed 's/[].[\*^$()+?{}|/]/\\&/g'
}

# expect_violation NAME RULE PATH — non-zero exit, a VIOLATION line for the
# rule and path, and the summary line.
expect_violation() {
    name=$1
    rule=$2
    p=$(re_escape "$3")
    if [ "$RC" -eq 0 ]; then
        not_ok "$name" "expected non-zero exit"
    elif ! has_line "^VIOLATION [0-9a-f]+ $rule $p\$"; then
        not_ok "$name" "expected line matching: VIOLATION <sha> $rule $3"
    elif ! has_line "$SUMMARY_RE"; then
        not_ok "$name" "missing summary line 'guard: N commits checked, M violations'"
    else
        ok "$name"
    fi
}

# expect_pass NAME — exit 0, no VIOLATION line, summary with 0 violations.
expect_pass() {
    name=$1
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "expected exit 0"
    elif has_line '^VIOLATION '; then
        not_ok "$name" "unexpected VIOLATION line"
    elif ! has_line '^guard: [0-9]+ commits checked, 0 violations$'; then
        not_ok "$name" "missing summary line with 0 violations"
    else
        ok "$name"
    fi
}

# commit DIR SUBJECT [PARAGRAPH...] — stage everything and commit; each
# argument becomes one message paragraph (-m), so a last-paragraph
# "Key: value" is a real git trailer.
commit() {
    dir=$1
    shift
    n=$#
    for a in "$@"; do
        set -- "$@" -m "$a"
    done
    shift "$n"
    (cd "$dir" && git add -A && git commit -q "$@") >/dev/null 2>&1 \
        || printf 'commit failed in %s\n' "$dir" >&2
}

# --- cases: R1 protected paths ---------------------------------------------

case_r1_add() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r1add)
    printf 'scenario: s2\n' >"$d/tests/scenarios/s2.scenario"
    commit "$d" "add scenario"
    run_guard "$d"
    expect_violation "add protected scenario without trailer -> fail (R1)" R1 tests/scenarios/s2.scenario
}

case_r1_modify() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r1mod)
    printf 'and another clause\n' >>"$d/tests/scenarios/s1.scenario"
    commit "$d" "edit scenario"
    run_guard "$d"
    expect_violation "modify protected scenario without trailer -> fail (R1)" R1 tests/scenarios/s1.scenario
}

case_r1_delete() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r1del)
    in_repo "$d" git rm -q tests/scenarios/s1.scenario
    commit "$d" "drop scenario"
    run_guard "$d"
    expect_violation "delete protected scenario without trailer -> fail (R1)" R1 tests/scenarios/s1.scenario
}

case_r1_rename() {
    CASE_N=$((CASE_N + 1))
    name="rename protected scenario without trailer -> fail (R1)"
    d=$(new_repo r1ren)
    in_repo "$d" git mv tests/scenarios/s1.scenario tests/scenarios/s1-renamed.scenario
    commit "$d" "rename scenario"
    run_guard "$d"
    if [ "$RC" -eq 0 ]; then
        not_ok "$name" "expected non-zero exit"
    elif ! has_line '^VIOLATION [0-9a-f]+ R1 tests/scenarios/s1(-renamed)?\.scenario$'; then
        not_ok "$name" "expected VIOLATION R1 for the old or new scenario path"
    elif ! has_line "$SUMMARY_RE"; then
        not_ok "$name" "missing summary line"
    else
        ok "$name"
    fi
}

case_r1_thresholds() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r1thr)
    printf '[thresholds]\nrecall = 0.5\n' >"$d/evals/thresholds.toml"
    commit "$d" "loosen thresholds"
    run_guard "$d"
    expect_violation "modify evals/thresholds.toml without trailer -> fail (R1)" R1 evals/thresholds.toml
}

case_r1_golden() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r1gold)
    printf '{"case": "g1", "expected": 2}\n' >"$d/evals/golden/g1.json"
    commit "$d" "change golden"
    run_guard "$d"
    expect_violation "modify evals/golden file without trailer -> fail (R1)" R1 evals/golden/g1.json
}

# --- cases: R5 trailer -----------------------------------------------------

case_r5_trailer() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r5ok)
    printf 'and another clause\n' >>"$d/tests/scenarios/s1.scenario"
    printf '[thresholds]\nrecall = 0.95\n' >"$d/evals/thresholds.toml"
    in_repo "$d" git rm -q tests/fixtures/data.txt
    commit "$d" "owner-approved change" "$TRAILER"
    run_guard "$d"
    expect_pass "protected change with owner trailer -> pass (R5)"
}

case_r5_body_only() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r5body)
    printf 'and another clause\n' >>"$d/tests/scenarios/s1.scenario"
    commit "$d" "edit scenario" "Some context.
$TRAILER
more words in the same paragraph." "Final paragraph that is not a trailer."
    run_guard "$d"
    expect_violation "trailer text only in body (not a trailer) -> fail (R5)" R1 tests/scenarios/s1.scenario
}

case_r5_wrong_value() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r5claude)
    printf 'and another clause\n' >>"$d/tests/scenarios/s1.scenario"
    commit "$d" "edit scenario" "Test-change-approved-by: claude"
    run_guard "$d"
    expect_violation "trailer value 'claude' -> fail (R5)" R1 tests/scenarios/s1.scenario
}

case_r5_per_commit() {
    CASE_N=$((CASE_N + 1))
    name="trailer on one commit does not approve another (R5, R8)"
    d=$(new_repo r5per)
    printf 'approved clause\n' >>"$d/tests/scenarios/s1.scenario"
    commit "$d" "approved edit" "$TRAILER"
    printf 'sneaky clause\n' >>"$d/tests/scenarios/s1.scenario"
    commit "$d" "unapproved edit"
    bad=$(cd "$d" && git rev-parse HEAD)
    good=$(cd "$d" && git rev-parse HEAD~1)
    run_guard "$d"
    if [ "$RC" -eq 0 ]; then
        not_ok "$name" "expected non-zero exit"
        return
    fi
    lines=$(grep -E '^VIOLATION [0-9a-f]+ R1 tests/scenarios/s1\.scenario$' "$OUT")
    if [ -z "$lines" ]; then
        not_ok "$name" "expected VIOLATION R1 tests/scenarios/s1.scenario"
        return
    fi
    for sha in $(printf '%s\n' "$lines" | awk '{print $2}'); do
        case "$good" in
            "$sha"*) not_ok "$name" "approved commit $sha was flagged"; return ;;
        esac
        case "$bad" in
            "$sha"*) : ;;
            *) not_ok "$name" "VIOLATION sha $sha is not the unapproved commit"; return ;;
        esac
    done
    if ! has_line '^guard: 2 commits checked, 1 violations$'; then
        not_ok "$name" "expected summary 'guard: 2 commits checked, 1 violations'"
        return
    fi
    ok "$name"
}

# --- cases: R2 deletion under tests/ ---------------------------------------

case_r2_delete() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r2del)
    in_repo "$d" git rm -q tests/fixtures/data.txt
    commit "$d" "remove fixture"
    run_guard "$d"
    expect_violation "delete a file under tests/ -> fail (R2)" R2 tests/fixtures/data.txt
}

case_r2_rename_out() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r2ren)
    mkdir -p "$d/docs"
    in_repo "$d" git mv tests/fixtures/data.txt docs/data.txt
    commit "$d" "move fixture out of tests"
    run_guard "$d"
    expect_violation "rename a file out of tests/ -> fail (R2)" R2 tests/fixtures/data.txt
}

# --- cases: R3 weakening ---------------------------------------------------

case_r3_remove_assert() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r3)
    grep -v 'assert!' "$d/tests/unit.rs" >"$d/tests/unit.rs.new" && mv "$d/tests/unit.rs.new" "$d/tests/unit.rs"
    commit "$d" "drop assertion"
    run_guard "$d"
    expect_violation "remove an assert! line under tests/ -> fail (R3)" R3 tests/unit.rs
}

case_r3_remove_test_marker() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r3marker)
    grep -v '#\[test\]' "$d/tests/unit.rs" >"$d/tests/unit.rs.new" && mv "$d/tests/unit.rs.new" "$d/tests/unit.rs"
    commit "$d" "drop test marker"
    run_guard "$d"
    expect_violation "remove a #[test] line under tests/ -> fail (R3)" R3 tests/unit.rs
}

# --- cases: R6 allowed changes ---------------------------------------------

case_r6_new_file() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r6new)
    cat >"$d/tests/new_test.rs" <<'EOF'
#[test]
fn new_case() {
    assert_eq!(2 * 2, 4);
}
EOF
    commit "$d" "add test file"
    run_guard "$d"
    expect_pass "add a new test file under tests/ -> pass (R6)"
}

case_r6_add_lines() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r6lines)
    cat >>"$d/tests/unit.rs" <<'EOF'

#[test]
fn more() {
    assert!(true);
}
EOF
    commit "$d" "add lines to tests"
    run_guard "$d"
    expect_pass "add lines to an existing test file -> pass (R6)"
}

case_r6_non_test() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r6src)
    printf 'pub fn f() -> i32 {\n    2\n}\n' >"$d/src/lib.rs"
    commit "$d" "change source"
    printf 'pub fn g() {}\n' >>"$d/src/lib.rs"
    commit "$d" "more source"
    run_guard "$d"
    if [ "$RC" -eq 0 ] && ! has_line '^guard: 2 commits checked, 0 violations$'; then
        not_ok "change outside tests/ and evals/ -> pass (R6)" "expected summary 'guard: 2 commits checked, 0 violations'"
        return
    fi
    expect_pass "change outside tests/ and evals/ -> pass (R6)"
}

# --- cases: R4 ignore ------------------------------------------------------

case_r4_ignore() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r4bad)
    sed 's/^#\[test\]$/#[test]\
#[ignore]/' "$d/tests/unit.rs" >"$d/tests/unit.rs.new" && mv "$d/tests/unit.rs.new" "$d/tests/unit.rs"
    commit "$d" "ignore test"
    run_guard "$d"
    expect_violation "add #[ignore] without pending( -> fail (R4)" R4 tests/unit.rs
}

case_r4_pending() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r4ok)
    sed 's/^#\[test\]$/#[test]\
#[ignore = "pending(flaky on CI)"]/' "$d/tests/unit.rs" >"$d/tests/unit.rs.new" && mv "$d/tests/unit.rs.new" "$d/tests/unit.rs"
    commit "$d" "park test as pending"
    run_guard "$d"
    expect_pass "add #[ignore = \"pending(flaky on CI)\"] -> pass (R4)"
}

# Review regression (T2 round 2): R4 is about Rust attributes only; a shell
# harness file under tests/ that mentions #[ignore] in a fixture is not a test.
case_r4_non_rust() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r4sh)
    mkdir -p "$d/tests/ci"
    printf '#!/bin/sh\n#[ignore]\n' >"$d/tests/ci/fixture_test.sh"
    commit "$d" "shell harness mentions ignore"
    run_guard "$d"
    expect_pass "#[ignore] in a non-.rs file under tests/ -> pass (R4 is Rust-only)"
}

# --- review regressions (T2 independent review, findings 1-7) --------------

# F1: rename inside tests/ while removing asserts.
case_rv_rename_within_tests() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo rvren)
    in_repo "$d" git mv tests/unit.rs tests/unit2.rs
    sed '/assert!/d; /#\[test\]/d' "$d/tests/unit2.rs" >"$d/x" && mv "$d/x" "$d/tests/unit2.rs"
    commit "$d" "rename and weaken"
    run_guard "$d"
    expect_violation "rename within tests/ + removed asserts -> fail (review F1)" R2 tests/unit.rs
}

# F2: non-ASCII path under tests/scenarios (git quotes it by default).
case_rv_unicode_scenario() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo rvuni1)
    printf 'x\n' >"$d/tests/scenarios/é.scenario"
    commit "$d" "unicode scenario"
    run_guard "$d"
    expect_violation "non-ASCII protected path -> fail (review F2, R1)" R1 "tests/scenarios/é.scenario"
}

# F2: non-ASCII Rust test file: remove assert and add #[ignore].
case_rv_unicode_rs() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo rvuni2)
    cp "$d/tests/unit.rs" "$d/tests/é.rs"
    commit "$d" "add unicode test file"
    sed '/assert!/d' "$d/tests/é.rs" >"$d/x" && mv "$d/x" "$d/tests/é.rs"
    printf '#[ignore]\n' >>"$d/tests/é.rs"
    commit "$d" "weaken unicode test"
    run_guard "$d"
    expect_violation "non-ASCII .rs: removed assert -> fail (review F2, R3)" R3 "tests/é.rs"
    if ! has_line '^VIOLATION [0-9a-f]+ R4 tests/é\.rs$'; then
        PASSED=$((PASSED - 1)); FAILED=$((FAILED + 1)); printf '#   (also expected R4 tests/é.rs)\n'
    fi
}

# F3: evil merge: protected change made inside a merge commit.
case_rv_evil_merge() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo rvmerge)
    in_repo "$d" git checkout -q -b side main
    printf 'side\n' >"$d/src/a"
    commit "$d" "side change"
    in_repo "$d" git checkout -q work
    printf 'work\n' >"$d/src/b"
    commit "$d" "work change"
    in_repo "$d" git merge -q --no-ff --no-commit side
    printf 'sneaky\n' >>"$d/tests/scenarios/s1.scenario"
    in_repo "$d" git add -A
    in_repo "$d" git commit -q -m "merge side"
    run_guard "$d"
    expect_violation "change inside a merge commit -> fail (review F3, R1)" R1 tests/scenarios/s1.scenario
}

# F4: uncommitted protected change is checked too.
case_rv_worktree() {
    CASE_N=$((CASE_N + 1))
    name="uncommitted protected change -> fail (review F4)"
    d=$(new_repo rvwt)
    printf 'dirty\n' >>"$d/tests/scenarios/s1.scenario"
    run_guard "$d"
    if [ "$RC" -eq 0 ] || ! has_line '^VIOLATION worktree R1 tests/scenarios/s1\.scenario$'; then
        not_ok "$name" "expected VIOLATION worktree R1 tests/scenarios/s1.scenario"
    else
        ok "$name"
    fi
}

# F5: #[ignore] in a Rust test whose path has a space.
case_rv_space_rs() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo rvspace)
    cp "$d/tests/unit.rs" "$d/tests/sp ace.rs"
    commit "$d" "add spaced test"
    printf '#[ignore]\n' >>"$d/tests/sp ace.rs"
    commit "$d" "ignore spaced test"
    run_guard "$d"
    expect_violation "#[ignore] in path with space -> fail (review F5, R4)" R4 "tests/sp ace.rs"
}

# F6: folded trailer value "claude owner" is not approval.
case_rv_folded_trailer() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo rvfold)
    printf 'edit\n' >>"$d/tests/scenarios/s1.scenario"
    in_repo "$d" git add -A
    (cd "$d" && printf 'edit scenario\n\nTest-change-approved-by: claude\n  owner\n' | git commit -q -F -) >/dev/null 2>&1
    run_guard "$d"
    expect_violation "folded trailer 'claude owner' -> fail (review F6)" R1 tests/scenarios/s1.scenario
}

# F7: a removed line that itself starts with "-- " and holds an assertion.
case_rv_dashdash_line() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo rvdash)
    printf -- '-- assert x\n' >"$d/tests/a.lua"
    commit "$d" "add lua test"
    printf 'other\n' >"$d/tests/a.lua"
    commit "$d" "drop lua assert"
    run_guard "$d"
    expect_violation "removed line starting with '-- ' -> fail (review F7, R3)" R3 tests/a.lua
}

# --- second review regressions (G1-G5) --------------------------------------

# G1: .gitattributes marking *.rs as binary must not hide removed asserts.
case_rv2_gitattributes() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo rv2attr)
    printf '*.rs -diff\n' >"$d/tests/.gitattributes"
    commit "$d" "attributes"
    sed '/assert!/d' "$d/tests/unit.rs" >"$d/x" && mv "$d/x" "$d/tests/unit.rs"
    commit "$d" "weaken"
    run_guard "$d"
    expect_violation ".gitattributes -diff cannot hide removed assert (review2 G1, R3)" R3 tests/unit.rs
}

# G2: a protected directory replaced by / created as a symlink.
case_rv2_symlink_dir() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo rv2link)
    in_repo "$d" git rm -q -r evals/golden
    mkdir -p "$d/g"
    printf 'x\n' >"$d/g/x"
    ln -s ../g "$d/evals/golden"
    commit "$d" "golden via symlink"
    run_guard "$d"
    expect_violation "protected dir as symlink -> fail (review2 G2, R1)" R1 evals/golden
}

# G3: local color config must not hide hunks.
case_rv2_color() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo rv2color)
    in_repo "$d" git config color.ui always
    in_repo "$d" git config color.diff always
    sed '/assert!/d' "$d/tests/unit.rs" >"$d/x" && mv "$d/x" "$d/tests/unit.rs"
    commit "$d" "weaken"
    run_guard "$d"
    expect_violation "color.diff=always cannot hide removed assert (review2 G3, R3)" R3 tests/unit.rs
}

# G4: different-case path into a protected directory.
case_rv2_case() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo rv2case)
    blob=$(cd "$d" && printf 'x\n' | git hash-object -w --stdin)
    in_repo "$d" git update-index --add --cacheinfo "100644,$blob,Tests/Scenarios/new.scenario"
    in_repo "$d" git commit -q -m "case trick"
    run_guard "$d"
    expect_violation "different-case protected path -> fail (review2 G4, R1)" R1 Tests/Scenarios/new.scenario
}

# G5: skip-worktree hides an edited protected file from git diff.
case_rv2_skip_worktree() {
    CASE_N=$((CASE_N + 1))
    name="skip-worktree on a protected file -> fail (review2 G5)"
    d=$(new_repo rv2skip)
    in_repo "$d" git update-index --skip-worktree tests/scenarios/s1.scenario
    printf 'edited\n' >>"$d/tests/scenarios/s1.scenario"
    run_guard "$d"
    if [ "$RC" -eq 0 ] || ! has_line '^VIOLATION worktree R1 tests/scenarios/s1\.scenario$'; then
        not_ok "$name" "expected VIOLATION worktree R1 tests/scenarios/s1.scenario"
    else
        ok "$name"
    fi
}

# --- cases: R7 base / environment ------------------------------------------

case_r7_bad_base() {
    CASE_N=$((CASE_N + 1))
    name="--base nosuchref -> non-zero exit (R7)"
    d=$(new_repo r7base)
    printf 'pub fn g() {}\n' >>"$d/src/lib.rs"
    commit "$d" "harmless"
    run_guard "$d" --base nosuchref
    if [ "$RC" -eq 0 ]; then
        not_ok "$name" "expected non-zero exit for unresolvable base"
    else
        ok "$name"
    fi
}

case_r7_bad_guard_base_env() {
    CASE_N=$((CASE_N + 1))
    name="GUARD_BASE=nosuchref -> non-zero exit (R7)"
    d=$(new_repo r7env)
    printf 'pub fn g() {}\n' >>"$d/src/lib.rs"
    commit "$d" "harmless"
    OUT="$d/../guard-output.txt"
    if [ ! -f "$GUARD" ]; then
        printf 'scripts/guard-tests.sh does not exist\n' >"$OUT"
        RC=127
    else
        (cd "$d" && GUARD_BASE=nosuchref sh "$GUARD") >"$OUT" 2>&1
        RC=$?
    fi
    if [ "$RC" -eq 0 ]; then
        not_ok "$name" "expected non-zero exit for unresolvable GUARD_BASE"
    else
        ok "$name"
    fi
}

case_r7_ci_not_git() {
    CASE_N=$((CASE_N + 1))
    name="ci.sh --gate guard outside a git repo prints SKIP guard (R7)"
    dest="$WORK/nogit/repo"
    mkdir -p "$dest"
    rsync -a --exclude '/target/' --exclude '/.git/' --exclude '/.git' \
        "$REPO_ROOT/" "$dest/"
    OUT="$WORK/nogit/ci-output.txt"
    # GIT_CEILING_DIRECTORIES stops git from finding a parent repo above $WORK.
    (cd "$dest" && GIT_CEILING_DIRECTORIES="$WORK" PHRONE_CI_NESTED=1 sh scripts/ci.sh --gate guard) >"$OUT" 2>&1
    RC=$?
    if ! has_line '^SKIP guard \(not a git repository\)$'; then
        not_ok "$name" "expected line: SKIP guard (not a git repository)"
    else
        ok "$name"
    fi
}

# --- cases: R8 output format -----------------------------------------------

case_r8_format() {
    CASE_N=$((CASE_N + 1))
    name="violation line names short sha, rule, path; summary counts (R8)"
    d=$(new_repo r8)
    printf 'pub fn g() {}\n' >>"$d/src/lib.rs"
    commit "$d" "harmless"
    printf '[thresholds]\nrecall = 0.1\n' >"$d/evals/thresholds.toml"
    commit "$d" "loosen"
    full=$(cd "$d" && git rev-parse HEAD)
    run_guard "$d"
    if [ "$RC" -eq 0 ]; then
        not_ok "$name" "expected non-zero exit"
        return
    fi
    line=$(grep -E '^VIOLATION [0-9a-f]+ R1 evals/thresholds\.toml$' "$OUT" | head -n 1)
    if [ -z "$line" ]; then
        not_ok "$name" "expected VIOLATION <sha> R1 evals/thresholds.toml"
        return
    fi
    sha=$(printf '%s\n' "$line" | awk '{print $2}')
    if [ "${#sha}" -lt 7 ] || [ "${#sha}" -ge 40 ]; then
        not_ok "$name" "sha '$sha' is not a short sha"
        return
    fi
    case "$full" in
        "$sha"*) : ;;
        *) not_ok "$name" "sha $sha does not identify the offending commit"; return ;;
    esac
    if grep -E '^VIOLATION ' "$OUT" | grep -Evq '^VIOLATION [0-9a-f]+ R[1-4] [^ ]+$'; then
        not_ok "$name" "a VIOLATION line does not match 'VIOLATION <sha> R<n> <path>'"
        return
    fi
    if ! has_line '^guard: 2 commits checked, 1 violations$'; then
        not_ok "$name" "expected summary 'guard: 2 commits checked, 1 violations'"
        return
    fi
    if [ "$(tail -n 1 "$OUT")" != "guard: 2 commits checked, 1 violations" ]; then
        not_ok "$name" "summary line must come last"
        return
    fi
    ok "$name"
}

case_r8_empty_range() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo r8empty)
    run_guard "$d"
    if [ "$RC" -eq 0 ] && ! has_line '^guard: 0 commits checked, 0 violations$'; then
        not_ok "empty range -> 0 commits checked, pass (R8)" "expected 'guard: 0 commits checked, 0 violations'"
        return
    fi
    expect_pass "empty range -> 0 commits checked, pass (R8)"
}

# --- cases: T8b R1 extension (bench/, harness/src/bench.rs, guard scripts) --

# put_file DIR PATH — create PATH (and its parents) inside the repo.
put_file() {
    mkdir -p "$(dirname "$1/$2")"
    printf 'content of %s\n' "$2" >"$1/$2"
}

# t8b_add_no_trailer NAME TAG PATH — add PATH without trailer -> R1 violation.
t8b_add_no_trailer() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo "$2")
    put_file "$d" "$3"
    commit "$d" "add $3"
    run_guard "$d"
    expect_violation "$1" R1 "$3"
}

# t8b_add_trailer NAME TAG PATH — add PATH with the owner trailer -> pass.
t8b_add_trailer() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo "$2")
    put_file "$d" "$3"
    commit "$d" "add $3" "$TRAILER"
    run_guard "$d"
    expect_pass "$1"
}

# t8b_unprotected NAME TAG PATH — add PATH without trailer -> pass (control).
t8b_unprotected() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo "$2")
    put_file "$d" "$3"
    commit "$d" "add $3"
    run_guard "$d"
    expect_pass "$1"
}

case_t8b_bench_file() {
    t8b_add_no_trailer "add bench/budgets.rs without trailer -> fail (T8b R1)" t8bbench bench/budgets.rs
}
case_t8b_bench_file_ok() {
    t8b_add_trailer "add bench/budgets.rs with owner trailer -> pass (T8b R1, R3)" t8bbenchok bench/budgets.rs
}
case_t8b_bench_nested() {
    t8b_add_no_trailer "add bench/sub/x.txt without trailer -> fail (T8b R1)" t8bbenchsub bench/sub/x.txt
}
case_t8b_bench_bare() {
    t8b_add_no_trailer "add bare file 'bench' without trailer -> fail (T8b R1)" t8bbare bench
}
case_t8b_bench_bare_ok() {
    t8b_add_trailer "add bare file 'bench' with owner trailer -> pass (T8b R1, R3)" t8bbareok bench
}
case_t8b_harness_bench() {
    t8b_add_no_trailer "add harness/src/bench.rs without trailer -> fail (T8b R1)" t8bharn harness/src/bench.rs
}
case_t8b_harness_bench_ok() {
    t8b_add_trailer "add harness/src/bench.rs with owner trailer -> pass (T8b R1, R3)" t8bharnok harness/src/bench.rs
}
case_t8b_guard_tests() {
    t8b_add_no_trailer "add scripts/guard-tests.sh without trailer -> fail (T8b R1)" t8bgt scripts/guard-tests.sh
}
case_t8b_guard_tests_ok() {
    t8b_add_trailer "add scripts/guard-tests.sh with owner trailer -> pass (T8b R1, R3)" t8bgtok scripts/guard-tests.sh
}
case_t8b_guard_protected() {
    t8b_add_no_trailer "add scripts/guard-protected.sh without trailer -> fail (T8b R1)" t8bgp scripts/guard-protected.sh
}
case_t8b_guard_protected_ok() {
    t8b_add_trailer "add scripts/guard-protected.sh with owner trailer -> pass (T8b R1, R3)" t8bgpok scripts/guard-protected.sh
}

# Modify / delete / rename: the file first arrives in an owner-approved
# commit, then a second commit without the trailer changes it.
case_t8b_modify_guard_tests() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo t8bgtmod)
    put_file "$d" scripts/guard-tests.sh
    commit "$d" "add guard" "$TRAILER"
    printf 'exit 0\n' >>"$d/scripts/guard-tests.sh"
    commit "$d" "weaken guard"
    run_guard "$d"
    expect_violation "modify scripts/guard-tests.sh without trailer -> fail (T8b R1)" R1 scripts/guard-tests.sh
}

case_t8b_modify_guard_protected() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo t8bgpmod)
    put_file "$d" scripts/guard-protected.sh
    commit "$d" "add hook" "$TRAILER"
    printf 'exit 0\n' >>"$d/scripts/guard-protected.sh"
    commit "$d" "weaken hook"
    run_guard "$d"
    expect_violation "modify scripts/guard-protected.sh without trailer -> fail (T8b R1)" R1 scripts/guard-protected.sh
}

case_t8b_delete_bench() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo t8bbenchdel)
    put_file "$d" bench/budgets.rs
    commit "$d" "add budgets" "$TRAILER"
    in_repo "$d" git rm -q bench/budgets.rs
    commit "$d" "drop budgets"
    run_guard "$d"
    expect_violation "delete bench/budgets.rs without trailer -> fail (T8b R1)" R1 bench/budgets.rs
}

case_t8b_rename_harness_bench() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo t8bharnren)
    put_file "$d" harness/src/bench.rs
    commit "$d" "add bench harness" "$TRAILER"
    in_repo "$d" git mv harness/src/bench.rs harness/src/bench_old.rs
    commit "$d" "move bench harness away"
    run_guard "$d"
    expect_violation "rename harness/src/bench.rs away without trailer -> fail (T8b R1)" R1 harness/src/bench.rs
}

# Case-insensitive (T2 R10): written straight into the index so a
# case-folding filesystem cannot interfere.
case_t8b_case_bench() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo t8bcasebench)
    blob=$(cd "$d" && printf 'x\n' | git hash-object -w --stdin)
    in_repo "$d" git update-index --add --cacheinfo "100644,$blob,BENCH/x.rs"
    in_repo "$d" git commit -q -m "case trick bench"
    run_guard "$d"
    expect_violation "different-case BENCH/x.rs without trailer -> fail (T8b R1)" R1 BENCH/x.rs
}

case_t8b_case_harness() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo t8bcaseharn)
    blob=$(cd "$d" && printf 'x\n' | git hash-object -w --stdin)
    in_repo "$d" git update-index --add --cacheinfo "100644,$blob,Harness/src/Bench.rs"
    in_repo "$d" git commit -q -m "case trick harness"
    run_guard "$d"
    expect_violation "different-case Harness/src/Bench.rs without trailer -> fail (T8b R1)" R1 Harness/src/Bench.rs
}

case_t8b_ctrl_bak() {
    t8b_unprotected "harness/src/bench.rs.bak without trailer -> pass (T8b control)" t8bbak harness/src/bench.rs.bak
}
case_t8b_ctrl_benchmarks() {
    t8b_unprotected "benchmarks/x without trailer -> pass (T8b control)" t8bbenchmarks benchmarks/x
}
case_t8b_ctrl_other_script() {
    t8b_unprotected "scripts/other.sh without trailer -> pass (T8b control)" t8bother scripts/other.sh
}

# --- cases: review F1 (the guard must not trust the branch's own copy) -----

# new_repo_with_ci NAME -> like new_repo, but main also holds the real
# scripts/guard-tests.sh and scripts/ci.sh, and `work` starts from there.
new_repo_with_ci() {
    r=$(new_repo "$1")
    (
        cd "$r" || exit 1
        git checkout -q main
        mkdir -p scripts
        cp "$REPO_ROOT/scripts/guard-tests.sh" "$REPO_ROOT/scripts/ci.sh" scripts/
        git add -A
        git commit -q -m "real guard and ci on main"
        git checkout -q -B work main
    ) >/dev/null 2>&1 || printf 'repo setup (ci) failed\n' >&2
    printf '%s\n' "$r"
}

# run_ci_guard DIR — sh scripts/ci.sh --gate guard inside DIR; sets OUT, RC.
run_ci_guard() {
    OUT="$1/../ci-output.txt"
    (cd "$1" && PHRONE_CI_NESTED=1 sh scripts/ci.sh --gate guard) >"$OUT" 2>&1
    RC=$?
}

# weaken_guard DIR — make the branch's guard-tests.sh pass everything.
weaken_guard() {
    f="$1/scripts/guard-tests.sh"
    { head -n 1 "$f"; printf 'echo "guard: 0 commits checked, 0 violations"; exit 0\n'; tail -n +2 "$f"; } >"$f.new"
    mv "$f.new" "$f"
}

case_f1_weakened_guard() {
    CASE_N=$((CASE_N + 1))
    name="ci.sh --gate guard with a weakened branch guard-tests.sh, no trailer -> fail (review F1)"
    d=$(new_repo_with_ci f1weak)
    weaken_guard "$d"
    commit "$d" "weaken guard"
    run_ci_guard "$d"
    if [ "$RC" -eq 0 ]; then
        not_ok "$name" "expected non-zero exit from ci.sh"
    elif ! has_line '^ *VIOLATION [0-9a-f]+ R1 scripts/guard-tests\.sh$'; then
        not_ok "$name" "expected line: VIOLATION <sha> R1 scripts/guard-tests.sh"
    elif ! has_line '^FAIL guard'; then
        not_ok "$name" "expected line: FAIL guard"
    else
        ok "$name"
    fi
}

case_f1_bench_line_removed() {
    CASE_N=$((CASE_N + 1))
    name="ci.sh --gate guard with the bench line removed from branch guard, no trailer -> fail (review F1)"
    d=$(new_repo_with_ci f1nobench)
    f="$d/scripts/guard-tests.sh"
    grep -v 'bench|bench/' "$f" >"$f.new" && mv "$f.new" "$f"
    put_file "$d" bench/budgets.rs
    commit "$d" "drop bench protection and add a budget"
    run_ci_guard "$d"
    if [ "$RC" -eq 0 ]; then
        not_ok "$name" "expected non-zero exit from ci.sh"
    elif ! has_line '^ *VIOLATION [0-9a-f]+ R1 scripts/guard-tests\.sh$'; then
        not_ok "$name" "expected line: VIOLATION <sha> R1 scripts/guard-tests.sh"
    elif ! has_line '^ *VIOLATION [0-9a-f]+ R1 bench/budgets\.rs$'; then
        not_ok "$name" "expected line: VIOLATION <sha> R1 bench/budgets.rs"
    else
        ok "$name"
    fi
}

case_f1_weakened_guard_trailer() {
    CASE_N=$((CASE_N + 1))
    name="ci.sh --gate guard with a changed guard-tests.sh and owner trailer -> pass (review F1 control)"
    d=$(new_repo_with_ci f1weakok)
    printf '# owner-approved comment\n' >>"$d/scripts/guard-tests.sh"
    commit "$d" "owner changes guard" "$TRAILER"
    run_ci_guard "$d"
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "expected exit 0 from ci.sh"
    elif has_line '^ *VIOLATION '; then
        not_ok "$name" "unexpected VIOLATION line"
    elif ! has_line '^PASS guard$'; then
        not_ok "$name" "expected line: PASS guard"
    else
        ok "$name"
    fi
}

case_f1_ci_modify() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo_with_ci f1ci)
    printf '# weakened\n' >>"$d/scripts/ci.sh"
    commit "$d" "edit ci"
    run_guard "$d"
    expect_violation "modify scripts/ci.sh without trailer -> fail (review F1, R1)" R1 scripts/ci.sh
}

case_f1_ci_modify_ok() {
    CASE_N=$((CASE_N + 1))
    d=$(new_repo_with_ci f1ciok)
    printf '# owner change\n' >>"$d/scripts/ci.sh"
    commit "$d" "edit ci" "$TRAILER"
    run_guard "$d"
    expect_pass "modify scripts/ci.sh with owner trailer -> pass (review F1, R1)"
}

# --- main ------------------------------------------------------------------

printf 'TAP version 13\n1..63\n'
case_r1_add
case_r1_modify
case_r1_delete
case_r1_rename
case_r1_thresholds
case_r1_golden
case_r5_trailer
case_r5_body_only
case_r5_wrong_value
case_r5_per_commit
case_r2_delete
case_r2_rename_out
case_r3_remove_assert
case_r3_remove_test_marker
case_r6_new_file
case_r6_add_lines
case_r6_non_test
case_r4_ignore
case_r4_pending
case_r4_non_rust
case_rv_rename_within_tests
case_rv_unicode_scenario
case_rv_unicode_rs
case_rv_evil_merge
case_rv_worktree
case_rv_space_rs
case_rv_folded_trailer
case_rv_dashdash_line
case_rv2_gitattributes
case_rv2_symlink_dir
case_rv2_color
case_rv2_case
case_rv2_skip_worktree
case_r7_bad_base
case_r7_bad_guard_base_env
case_r7_ci_not_git
case_r8_format
case_r8_empty_range
case_t8b_bench_file
case_t8b_bench_file_ok
case_t8b_bench_nested
case_t8b_bench_bare
case_t8b_bench_bare_ok
case_t8b_harness_bench
case_t8b_harness_bench_ok
case_t8b_guard_tests
case_t8b_guard_tests_ok
case_t8b_guard_protected
case_t8b_guard_protected_ok
case_t8b_modify_guard_tests
case_t8b_modify_guard_protected
case_t8b_delete_bench
case_t8b_rename_harness_bench
case_t8b_case_bench
case_t8b_case_harness
case_t8b_ctrl_bak
case_t8b_ctrl_benchmarks
case_t8b_ctrl_other_script
case_f1_weakened_guard
case_f1_bench_line_removed
case_f1_weakened_guard_trailer
case_f1_ci_modify
case_f1_ci_modify_ok

printf '# summary: %d passed, %d failed, %d total\n' "$PASSED" "$FAILED" "$CASE_N"
[ "$FAILED" -eq 0 ]
