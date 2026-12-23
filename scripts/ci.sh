#!/bin/sh
# Phrone CI gates (decision 035, CLAUDE.md "Definition of done" gate 3).
# Usage: scripts/ci.sh [--gate NAME]...   Gates: fmt clippy test deny guard coverage harness
# Runs every selected gate, prints PASS/FAIL/SKIP per gate, exits non-zero if any failed.
#
# harness = shell harness tests (tests/ci/*.sh). They run ci.sh on repo copies with
# PHRONE_CI_NESTED=1; such a nested run skips harness (printed as SKIP, never silent).
# Any other value of PHRONE_CI_NESTED is ignored.
# The deny gate runs offline against the local RustSec advisory DB (Y20 C); refresh it with `cargo deny fetch`.
set -u
cd "$(dirname "$0")/.." || exit 2

ALL_GATES="fmt clippy test deny guard coverage harness"
nested=0
[ "${PHRONE_CI_NESTED:-}" = "1" ] && nested=1
export PHRONE_CI_NESTED=1

selected=""
while [ $# -gt 0 ]; do
  case "$1" in
    --gate)
      [ $# -ge 2 ] || { echo "usage: $0 [--gate NAME]..." >&2; exit 2; }
      case " $ALL_GATES " in
        *" $2 "*) selected="$selected $2" ;;
        *) echo "unknown gate: $2 (known: $ALL_GATES)" >&2; exit 2 ;;
      esac
      shift 2 ;;
    -h|--help) echo "usage: $0 [--gate NAME]...  gates: $ALL_GATES"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
[ -n "$selected" ] || selected="$ALL_GATES"

REASON_FILE="$(mktemp "${TMPDIR:-/tmp}/phrone-ci.XXXXXX")" || exit 2
trap 'rm -f "$REASON_FILE" "$REASON_FILE.rc" "$REASON_FILE.skips"' EXIT INT TERM

# need <binary>: on a missing tool, record the reason (outside the gate's output,
# so nothing a gate prints can fake or replace it) and fail.
need() {
  command -v "$1" >/dev/null 2>&1 && return 0
  echo "tool missing" >"$REASON_FILE"
  echo "$1 not found on PATH"
  return 1
}

