# 072 — Timing-sensitive tests are skipped in nested and mutation runs, not loosened (T9d)

**Date:** 2026-12-21
**Origin:** the owner, answering Y34: "aligned with your recommendations" (option A).
**Serves:** decisions 047, 048, 050 (gates and mutation runs); D2 R5; specs/D3/mutation.md "Load flakes".

## Context
A few tests fail only when the machine is busy (the harness gate's nested test run, a mutation run, or `cargo test` beside CI) and pass alone every time: S15 `owner_only` r18, S13 steps, the two `spool_limits` FIFO tests (5 s guard), and `cli/tests/turn.rs` `silence_spools_within_the_deadline_plus_15_ms`. Options were (A) skip them by name in nested and mutation runs, (B) a test-only longer deadline, (C) accept stored-or-spooled in the assertions, (D) retry once.

## Decision
1. The harness gate's nested test run and mutation runs skip these tests by name. Each is listed with its reason, as the scale tests are.
2. They still run, unchanged, in the main test gate of every CI run.
3. No assertion, deadline or budget changes.
4. Harness case 11 ("non-nested --gate test still runs the random-seed property pass", Y12), which failed in 2 of the last 3 full CI runs, is examined in T9d. It is added to the list only if T9d shows it fails for load alone; otherwise it is fixed.

## Consequences
- T9d can be built (tier 2). It is a change to the harness and the mutation configuration, not to any test in `tests/`.
- A real timing regression is still caught by the main test gate.
