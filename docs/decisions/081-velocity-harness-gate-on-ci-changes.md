# 081 — Velocity: the harness gate runs only when CI machinery changes; working practices to cut waiting

**Date:** 2026-12-30
**Origin:** the owner: "I think CI is consuming most of the time, we are writing very less code?"; on Y54: "yes go ahead with Y54", and "what's your recommendation to expedite stuff? apply it".
**Serves:** decisions 035 (gates), 047, 048, 050 (velocity), 072 (load-sensitive tests).

## Context
On a product item one full CI run takes about 70 minutes when the Mac stays awake; about 50 of them are the harness gate, whose `tests/ci/ci_gates_test.sh` copies the repository and runs `ci.sh` 11 times to prove each gate fails when it should. It tests the CI scripts, not Phrone, and product items do not change those scripts. Reruns after a flaky nested run doubled it on several items. Lid-closed and idle sleep stalled runs for days in all.

## Decision
1. **The heavy harness test runs only when CI machinery changed.** `scripts/ci.sh` runs `tests/ci/ci_gates_test.sh` only when the change against `main` (merge-base to the working tree) touches `scripts/`, `tests/ci/`, `.cargo/`, `deny.toml`, `rust-toolchain*`, the workspace `Cargo.toml` or `Cargo.lock`; otherwise it prints `SKIP ci_gates_test.sh (no CI machinery changed)` (never silent). The light harness tests still run every time. `PHRONE_CI_HARNESS=all` forces the full gate (for example on main after a CI change). Measured timings decide which tests count as light; recorded in the commit.
2. **Working practices (no gate weakened):**
   - Full CI once per item, at the end. While fixing review findings, run fmt, clippy and the touched packages' tests only.
   - A failure the log shows to be a known flake reruns only the failing gate (as already done), and the test goes to `scripts/load-sensitive.txt` by decision 072.
   - While CI or a mutation run uses the tree, the next item's spec and owner questions are drafted in the session scratchpad (git worktrees are not available in the sandbox) and committed once the tree is free.
   - At the spec step, every decision the item will need is asked in one question set, so an item does not stop twice.
3. **Owner's part (recommended, not required):** keep the Mac on power with the lid open while the loop runs, and set "Prevent automatic sleeping on power adapter when the display is off" (System Settings → Battery → Options); optionally allow git worktrees in the sandbox settings so specs can be written in parallel.

## Consequences
- About 50 minutes saved per product item, more when a nested run is flaky.
- A change to the CI machinery still pays the full gate before it merges.
- `scripts/ci.sh` and `tests/ci/` are protected: this lands as one commit with the owner's trailer.
