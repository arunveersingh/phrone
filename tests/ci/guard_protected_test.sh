#!/bin/sh
# T8b — tests for scripts/guard-protected.sh, the PreToolUse edit hook
# (requirement R2, specs/T8b/; decision 035 §5).
#
# Every case copies the hook into a fresh temporary root (<tmproot>/scripts/),
# feeds it {"tool_input":{"file_path":...}} on stdin with an absolute path under
# that root, and checks the exit code and stderr. The approval file is only
# ever created as <tmproot>/.phrone-dev/owner-approval; the real repo's
# .phrone-dev/ is never touched.
#
# Usage: sh tests/ci/guard_protected_test.sh
set -u

REPO_ROOT=$(cd "$(dirname "$0")/../.." && pwd)
HOOK="$REPO_ROOT/scripts/guard-protected.sh"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/guard_protected_test.XXXXXX")
trap 'rm -rf "$WORK"' EXIT INT TERM

PASSED=0
FAILED=0
CASE_N=0
OUT=/dev/null
RC=0

# --- helpers ---------------------------------------------------------------

# new_root NAME [approved] -> prints the path of a fresh temporary root with
# a copy of the hook; with "approved", also the owner-approval file.
new_root() {
    r="$WORK/$1/root"
    mkdir -p "$r/scripts"
    if [ -f "$HOOK" ]; then
        cp "$HOOK" "$r/scripts/guard-protected.sh"
    fi
    if [ "${2:-}" = approved ]; then
        mkdir -p "$r/.phrone-dev"
        : >"$r/.phrone-dev/owner-approval"
    fi
    # Same logical path the hook computes with `cd .. && pwd`.
    (cd "$r" && pwd)
}

# run_hook ROOT JSON ; sets OUT (stderr+stdout file), ERR (stderr file), RC
run_hook() {
    root=$1
    OUT="$root/../hook-output.txt"
    ERR="$root/../hook-stderr.txt"
    if [ ! -f "$root/scripts/guard-protected.sh" ]; then
        printf 'scripts/guard-protected.sh does not exist\n' >"$OUT"
        : >"$ERR"
        RC=127
        return
    fi
    printf '%s' "$2" | sh "$root/scripts/guard-protected.sh" >"$OUT.stdout" 2>"$ERR"
    RC=$?
    cat "$OUT.stdout" "$ERR" >"$OUT"
}

