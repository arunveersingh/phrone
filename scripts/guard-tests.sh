#!/bin/sh
# guard-tests (T2; decision 035 §5, test-harness-v0 §1, §8.3, §8.4).
# Checks every commit in BASE..HEAD (merges included, diffed against their first
# parent) plus uncommitted changes ("worktree"). Without the git trailer
# "Test-change-approved-by: owner" a change may not:
#   R1 touch tests/scenarios/**, evals/golden/** or evals/thresholds.toml;
#      since T8b also bench/**, harness/src/bench.rs, scripts/guard-tests.sh
#      and scripts/guard-protected.sh; since the T8b review also scripts/ci.sh
#   R2 delete any file under tests/ (renames count as delete + add)
#   R3 remove an assertion / test-marker line from a file under tests/
#   R4 add #[ignore ...] in tests/**/*.rs unless the line says pending(...)
# Uncommitted changes can carry no trailer, so they always need a commit first.
# Usage: scripts/guard-tests.sh [--base REF]   (default: $GUARD_BASE or main)
set -u
base="${GUARD_BASE:-main}"
while [ $# -gt 0 ]; do
  case "$1" in
    --base) [ $# -ge 2 ] || { echo "usage: $0 [--base REF]" >&2; exit 2; }; base=$2; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

# Fixed config: no quoting, no colour, no pager; diffs below also force --text
# and --no-textconv so .gitattributes cannot hide hunks.
g() { git -c core.quotePath=false -c color.ui=never -c color.diff=never -c core.pager=cat "$@"; }
g rev-parse --git-dir >/dev/null 2>&1 || { echo "guard: not a git repository" >&2; exit 2; }
top=$(g rev-parse --show-toplevel) && cd "$top" || exit 2
g rev-parse --verify -q "$base^{commit}" >/dev/null || { echo "guard: base '$base' does not resolve" >&2; exit 2; }

ASSERT_RE='assert|prop_assert|#\[test\]|#\[should_panic|expect_fail|not_ok|has_line'
EMPTY_TREE=$(g hash-object -t tree /dev/null)
TAB=$(printf '\t')
tmp=$(mktemp -d "${TMPDIR:-/tmp}/guard.XXXXXX") || exit 2
trap 'rm -rf "$tmp"' EXIT INT TERM

# Case-insensitive (macOS checkouts fold case). Bare directory paths count too,
# so a protected directory cannot be committed as a symlink or gitlink.
lower() { printf '%s' "$1" | tr '[:upper:]' '[:lower:]'; }
is_protected() {
  case "$(lower "$1")" in
    tests|tests/scenarios|tests/scenarios/*|evals|evals/golden|evals/golden/*|evals/thresholds.toml) return 0 ;;
    # T8b: latency budgets (decision 037) and the locks themselves.
    bench|bench/*|harness/src/bench.rs|scripts/guard-tests.sh|scripts/guard-protected.sh) return 0 ;;
    # T8b review F1: ci.sh decides whether this gate runs at all.
    scripts/ci.sh) return 0 ;;
  esac
  return 1
}
under_tests() { case "$(lower "$1")" in tests/*) return 0 ;; esac; return 1; }

n=0; v=0
viol() { echo "VIOLATION $1 $2 $3"; v=$((v + 1)); }

# check LABEL OLD NEW — NEW empty means the working tree (incl. index).
check() {
  label=$1; old=$2; new=$3
  if [ -n "$new" ]; then
    g diff --no-renames --no-ext-diff --name-status "$old" "$new" >"$tmp/ns" || exit 2
  else
    g diff --no-renames --no-ext-diff --name-status "$old" >"$tmp/ns" || exit 2
    # Untracked files (not ignored) count as additions.
    g ls-files --others --exclude-standard | sed "s/^/A$TAB/" >>"$tmp/ns" || exit 2
    # skip-worktree (S) / assume-unchanged (lower-case tag) hide edits from git
    # diff, so any such flag under tests/ or evals/ counts as a change.
    g ls-files -v | while IFS= read -r line; do
      tag=${line%% *}; f=${line#* }
      case "$tag" in S|[abcdefghijklmnopqrstuvwxyz]) case "$(lower "$f")" in tests/*|evals/*) printf 'M\t%s\n' "$f" ;; esac ;; esac
    done >>"$tmp/ns" || exit 2
  fi
  while IFS="$TAB" read -r st p; do
    case "$p" in
      \"*) # git still quotes paths with control characters or quotes: never parse, always flag.
        case "$(lower "$p")" in *tests/*|*evals/*) viol "$label" R1 "$p" ;; esac
        continue ;;
    esac
    if is_protected "$p"; then viol "$label" R1 "$p"; continue; fi
    under_tests "$p" || continue
    case "$st" in
      D) viol "$label" R2 "$p" ;;
      A) ;; # additions are allowed (R6)
      *) # modified / type change: inspect this one file's hunks.
        if [ -n "$new" ]; then
          g diff -U0 --text --no-color --no-renames --no-ext-diff --no-textconv "$old" "$new" -- ":(top,literal)$p" >"$tmp/patch" || exit 2
        else
          g diff -U0 --text --no-color --no-renames --no-ext-diff --no-textconv "$old" -- ":(top,literal)$p" >"$tmp/patch" || exit 2
        fi
        # Headers end at the first @@; after that every line is hunk content.
        GUARD_RE="$ASSERT_RE" awk '
          /^@@/ { body = 1; next }
          !body { next }
          /^-/ { if ($0 ~ ENVIRON["GUARD_RE"]) r3 = 1 }
          /^\+/ { if ($0 ~ /#\[ignore/ && $0 !~ /pending\(/) r4 = 1 }
          END { if (r3) print "R3"; if (r4) print "R4" }' "$tmp/patch" >"$tmp/rules" || exit 2
        while read -r rule; do
          if [ "$rule" = R4 ]; then case "$p" in *.rs) ;; *) continue ;; esac; fi
          viol "$label" "$rule" "$p"
        done <"$tmp/rules" ;;
    esac
  done <"$tmp/ns"
}

g rev-list --reverse "$base..HEAD" >"$tmp/commits" || exit 2
while read -r c; do
  n=$((n + 1))
  if g log -1 --format='%(trailers:key=Test-change-approved-by,valueonly,unfold)' "$c" | grep -qx 'owner'; then
    continue
  fi
  parent=$(g rev-parse -q --verify "$c^1") || parent=$EMPTY_TREE
  check "$(g rev-parse --short "$c")" "$parent" "$c"
done <"$tmp/commits"

check worktree HEAD ""
echo "guard: $n commits checked, $v violations"
[ "$v" -eq 0 ]
