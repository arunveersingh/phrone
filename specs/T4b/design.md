# T4b — Design

## Changes
- `tests/models/mod.rs`:
  - DECISION: add `t(7, "NeedsReview", "Superseded", You)`.
  - PRINCIPLE: `initial: &["Proposed", "Active"]`.
  - FACT: drop `"OldValue"` from `states`, and update the comment (history record kept by #5).
- `tests/properties/lifecycle.rs`: the test author updates the expected copy of the table (R1–R3) and adds tests for R1, R2 and R4.
- `specs/T4/design.md`: update the transition table lines for Decision, Principle and Fact, and mark the change reading as confirmed (R4).
- `PLAN-visualization-for-human.html` §16: text items only (R5).

## Why it is safe
- `ModelState` (gen.rs) takes transitions from the table, so the generator can now pick Decision #7 from NeedsReview.
- `is_change` matches on `n` (Decision 6..=8, Fact 5|8|9), so R4 needs no code change.
- The I4 guard covers transitions into Active / NeedsReview only, so Superseded is unaffected.
- Coverage ids are `<Kind>#<n>`, so the universe does not change.

## Failure modes
- The expected table and the model drift apart. R1 in lifecycle.rs compares them exactly.
- A Phrone path to Active appears for Principle. The G6 test catches it.

## Tests that prove it
- lifecycle.rs: exact table (R1–R3), G6, a named test for Decision #7 from NeedsReview, a named test for the Principle initial states, and Fact states without OldValue.
- gen.rs model tests or invariants: R4, delete flags dependents and Unused does not.

## After review
- **Page Fact diagram:** the "Old value" box is now labelled "Value history" (in italics, as a record) and the aria-label is fixed. The arrow for Decision #7 from Needs review is still a follow-up (text is authoritative).
- **Added `t4b_r1_decision_7_from_needs_review_flags_dependents` model test:** a decision under review is reversed (#4 then #7), and its dependents are flagged. It guards a future `is_change` that might look at the source state.
- **Gate 2 note:** the R4 tests pass on main by design. They confirm an existing reading (no behaviour change) and are regression guards.
- **For C4:** the model allows Fact #6 (Current→Unused) while an active decision still assumes the fact. The page says #6 means "no active decision rests on it". Enforcing that belongs to the core propagator (C4).

## Mutation testing
- `tests/models/mod.rs`: 30 mutants. 24 caught, 3 unviable, 3 timeouts, 0 missed.
- The timeouts are infinite loops in `reachable_without_you` (`&&`→`||` twice, `+=`→`*=`), so they count as caught.
- The table changes themselves are data, which cargo-mutants does not mutate. The exact-table tests in `lifecycle.rs` cover them.
