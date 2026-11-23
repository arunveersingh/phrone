#!/bin/sh
# PreToolUse guard (decision 035; T8b): block Edit/Write to protected paths
# (tests, evals, budgets, the guard scripts and ci.sh) unless the owner has
# created .phrone-dev/owner-approval (the runner never creates it).
#
# T8b review F2: the path is normalised before matching (relative paths, "./",
# "..", "//", symlinks), and matching ignores case, because macOS volumes are
# usually case-insensitive. If the path cannot be read or normalised, the edit
# is blocked (fail closed).
# The list must stay equal to is_protected() in scripts/guard-tests.sh.
# Copies under .worktrees/<id>/ are protected the same way (owner, 2026-11-23).
root="$(cd "$(dirname "$0")/.." && pwd)"
# Review of 3ed2478, F2: a worktree's copy of this hook must judge against the
# main tree (its approval file, its paths). The git common dir is the same for
# every worktree; outside git the script's own parent stays the root.
common=$(git -C "$root" rev-parse --path-format=absolute --git-common-dir 2>/dev/null) &&
  [ -n "$common" ] && root="$(cd "$common/.." && pwd)"
block() {
  echo "BLOCKED: $1 (decision 035). Ask the owner; the owner approves by running: touch .phrone-dev/owner-approval" >&2
  exit 2
}
input=$(cat)
command -v jq >/dev/null 2>&1 || block "cannot check the path: jq is not installed"
f=$(printf '%s' "$input" | jq -r '.tool_input.file_path // empty' 2>/dev/null) || block "cannot read the hook input"
[ -z "$f" ] && exit 0
command -v python3 >/dev/null 2>&1 || block "cannot normalise $f: python3 is not installed"
rel=$(ROOT="$root" F="$f" python3 -I -c '
import os
root = os.path.realpath(os.environ["ROOT"])
f = os.environ["F"]
if not os.path.isabs(f):
    f = os.path.join(os.getcwd(), f)
p = os.path.realpath(f)
lr, lp = root.lower(), p.lower()
if lp == lr:
    print("")
elif lp.startswith(lr.rstrip("/") + "/"):
    rel = lp[len(lr.rstrip("/")) + 1:]
    # Owner 2026-11-23: a worktree copy (.worktrees/<id>/...) is matched
    # like the main tree.
    parts = rel.split("/", 2)
    while parts[0] == ".worktrees" and len(parts) == 3:
        rel = parts[2]
        parts = rel.split("/", 2)
    print(rel)
else:
    print("/outside/")
') || block "cannot normalise $f"
case "$rel" in
  tests|tests/scenarios|tests/scenarios/*|evals|evals/golden|evals/golden/*|evals/thresholds.toml|\
  bench|bench/*|harness/src/bench.rs|scripts/guard-tests.sh|scripts/guard-protected.sh|scripts/ci.sh)
    [ -f "$root/.phrone-dev/owner-approval" ] && exit 0
    block "$rel is a protected path" ;;
esac
exit 0