gate_fmt()    { need cargo && need cargo-fmt && cargo fmt --all --check; }
gate_clippy() { need cargo && need cargo-clippy && cargo clippy --workspace --all-targets --all-features -- -D warnings; }
# specs/T9d (decision 072): in a nested run, or with
# PHRONE_SKIP_LOAD_SENSITIVE=1 (the harness copies), the tests listed in
# scripts/load-sensitive.txt are skipped, each with a SKIP line. A top-level
# run skips nothing.
load_skips() {
  skip_args=""
  skip_scen=""
  skip_n=0
  if [ "$nested" = 1 ] || [ "${PHRONE_SKIP_LOAD_SENSITIVE:-}" = 1 ]; then
    [ -f scripts/load-sensitive.txt ] || return 0
    # T9d review L3: the last line is read without a trailing newline, and
    # an entry with no name is ignored.
    while read -r kind name _rest || [ -n "$kind" ]; do
      [ -n "$name" ] || continue
      case "$kind" in
        test) skip_args="$skip_args --skip $name" ;;
        scenario) skip_scen="${skip_scen:+$skip_scen }$name" ;;
        *) continue ;;
      esac
      skip_n=$((skip_n + 1))
      echo "SKIP $name (load-sensitive, decision 072)"
    done <scripts/load-sensitive.txt
    # T9d review M1: at top level the variable is never a quiet skip.
    if [ "$nested" != 1 ] && [ "$skip_n" -gt 0 ]; then
      echo "WARNING: PHRONE_SKIP_LOAD_SENSITIVE=1 outside a nested run: $skip_n load-sensitive tests are skipped (decision 072 §2 expects none at top level)"
    fi
  fi
  # The gate loop puts the count on the PASS line (M1).
  echo "$skip_n" >"$REASON_FILE.skips"
}
gate_test()   {
  need cargo || return 1
  load_skips
  if [ -n "$skip_scen" ]; then
    export PHRONE_SKIP_SCENARIOS="$skip_scen"
  else
    unset PHRONE_SKIP_SCENARIOS
  fi
  # shellcheck disable=SC2086 # skip_args is a word list by design
  cargo test --workspace --all-features -- --show-output $skip_args || return 1
  # specs/T4 R9: property tests again with a random seed. The seed is printed
  # (proptest seed: PHRONE_PROPTEST_SEED=...) so a failure can be replayed.
  # Y12 (owner OK 2026-11-10): a nested run (a copy made by the harness tests)
  # skips this pass, which the outer run already makes. Visible, never silent.
  if [ "$nested" = 1 ]; then
    echo "SKIP property tests, random seed (nested run)"
  elif [ -f tests/properties/generator.rs ]; then
    echo "property tests, random seed:"
    # Decision 056 §4 (T9b): the T9 simulated-owner tests read the same seed.
    # shellcheck disable=SC2086
    PHRONE_PROPTEST_RANDOM=1 cargo test -p phrone-harness --all-features --test generator --test sim_chaos --test invariants \
      --test owner_policy --test owner_plan --test owner_run -- --show-output $skip_args
  fi
}
# Y20 C (owner OK 2026-11-22): deny runs offline against the local copy of the
# RustSec advisory DB, so it passes in a sandbox without network. The copy must
# be fresh: the gate fails when its newest commit is older than
# PHRONE_ADVISORY_MAX_DAYS (default 30). Refresh with `cargo deny fetch`.
gate_deny() {
  need cargo && need cargo-deny || return 1
  cargo deny --offline --all-features check || return 1
  max="${PHRONE_ADVISORY_MAX_DAYS:-30}"
  newest=0
  for db in "${CARGO_HOME:-$HOME/.cargo}"/advisory-dbs/*/; do
    [ -d "$db" ] || continue
    t=$(git -C "$db" log -1 --format=%ct 2>/dev/null) || continue
    [ -n "$t" ] && [ "$t" -gt "$newest" ] && newest=$t
  done
  if [ "$newest" -eq 0 ]; then
    echo "advisory copy missing" >"$REASON_FILE"
    echo "no local advisory DB found; run: cargo deny fetch (needs the network)"
    return 1
  fi
  age=$(( ($(date +%s) - newest) / 86400 ))
  echo "advisory copy: newest entry $age days old (limit $max)"
  if [ "$age" -gt "$max" ]; then
    echo "advisory copy too old" >"$REASON_FILE"
    echo "refresh it: cargo deny fetch (needs the network)"
    return 1
  fi
}
# T8b review F1: judge a branch with the guard from its base, never with the
# branch's own (possibly weakened) copy. Falls back to the local copy only
# when the base has none.
gate_guard() {
  gb="${GUARD_BASE:-main}"
  if git cat-file -e "$gb:scripts/guard-tests.sh" 2>/dev/null; then
    gt=$(mktemp "${TMPDIR:-/tmp}/guard-base.XXXXXX") || return 1
    git show "$gb:scripts/guard-tests.sh" >"$gt" || { rm -f "$gt"; return 1; }
    echo "guard: using $gb:scripts/guard-tests.sh"
    sh "$gt"; grc=$?
    rm -f "$gt"
    return $grc
  fi
  sh scripts/guard-tests.sh
}
# specs/T5: every invariant and lifecycle transition has a tagged test.
gate_coverage() { need python3 && python3 scripts/coverage-map.py; }
gate_harness() {
  rc=0; n=0
  for t in tests/ci/*.sh; do
    [ -f "$t" ] || continue
    n=$((n + 1))
    sh "$t" || rc=1
  done
  [ "$n" -gt 0 ] || { echo "no harness tests found in tests/ci/"; return 1; }
  return $rc
}

failed=0
for g in $selected; do
  if [ "$g" = guard ] && ! git rev-parse --git-dir >/dev/null 2>&1; then
    echo "SKIP guard (not a git repository)"
    continue
  fi
  if [ "$g" = harness ] && [ "$nested" = 1 ]; then
    echo "SKIP harness (nested run)"
    continue
  fi
  echo "=== $g"
  : >"$REASON_FILE"
  # POSIX sh has no pipefail: the gate writes its own exit status to a file.
  # A missing status file (gate killed) counts as failure, never as a pass.
  rm -f "$REASON_FILE.rc" "$REASON_FILE.skips"
  { gate_"$g" 2>&1; echo $? >"$REASON_FILE.rc"; } | sed 's/^/  /'
  rc=$(cat "$REASON_FILE.rc" 2>/dev/null || echo 1)
  skips=$(cat "$REASON_FILE.skips" 2>/dev/null || echo 0)
  if [ "$rc" -eq 0 ] && [ "$skips" -gt 0 ] 2>/dev/null; then
    echo "PASS $g ($skips load-sensitive skipped)"
  elif [ "$rc" -eq 0 ]; then
    echo "PASS $g"
  else
    failed=1
    reason=$(cat "$REASON_FILE")
    if [ -n "$reason" ]; then echo "FAIL $g: $reason"; else echo "FAIL $g"; fi
  fi
done
exit $failed
