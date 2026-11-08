#!/bin/sh
# PreToolUse guard (decision 035): block Edit/Write to protected test paths
# unless the owner has created .phrone-dev/owner-approval (the runner never creates it).
root="$(cd "$(dirname "$0")/.." && pwd)"
f="$(jq -r '.tool_input.file_path // empty')"
[ -z "$f" ] && exit 0
case "$f" in
  "$root"/*) rel="${f#"$root"/}" ;;
  *) rel="$f" ;;
esac
case "$rel" in
  tests/scenarios/*|evals/golden/*|evals/thresholds.toml)
    if [ -f "$root/.phrone-dev/owner-approval" ]; then exit 0; fi
    echo "BLOCKED: $rel is a protected test path (decision 035). Ask the owner; the owner approves by running: touch .phrone-dev/owner-approval" >&2
    exit 2 ;;
esac
exit 0
