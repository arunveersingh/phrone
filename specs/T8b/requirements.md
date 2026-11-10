# T8b — Requirements

**Serves:**
- owner answers Y7 (protect the budgets: option A) and T8b scope (protect the guard scripts too), recorded in `backlog/backlog.yaml`;
- decision 035 §5 (only the owner changes protected tests and pass bars);
- decision 037 (the budgets: recall p95 ≤ 150 ms, hook p99 ≤ 50 ms);
- `spec/test-harness-v0.md` §1 and §8.3 (protected paths need the owner trailer);
- specs/T2 (guard gate) and specs/T8 (budgets).

## User-visible behaviour

**R1, the guard gate protects more paths.**
- WHEN a commit adds, modifies, deletes or renames any of the following without the trailer `Test-change-approved-by: owner` THEN `scripts/guard-tests.sh` reports `VIOLATION <sha> R1 <path>` and fails:
  - anything under `bench/` (or the bare path `bench`);
  - `harness/src/bench.rs`;
  - `scripts/guard-tests.sh`;
  - `scripts/guard-protected.sh`.
- Matching is case-insensitive, as for the existing paths (T2 R10).

**R2, the edit hook protects the same paths.**
- WHEN the Edit or Write tool targets any R1 path and `.phrone-dev/owner-approval` does not exist THEN `scripts/guard-protected.sh` exits 2 with a `BLOCKED:` message.
- WHEN the approval file exists, or the path is not protected, THEN it exits 0.
- The existing protected paths keep working.
- After review F2/F3: the hook normalises the path before matching (relative paths, `./`, `..`, `//`, symlinks) and ignores case. It blocks the same bare paths as the guard (`tests`, `tests/scenarios`, `evals`, `evals/golden`, `bench`). It fails closed when `jq` or `python3` is missing or the path cannot be read.

**R3, the existing behaviour is unchanged.**
- All 38 existing guard test cases still pass.
- A commit with the trailer passes R1 for the new paths.

**R4, the docs list the protected paths in one consistent set:**
- CLAUDE.md (Build workflow);
- `spec/test-harness-v0.md` (§1 / §8.3, wherever protected paths are listed);
- specs/T2 R1 (one line noting the T8b extension).

**R5, the known limits are written down, not hidden** (in `specs/T8b/design.md` and reported to the owner):
- the edit hook covers only the Edit and Write tools, so a shell command can still change a protected file;
- the trailer is plain text written by whoever commits;
- the guard checks only the branch range (`main..HEAD`).

So protection rests on the runner following the rules plus owner review of commits. Stronger measures are the owner's decision.

**R6, the guard is judged from the base (after review F1).**
- `scripts/ci.sh` runs the guard from `main`, not from the branch, so a branch cannot weaken the guard that judges it.
- `scripts/ci.sh` is a protected path in both scripts.

## Merge condition
- This change makes the guard scripts protected, so the commit that changes them needs the owner trailer.
- The runner asks the owner to create `.phrone-dev/owner-approval` before that commit, and to remove it after the merge, the same as Y3 / S09.

## Out of scope
- Making the hook cover shell commands.
- Server-side enforcement (nothing is pushed).
