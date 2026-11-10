# T2 — Requirements

**Serves:** decision 035 §5 (protected tests; only the owner approves), `spec/test-harness-v0.md` §1 (protected paths), §8.3 (protected paths need the owner trailer), §8.4 (never delete a failing test; mark `pending(reason)`). CLAUDE.md "Definition of done" gate 3 (guard-tests).

## User-visible behaviour
A new CI gate `guard` (script `scripts/guard-tests.sh`, also run by `scripts/ci.sh`) checks every commit in `BASE..HEAD` (BASE = `$GUARD_BASE`, default `main`), merges included (diffed against their first parent), plus uncommitted changes (label `worktree`; they can carry no trailer, so a protected change must be committed with the trailer first).

- R1: WHEN a commit adds, modifies, deletes or renames a file under `tests/scenarios/`, `evals/golden/`, or the file `evals/thresholds.toml` (extended by T8b with `bench/**`, `harness/src/bench.rs`, `scripts/guard-tests.sh`, `scripts/guard-protected.sh`), AND its message has no trailer `Test-change-approved-by: owner` THEN guard fails and names the commit and path.
- R2: WHEN a commit deletes a file anywhere under `tests/` without the trailer THEN guard fails. Renames count as delete + add (so renaming a test file needs the trailer).
- R3: WHEN a commit removes a line under `tests/` that holds an assertion or a test marker (`assert`, `prop_assert`, `#[test]`, `#[should_panic]`, `expect_fail`, `not_ok`, `has_line`) without the trailer THEN guard fails (weakening).
- R4: WHEN a commit adds `#[ignore` in a Rust file (`*.rs`) under `tests/` and that line does not contain `pending(` THEN guard fails without the trailer. `#[ignore = "pending(reason)"]` is the allowed way to park a test (§8.4).
- R5: WHEN the commit carries the trailer `Test-change-approved-by: owner` (as a real git trailer, last paragraph, whole unfolded value exactly `owner`) THEN R1–R4 pass for that commit. The text in the body (not a trailer) or another value (`Test-change-approved-by: claude`) does not count.
- R6: WHEN commits only add new files or add lines under `tests/` (outside protected paths), or touch nothing under `tests/`/`evals/` THEN guard passes.
- R7: WHEN BASE does not resolve THEN guard fails (never silently passes). WHEN the directory is not a git repository THEN `ci.sh` prints `SKIP guard (not a git repository)` — visible, not silent.
- R8: Output: one line per violation `VIOLATION <short-sha> <rule> <path>`, then `guard: N commits checked, M violations`; exit 0 iff M = 0.

- R10: Path matching is case-insensitive, and the bare paths `tests`, `tests/scenarios`, `evals`, `evals/golden` are protected too (no symlink/gitlink swap). Diffs ignore `.gitattributes`, textconv and colour config. Files flagged skip-worktree / assume-unchanged under `tests/` or `evals/` count as changed.
- R9: Paths are read unquoted (non-ASCII, spaces work). A path git still quotes (control characters, quotes) under `tests/` or `evals/` is always a violation.

## Out of scope
- Untracked files hidden by ignore rules (e.g. `.git/info/exclude`) under `tests/` are not listed; the scenario runner (T3) should only load tracked files.
- R4 matches the literal `#[ignore`; spellings like `#[cfg_attr(..., ignore)]` are not detected (review by owner).
- Semantic weakening detection (e.g. loosening a comparison without removing the line) — heuristic only; owner reviews scenarios.
- On `main` the range is empty: the guard protects a change only when CI runs on the branch before the squash-merge (the runner does). Enforcing on squash-merge messages: the runner copies the trailer into the squash message when any branch commit had it (runner procedure, not code).
- Server-side enforcement (nothing is pushed).
