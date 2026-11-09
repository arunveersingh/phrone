# T2 — Design

## Modules and interfaces
- `scripts/guard-tests.sh [--base REF]`: POSIX sh. For each commit in `git rev-list --no-merges BASE..HEAD`:
  - approved = `git log -1 --format='%(trailers:key=Test-change-approved-by,valueonly)'` contains a line exactly `owner`.
  - if not approved: `git diff-tree --no-commit-id -r -M --name-status <c>` → R1 (protected paths, any status; renames check both old and new path), R2 (D, or R from under `tests/`).
  - `git show --format= -U0 <c> -- tests/` → removed lines matching the R3 regex; added lines matching `#\[ignore` without `pending(` (R4).
- `scripts/ci.sh`: new gate `guard` after `deny`, before `harness`. Not a git repo → `SKIP guard (not a git repository)`.

## Data
Git history only.

## Failure modes and how they are handled
- Bad base → exit 2 with message (fails the gate).
- Root commit/empty range → 0 commits checked, pass.

## Tests that prove it (test name → requirement)
`tests/ci/guard_tests_test.sh` builds throwaway git repos in `$TMPDIR` (base commit on `main`, then commits on a branch) and runs the script:
- protected add/modify/delete/rename without trailer → fail (R1); with trailer → pass (R5); trailer text in body only or value `claude` → fail (R5).
- delete a tests/ file → fail (R2); rename out of tests/ → fail (R2).
- remove an `assert!` line → fail (R3); add new test file / add lines → pass (R6); non-test change → pass (R6).
- add `#[ignore]` → fail; add `#[ignore = "pending(flaky on CI)"]` → pass (R4).
- `--base nosuchref` → non-zero (R7); violation line format and summary line (R8).
- ci.sh on a copy without .git prints `SKIP guard` (R7).

## Review fixes (independent review, 2026-11-09)
Rewritten per file: `--no-renames` name-status (F1 rename within tests/), `core.quotePath=false` + `:(literal)` pathspecs (F2 non-ASCII, F5 spaces), merges diffed vs first parent (F3), worktree + untracked check (F4), `unfold` and exact `owner` (F6), hunk parsing starts after the first `@@` (F7), mktemp + trap for temp files, every git call's status checked. Regression cases 21–28 in tests/ci/guard_tests_test.sh.
Second review (G1–G5): `--text --no-color`, fixed `-c color.ui=never`, `:(top,literal)` pathspecs + cd to toplevel, case-insensitive and bare-directory protected paths, skip-worktree/assume-unchanged flags. Regression cases 29–33.
