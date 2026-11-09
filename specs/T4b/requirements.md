# T4b — Requirements

**Serves:**
- the owner's answers to Y4 (2026-11-09), recorded in `specs/T4/design.md` § "Owner answers Y4";
- formal-model §5 (lifecycles, human gate G6) and §6 (Flag: what counts as a change);
- page §16 (`PLAN-visualization-for-human.html`, object lifecycles);
- decisions 009 (proposals inactive until accepted), 030 §2 (`supersedes` / `reverses`) and 031 (bounded facts).

## User-visible behaviour

**R1, Decision #7 from Needs review.**
- The Decision machine has a transition #7 (actor `You`) from `NeedsReview` to `Superseded`, in addition to the existing #7 from `Active`.
- WHEN a decision under review is reversed ("change your mind") THEN it becomes Superseded.
- #6 stays as it is: from Active and from NeedsReview.

**R2, a principle the owner writes starts Active.**
- The Principle machine's initial states are `{Proposed, Active}`. Active is reached only through #2 (`You`, ∅→Active).
- The owner can still retire it (#8) or revise it (#7).
- G6 still holds: without `You` / `YouDelete` transitions, no path leads from ∅ to Active.

**R3, a fact's old value is history, not a state.**
- The Fact machine's states are `{Proposed, Current, Unused, Withdrawn, Rejected}`.
- `OldValue` is no longer listed. #5 (`World`, Current→Current) keeps the old value as a history record. The comment says so.

**R4, what counts as a change for flags (confirmed reading, no behaviour change).**
- WHEN a decision is deleted (#8) THEN decisions that assume it through confirmed links are flagged.
- WHEN a fact goes Current→Unused (#6) or Unused→Current (#7) THEN nothing is flagged.
- Both are checked by tests.

**R5, the tables agree.**
- `tests/models/mod.rs`, the expected table in `tests/properties/lifecycle.rs`, the transition table in `specs/T4/design.md` and the page §16 text describe the same machines.
- On the page, #6 and #7 say they apply from Active or Needs review, Principle #2 says it starts Active, and Fact "Old value" is described as history.

**R6, no regressions.**
- `scripts/ci.sh` is green, including the coverage gate (every transition still tagged) and R12 (the generator exercises every numbered transition).

## Out of scope
- The core propagator (C4).
- Redrawing the SVG arrows on the page. The text list is authoritative; the arrow for #7 from Needs review is a follow-up.
