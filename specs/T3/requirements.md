# T3 — Requirements

**Serves:** decision 035 (§2 six layers, L6 scenarios; §5 protected tests), `spec/test-harness-v0.md` §7 (S1–S22, approved by the owner 2026-11-09), §8.4 (never delete a failing test; `pending(reason)`), §9 (WP1 starts once L1 + scenario runner exist, with S6, S10, S11 first). Scenario content serves decisions 024, 030, 031, 032, 033, 034, 036, 037 and invariants I1, I4, I6, I7 as cited per scenario. Owner approval for writing the 22 scenarios: backlog note on T3 (2026-11-09) and `.phrone-dev/owner-approval` present.

## User-visible behaviour

### Scenario files (L6, protected)
- R1: WHEN T3 is done THEN `tests/scenarios/` holds exactly 22 files `S01-<slug>.scenario` … `S22-<slug>.scenario`, one per row of harness §7, each restating that row's scenario and "Then" faithfully (no new behaviour beyond the approved row; any detail added is the minimum needed to make it executable and is marked `# elaboration`).
- R2: Each file has the header lines `Scenario: S<n> <title>`, `Serves: <decisions / invariants>`, `Status: pending(<reason>)` (until the implementing work package lands), then steps that start with `Given`, `When`, `Then`, `And` (case-sensitive), blank lines and `#` comments allowed.

### Runner
- R3: WHEN `cargo test --workspace` runs THEN a test target in crate `harness/` (`phrone-harness`) loads every `tests/scenarios/*.scenario` (tracked files only — sorted by name) and reports one line per scenario: `PASS S<n>`, `PENDING S<n> (<reason>)` or `FAIL S<n>: <first failing step and why>`.
- R4: (`scripts/ci.sh` test gate runs with `--show-output`, so the PENDING lines and summary are printed on green runs.) WHEN a scenario's status is `pending(...)` THEN the runner does not execute it, reports PENDING, and the cargo test still passes (pending is visible, never silent — summary line `scenarios: P passed, N pending, F failed`). *(Since T9d, decision 072: `scenarios: P passed, N pending, K skipped, F failed`; a scenario named in `PHRONE_SKIP_SCENARIOS` by a nested CI run prints `SKIP S<n> (load-sensitive, decision 072)`.)*
- R5: WHEN a scenario is not pending AND any step has no step definition THEN it FAILS with `no step definition for: <step text>` (an unbound step is never a pass).
- R6: WHEN a file is malformed (missing `Scenario:`/`Serves:`/`Status:` header, a step line before the header, an unknown keyword at line start, a `Then` before any `When`, duplicate scenario id, or id not matching the file name) THEN the runner FAILS that file with the line number; the cargo test fails. Also rejected: a header line repeated or placed after the first step, an empty step, a scenario with no `Then` step (added after mutation testing, `harness/tests/parser_mutants.rs`).
- R7: WHEN the directory has fewer or more than the 22 approved ids S1–S22 THEN the cargo test fails (no silent deletion, decision 035 §5).
- R8: The parser and step registry are a library (`phrone_harness::scenario`) with unit tests; step definitions are registered by regex-free exact-prefix match on the step text after the keyword, so later WPs add bindings without touching the files.

### Review fixes (2026-11-09)
- R9: File names match `S<2 digits>-<slug [a-z0-9-]+>.scenario`; `Scenario: S<n>` needs whitespace before the title; `pending(<reason>)` reason has no parentheses; control characters (other than tab) are rejected.
- R10: Every `When` needs a `Then` after it. A `Given` after a `Then` starts a new case: fresh `World`, and its `Then` needs its own `When` (S9, S19 hold two cases).
- R11: `Registry::register` panics on an empty or duplicate prefix; prefixes bind only at a word boundary.
- R3 "tracked files only" is enforced by the guard gate (T2: untracked files under `tests/scenarios/` are a `worktree` R1 violation), not by the runner.
- Open (owner): S9 case 2 says the decision is "flagged uncertain" after a plain "a"; decision 030 §6 records added parts as `added_after_approval`. Backlog `needs_you` Y3.

## Out of scope
- Step definitions and a running `phroned` (WP1+); every scenario stays `pending` until its WP lands. Changing `Status:` from pending to active needs the owner trailer (guard R1) — the WP that implements it asks via `needs_you` or uses a standing approval.
- Fake hosts (T7), budgets for S12/S20 (T8).
