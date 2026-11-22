# 043 — Event kinds: one named kind per lifecycle step; derived steps have no event

**Date:** 2026-11-11
**Origin:** backlog Y14. The record spec's event kinds predate decision 028 and the lifecycle tables. The owner chose option A (one named kind per step) and approved the drafted table ("I am okay with your recommendation").

## Decision
1. **Steps that you take, or that Phrone proposes, are events.**
   - Steps that are only consequences of other events are **derived** by replay and have no event of their own.
   - A `World` step is an event when someone records the change, for example a revised fact.
2. **Every event body carries `object_id` and `transition`** (the lifecycle number), so replay checks each event against the machine.
3. **The vocabulary is the table in `specs/C3/event-kinds-draft.md`:**
   - 20 new kinds;
   - 16 existing kinds kept;
   - 10 derived steps.
   (Corrected 2026-11-22, owner answer to Y22: the totals first said 14 and 12; the table rows, which are authoritative, hold 16 and 10.)
4. **New kinds**, by object:
   - **Decision:** `decision.proposed`, `decision.confirmed`, `decision.rejected`, `decision.reconfirmed`, `decision.superseded`, `decision.reversed`.
   - **Question:** `question.confirmed`, `question.merged`, `question.rejected`, `question.asked_again`.
   - **Wording:** `wording.captured`, `wording.forgotten`.
   - **Fact:** `fact.confirmed`, `fact.rejected`, `fact.removed`.
   - **Principle:** `principle.accepted`, `principle.rejected`, `principle.reconfirmed`.
   - **Compiled file:** `artifacts.previewed`, `artifacts.drift_detected`.

## Consequences
- The record spec §6 gains the table (C3).
- C3 builds Decision, Question, Wording, Fact and Link. Principle, compiled file and review flag follow with their own items.
