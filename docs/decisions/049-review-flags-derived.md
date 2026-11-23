# 049 — Review flags are derived; when facts go unused; what ends a flag

**Date:** 2026-11-23
**Origin:** the owner's answers to C4's spec questions Q1–Q4 (`specs/C4/requirements.md` §9), all four recommendations.

## Decision
1. **Flags are derived state.** A needs-review flag is computed by the fold and rebuilt by replay, with no `review.flagged` event (decision 043 rule 1). Record spec §7 "replay emits `review.flagged`" is read as "replay derives the flag". `review.flagged` / `review.cleared` stay reserved and refused by the ledger.
2. **A fact becomes Unused (Fact #6) only after it loses its last active decision.** A hand-added fact that no decision uses yet stays Current and can be revised. Decision 031's "unused facts" list is a view and may also show such facts.
3. **A flag ends when the owner re-confirms, revises, reverses or deletes the decision (Decision #5–#8).** Never by Phrone or a derived step. This replaces C3 §8b point 11 (a flag stays forever).
4. **Forgetting an already excluded or retracted decision is not a change.** It raises no new flags; the exclusion already did.

## Consequences
- No new event kinds and no new crash window in C4.
- The pending I7 test and the reference model change (flags can end); those test changes need the owner trailer at C4's merge.
