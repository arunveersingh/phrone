# 046 — Forget reaches every decision state; named partners must be live

**Date:** 2026-11-22
**Origin:** backlog Y23 (C3 independent review, findings 1 and 7). The owner accepted both recommendations ("for y23: I am fine with recommendations").

## Context
- In the approved Decision machine (formal model §5, page §16, `tests/models/mod.rs`), step #8 "you delete" starts only from Active, Needs review and Superseded. Exclude, retract and forget are three levels of that one step (decision 043).
- So a decision that was only proposed, was rejected, or was excluded or retracted first could never be forgotten. Its text, and the basis quotes of its links, stayed readable for ever. That works against decision 005 (you can always forget).
- The C3 review also found that a decision could be superseded by a rejected decision, a question merged into a rejected question, two questions merged into each other (no canonical question left), and that recall answered for a rejected question.

## Decision
1. **Forget from every decision state.**
   - `decision.forgotten` (#8, forget level) is accepted from Proposed, Active, Needs review, Rejected, Superseded and Deleted.
   - From Deleted it is accepted only when the decision was excluded or retracted, not yet forgotten. A decision is forgotten once.
   - Exclude and retract keep their paths (from Active, Needs review and Superseded only).
   - This adds two rows to the approved machine: #8 Proposed → Deleted and #8 Rejected → Deleted. Forgetting an excluded or retracted decision keeps the state Deleted.
2. **Named partners must be live.**
   - `decision.superseded` may not name a Rejected or Deleted decision.
   - `question.merged` may not name a Rejected question, and may not close a cycle of merges.
   - Recall of a Rejected or Merged question returns nothing.

## Consequences
- C3 builds both, test-first, before it merges. The reference model gains the two rows; changed test assertions carry the owner trailer at the merge.
- Option B (forget as a step of its own, apart from exclude and retract) was not taken; decision 043's kinds stay as they are.
- Page §16 of the plan page shows the new forget arrows.