# json_for PATH -> {"tool_input":{"file_path":PATH}}
json_for() {
    jq -cn --arg p "$1" '{tool_name: "Edit", tool_input: {file_path: $p}}'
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

# expect_blocked NAME — exit 2 and BLOCKED on stderr.
expect_blocked() {
    if [ "$RC" -ne 2 ]; then
        not_ok "$1" "expected exit 2"
    elif ! grep -q 'BLOCKED' "$ERR"; then
        not_ok "$1" "expected stderr to contain BLOCKED"
    else
        ok "$1"
    fi
}

# expect_allowed NAME — exit 0.
expect_allowed() {
    if [ "$RC" -ne 0 ]; then
        not_ok "$1" "expected exit 0"
    else
        ok "$1"
    fi
}

# protected_pair REL — two cases: blocked without approval, allowed with it.
protected_pair() {
    rel=$1
    tag=$(printf '%s' "$rel" | tr -c 'A-Za-z0-9' '_')
    CASE_N=$((CASE_N + 1))
    r=$(new_root "blk_$tag")
    run_hook "$r" "$(json_for "$r/$rel")"
    expect_blocked "$rel without approval -> exit 2, BLOCKED (R2)"
    CASE_N=$((CASE_N + 1))
    r=$(new_root "apr_$tag" approved)
    run_hook "$r" "$(json_for "$r/$rel")"
    expect_allowed "$rel with owner-approval file -> exit 0 (R2)"
}

# unprotected REL — allowed without approval.
unprotected() {
    rel=$1
    tag=$(printf '%s' "$rel" | tr -c 'A-Za-z0-9' '_')
    CASE_N=$((CASE_N + 1))
    r=$(new_root "unp_$tag")
    run_hook "$r" "$(json_for "$r/$rel")"
    expect_allowed "$rel (not protected) without approval -> exit 0 (R2)"
}

# --- cases -----------------------------------------------------------------

case_jq_available() {
    CASE_N=$((CASE_N + 1))
    OUT=/dev/null
    RC=0
    if command -v jq >/dev/null 2>&1; then
        ok "jq is available (the hook needs it)"
    else
        RC=127
        not_ok "jq is available (the hook needs it)" "jq not found on PATH; without it the hook lets every path through"
    fi
}

case_empty_path() {
    CASE_N=$((CASE_N + 1))
    r=$(new_root empty)
    run_hook "$r" '{"tool_name":"Edit","tool_input":{"file_path":""}}'
    expect_allowed "empty file_path -> exit 0 (R2)"
}

case_missing_path() {
    CASE_N=$((CASE_N + 1))
    r=$(new_root missing)
    run_hook "$r" '{"tool_name":"Edit","tool_input":{}}'
    expect_allowed "missing file_path -> exit 0 (R2)"
}

case_missing_tool_input() {
    CASE_N=$((CASE_N + 1))
    r=$(new_root notool)
    run_hook "$r" '{"tool_name":"Edit"}'
    expect_allowed "missing tool_input -> exit 0 (R2)"
}

# The approval file of one root must not unlock another root.
case_other_root_approval() {
    CASE_N=$((CASE_N + 1))
    new_root otherA approved >/dev/null
    r=$(new_root otherB)
    run_hook "$r" "$(json_for "$r/bench/budgets.rs")"
    expect_blocked "approval file in another root does not unlock bench/budgets.rs (R2)"
}

# --- cases: review F2 (path spellings) and F3 (bare paths) ---------------

# run_hook_in ROOT JSON — like run_hook, but with ROOT as the working
# directory (the hook runs from the project root; relative paths need it).
run_hook_in() {
    root=$1
    OUT="$root/../hook-output.txt"
    ERR="$root/../hook-stderr.txt"
    if [ ! -f "$root/scripts/guard-protected.sh" ]; then
        printf 'scripts/guard-protected.sh does not exist\n' >"$OUT"
        : >"$ERR"
        RC=127
        return
    fi
    (cd "$root" && printf '%s' "$2" | sh scripts/guard-protected.sh) >"$OUT.stdout" 2>"$ERR"
    RC=$?
    cat "$OUT.stdout" "$ERR" >"$OUT"
}

# spelling_root TAG [approved] -> fresh root with the directories the
# spellings below walk through (x/, harness/src/, bench/, src/).
spelling_root() {
    sr=$(new_root "$@")
    mkdir -p "$sr/x" "$sr/harness/src" "$sr/bench" "$sr/src" "$sr/benchmarks"
    printf '%s\n' "$sr"
}

# blocked_abs TAG SUFFIX — "<root>SUFFIX" without approval -> exit 2.
blocked_abs() {
    CASE_N=$((CASE_N + 1))
    r=$(spelling_root "$1")
    run_hook "$r" "$(json_for "$r$2")"
    expect_blocked "<root>$2 without approval -> exit 2, BLOCKED (review F2/F3)"
}

# allowed_abs TAG SUFFIX — "<root>SUFFIX" without approval -> exit 0 (control).
allowed_abs() {
    CASE_N=$((CASE_N + 1))
    r=$(spelling_root "$1")
    run_hook "$r" "$(json_for "$r$2")"
    expect_allowed "<root>$2 (not protected) without approval -> exit 0 (review F2 control)"
}

case_f2_relative() {
    CASE_N=$((CASE_N + 1))
    r=$(spelling_root f2rel)
    run_hook_in "$r" "$(json_for ./bench/a.rs)"
    expect_blocked "relative ./bench/a.rs without approval -> exit 2, BLOCKED (review F2)"
}

case_f2_relative_approved() {
    CASE_N=$((CASE_N + 1))
    r=$(spelling_root f2relok approved)
    run_hook_in "$r" "$(json_for ./bench/a.rs)"
    expect_allowed "relative ./bench/a.rs with owner-approval file -> exit 0 (review F2)"
}

case_f2_symlink() {
    CASE_N=$((CASE_N + 1))
    r=$(spelling_root f2link)
    link="$WORK/f2link/link-to-root"
    ln -s "$r" "$link"
    run_hook "$r" "$(json_for "$link/bench/a.rs")"
    expect_blocked "<symlink-to-root>/bench/a.rs without approval -> exit 2, BLOCKED (review F2)"
}

# git_root_with_worktree NAME -> a git repo at $WORK/NAME/root with one commit
# holding the hook, and a worktree at <root>/.worktrees/w (its own hook copy).
git_root_with_worktree() {
    gr="$WORK/$1/root"
    mkdir -p "$gr/scripts"
    cp "$HOOK" "$gr/scripts/guard-protected.sh"
    printf '.worktrees/\n' >"$gr/.gitignore"
    (
        cd "$gr" && git init -q && git add . &&
            git -c user.name=t -c user.email=t@t commit -q -m init &&
            git worktree add -q .worktrees/w 2>/dev/null
    ) >/dev/null 2>&1
    (cd "$gr" && pwd)
}

# run_wt_hook ROOT JSON — run the worktree's own copy of the hook.
run_wt_hook() {
    root=$1
    OUT="$root/../hook-output.txt"
    ERR="$root/../hook-stderr.txt"
    printf '%s' "$2" | sh "$root/.worktrees/w/scripts/guard-protected.sh" >"$OUT.stdout" 2>"$ERR"
    RC=$?
    cat "$OUT.stdout" "$ERR" >"$OUT"
}

case_worktree_hook_uses_main_root() {
    CASE_N=$((CASE_N + 1))
    r=$(git_root_with_worktree wtroot)
    run_wt_hook "$r" "$(json_for "$r/tests/scenarios/a.scenario")"
    expect_blocked "worktree hook copy, main-tree tests/scenarios/a.scenario -> exit 2, BLOCKED (review 3ed2478 F2)"
}

case_worktree_approval_does_not_unlock() {
    CASE_N=$((CASE_N + 1))
    r=$(git_root_with_worktree wtappr)
    mkdir -p "$r/.worktrees/w/.phrone-dev"
    : >"$r/.worktrees/w/.phrone-dev/owner-approval"
    run_wt_hook "$r" "$(json_for "$r/.worktrees/w/bench/a.rs")"
    expect_blocked "approval file inside a worktree does not unlock its bench/a.rs (review 3ed2478 F2)"
}

# --- main ------------------------------------------------------------------

printf 'TAP version 13\n1..54\n'
case_jq_available
# Existing protected paths (R2: keep working).
protected_pair tests/scenarios/S01.scenario
protected_pair evals/golden/x
protected_pair evals/thresholds.toml
# New protected paths (T8b R1/R2).
protected_pair bench/budgets.rs
protected_pair harness/src/bench.rs
protected_pair scripts/guard-tests.sh
protected_pair scripts/guard-protected.sh
# Not protected.
unprotected src/lib.rs
unprotected harness/src/bench.rs.bak
unprotected benchmarks/x
unprotected scripts/other.sh
case_empty_path
case_missing_path
case_missing_tool_input
case_other_root_approval
# Review F2: other spellings of protected paths.
blocked_abs f2dot /./bench/a.rs
blocked_abs f2dotdot /x/../bench/a.rs
blocked_abs f2harn /harness/src/../src/bench.rs
blocked_abs f2dbl //bench/a.rs
blocked_abs f2dblscr /scripts//guard-protected.sh
case_f2_relative
case_f2_symlink
blocked_abs f2caseb /BENCH/a.rs
blocked_abs f2casegp /Scripts/Guard-Protected.sh
blocked_abs f2casets /Tests/Scenarios/a
case_f2_relative_approved
allowed_abs f2ctl1 /./src/lib.rs
allowed_abs f2ctl2 /x/../benchmarks/y
# Review F3: bare protected paths, and scripts/ci.sh (review F1).
blocked_abs f3bench /bench
blocked_abs f3tests /tests
blocked_abs f3scen /tests/scenarios
blocked_abs f3evals /evals
blocked_abs f3golden /evals/golden
blocked_abs f3ci /scripts/ci.sh
# Owner 2026-11-23: copies of protected paths in a worktree under .worktrees/<id>/.
protected_pair .worktrees/C4/tests/scenarios/S01.scenario
protected_pair .worktrees/C4/bench/budgets.rs
protected_pair .worktrees/C4/scripts/ci.sh
unprotected .worktrees/C4/core/src/lib.rs
blocked_abs wtcase /.WORKTREES/C4/Tests/Scenarios/a
# Review of 3ed2478, finding 1: nested worktree prefixes.
blocked_abs wtnest /.worktrees/a/.worktrees/b/tests/scenarios/x
blocked_abs wtnest2 /.worktrees/C4/.worktrees/b/evals/thresholds.toml
# Finding 2: the hook copy inside a worktree uses the main root.
case_worktree_hook_uses_main_root
case_worktree_approval_does_not_unlock

printf '# summary: %d passed, %d failed, %d total\n' "$PASSED" "$FAILED" "$CASE_N"
[ "$FAILED" -eq 0 ]
