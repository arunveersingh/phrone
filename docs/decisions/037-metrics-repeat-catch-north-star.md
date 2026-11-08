# 037 — Metrics: repeat-catch rate is the north star; everything is computed locally

**Date:** 2026-11-09
**Origin:** owner-initiated ("what should be the metrics to make this project transparent and successful, or to evaluate if it's working fine"). The assistant proposed the set and targets, and the owner approved them ("go ahead"). Replaces the "re-litigation rate" proposal.

## Decision
- **Everything is computed from local events,** shown on a Metrics screen and in a weekly digest. Nothing leaves the machine.
- **North star: repeat-catch rate.** Of the questions asked again, the share Phrone answered from an earlier decision instead of the owner deciding afresh. This is need B, measured directly.

| Group | Metric | Dogfood target (2–3 weeks) |
|---|---|---|
| Value | Repeat-catch rate | ≥ 70% |
| | Recall usefulness (accepted or marked useful, versus dismissed) | ≥ 80% |
| | Flags that led to a revision | ≥ 50% (R4) |
| | Decisions reused across hosts and projects | counted |
| Trust | Wrong "already decided" | ≤ 5% |
| | Assistant ideas credited to the owner | **0** (hard rule) |
| | Candidates accepted unedited | ≥ 70%, rising |
| Owner cost | Review minutes per week | ≤ 10, falling |
| | Items per review | ≤ 5 |
| Learning | Unedited-accept trend; L5 unlocks and revokes | up; no revoke storms |
| Health | Lost turns | **0** |
| | Owner-only share; sessions captured | shown |
| | Recall p95 / hook p99 | ≤ 150 ms / ≤ 50 ms |
| | LLM cost per week | shown in dollars |

**v1 passes** when the catch rate is ≥ 70%, wrong recalls are ≤ 5%, review takes ≤ 10 min per week, and there are zero misattributed origins.

## Consequences
- A metric event `metrics.computed` (weekly) is added, and the formal model §10 table is updated.
- The harness L5 (simulated owner) checks these targets before dogfooding.
