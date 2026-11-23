# 048 — Velocity: faster property checks, core-only mutation runs, gates scaled to risk, work alongside runs

**Date:** 2026-11-23
**Origin:** the owner, after C3: "we are working less and spending more time on running these tests ... I could have developed it manually faster than this." The owner then said "start all 4" to proposals A–D.

## Context
C3's last round spent about five and a half hours on mutation runs and CI, against minutes of code change; the last two passes found no new test. Causes, measured on 2026-11-23:
- `tests/properties/invariants.rs` i6 (140 s) and i1 (90 s) re-checked the whole store after every event (quadratic). They ran in every CI test gate, in the random-seed pass, and again in the nested CI runs of the `harness` gate. A full CI took about 40 minutes.
- Mutation runs tested the whole workspace. The core tests caught 228 of the 231 caught mutants in seconds; every mutant they did not catch ran past the 180 s timeout because the whole suite is longer than that.
- Every item got the full ceremony, whatever its risk.

## Decision
**A. Sampled expensive checks.** I1 (chain verification) and I6 (forgotten text) run after the first 16 events, at every 16th event with an offset taken from the seed (random runs move the points), always after the last event, and I6 also right after every forget. `PHRONE_PROPTEST_FULL=1` checks after every event, for a deep run on demand. Measured: i6 140 → 30 s, i1 90 → 15 s, the `invariants` file 150 → 47 s.

**B. Mutation runs (amends 047 point 3).** Test the package that holds the mutated code (`--test-package`, for core: `phrone-core`) with a timeout from that package's baseline (about 3× the baseline, at least 60 s). Survivors and timeouts only are then run once more against the property tests that drive the code through the `SystemUnderTest` seam (`--test-workspace=true --iterate`, timeout 900 s). 047 points 1, 2 and 4 stay (changed lines per round, one full run per item before merge, every survivor caught or explained).

**C. Gates scaled to risk.** Two tiers, chosen in the item's spec and shown on the board:
- **Tier 1, full set** (CLAUDE.md definition of done, unchanged): code that holds or guards the owner's data or trust: `core/` store, keys, ledger, objects, forget, backup, the propagator, and anything the threat model names.
- **Tier 2, light set:** harness, simulator, evals, tooling, UI, docs, and code that only reads. Spec with sources; tests first, written by the implementer (no separate test author); `scripts/ci.sh` green; one independent review of the diff; no mutation run. Gate 6 (no unsafe, no new dependency, no network in tests) and gate 7 (records) stay.
- When unsure, tier 1. Protected paths and the owner trailer for changed tests apply in both tiers.

**D. Work alongside long runs.** While CI or a mutation run goes, the next item's spec is written in a separate git worktree (not the tree being tested). Nothing is merged before its own gates pass.

## Consequences
- A full CI should drop from about 40 minutes to well under 20; a tier-1 mutation run from hours to tens of minutes.
- A: a fault that appears and disappears between two sampled points is no longer seen by I1 or I6 on a normal run; the moving offset and `PHRONE_PROPTEST_FULL=1` cover it over time. This is a test change (owner trailer).
- C: tier 2 items lose mutation testing and the test author's independence; the independent review remains the check on them.
- The run-backlog skill (`.claude/skills/`) cannot be edited from a sandboxed session. It follows CLAUDE.md, and CLAUDE.md now points here.
