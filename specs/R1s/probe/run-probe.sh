#!/bin/sh
# R1s owner-run probe (decision 065 §2). Run in your own Terminal, at the machine.
# What it touches: two keychain items named phrone.r1s.probe.dp / .legacy (deleted
# at the end) and one launchd job labelled phrone.r1s (removed at the end).
# Results: .worktrees/r1s/results.txt (also printed).
set -u
cd "$(dirname "$0")/../../.." || exit 2
P=.worktrees/r1s/presence-probe
R=.worktrees/r1s/results.txt
mkdir -p .worktrees/r1s
clang -fobjc-arc -O -framework Foundation -framework LocalAuthentication -framework Security \
  specs/R1s/probe/presence-probe.m -o "$P" || { echo "build failed"; exit 1; }
: > "$R"
say() { printf '\n== %s\n' "$1" | tee -a "$R"; }
run() { "$P" "$@" 2>&1 | tee -a "$R"; }
ask() { printf '\n>> %s\n   Press Return to start.' "$1"; read -r _; }

say "machine"
{ sw_vers; uname -m; echo "uid=$(id -u) session=$(launchctl managername 2>/dev/null)"; } | tee -a "$R"

say "1. plain process in this terminal: no prompt"
run la-can
run kc-delete

ask "1b. A Touch ID / password prompt should appear. Pass it."
run la-eval
ask "1c. Same again, but press Cancel this time."
run la-eval

say "2. keychain items with user presence (no prompt expected when adding)"
run kc-add-dp
run kc-add-legacy
ask "2b. Reading the data-protection item: a prompt may appear. Pass it."
run kc-read-dp
ask "2c. Reading the legacy item: a prompt may appear. Pass it."
run kc-read-legacy

say "3. background process: a launchd job in your GUI session, no terminal"
ask "3. A prompt should appear within a few seconds, raised by a background job. Pass it."
launchctl remove phrone.r1s 2>/dev/null
rm -f "$PWD/.worktrees/r1s/bg.out" "$PWD/.worktrees/r1s/bg.err"
launchctl submit -l phrone.r1s -o "$PWD/.worktrees/r1s/bg.out" -e "$PWD/.worktrees/r1s/bg.err" -- "$PWD/$P" la-eval
i=0; while [ $i -lt 130 ] && ! grep -q elapsed_ms "$PWD/.worktrees/r1s/bg.out" 2>/dev/null; do sleep 1; i=$((i+1)); done
launchctl remove phrone.r1s 2>/dev/null
{ echo "bg stdout:"; cat .worktrees/r1s/bg.out 2>/dev/null; echo "bg stderr:"; cat .worktrees/r1s/bg.err 2>/dev/null; } | tee -a "$R"

say "4. locked screen"
ask "4. After Return you have 10 s: lock the screen (Ctrl-Cmd-Q). Unlock after ~20 s and note what you saw."
sleep 10
run la-eval
printf '   What did you see on the lock screen / after unlocking? (one line): '; read -r seen; echo "owner saw: $seen" | tee -a "$R"

say "cleanup"
run kc-delete
printf '\nDone. Results in %s. Optional: case 5 (no GUI session) via ssh localhost, if Remote Login is on:\n  ssh localhost "%s/%s la-eval"\n' "$R" "$PWD" "$P"
