# C4c — Design

## Event shape
- `Event::Step { id, n: 8 }` keeps its meaning, a forget. Existing tests and the forget rows are unchanged.
- New variant `Event::Delete { id, level: DeleteLevel }`, with `DeleteLevel::{Exclude, Retract}`. It is the same machine row (Decision #8 → Deleted) with a level that does not forget.

  Why a variant rather than a field on `Step`: `Step` is built in about 65 places, and only Decision #8 has levels.

## Model (`harness/src/gen.rs`)
- `Object` gains `pub forgotten: bool`. It is set by every forget (Step #8, the R3 forget included). Wording #3 keeps using the Forgotten state.
- `apply(Step { id, n: 8 })` on a Decision:
  - from Deleted and not forgotten: the R3 rule, applied before the table lookup. Clock +1, `forgotten = true`, clear the decision's flags, no propagation, `derive`.
  - from Deleted and forgotten: refused ("already forgotten").
  - otherwise: the table, as today, with `forgotten = true`.
- `apply(Delete { id, level })`:
  - The object must be a Decision in Active, NeedsReview or Superseded. Otherwise refused, and the state is unchanged.
  - Table transition #8 → Deleted. Clear the decision's flags, then propagate (a change), then `derive`, the same order as Step #8.
- `derive`: `gone` = a Forgotten wording or a forgotten decision (was: any Deleted decision).
- `forgotten_plaintexts`: Forgotten wordings, Content gone links, and forgotten decisions (was: any Deleted).
- New `kept_deleted_plaintexts()`: Deleted decisions that are not forgotten (R6).
- Generator `pick`:
  - When the drawn step is Decision #8 from Active, NeedsReview or Superseded, a separate draw bit `(c >> 16) % 3` picks forget (Step #8), exclude or retract (Delete). It is independent of the `c % RARE_FORGET` and `c / RARE_FORGET` weights.
  - A Deleted decision that is not forgotten offers 8 as a step candidate (R3).

## `CoreSut`
`Delete` → `Write::DecisionExcluded` / `DecisionRetracted`. Step #8 → `DecisionForgotten`, unchanged; the core accepts it on an excluded Deleted decision (R18). No plaintext is written by a Delete.

## Tests that read events (`tests/properties`)
- `generator.rs`:
  - `transitions_of` and `rows_of`: `Delete` is the row (Decision, 8). An R3 forget (Step #8 on a Deleted decision) is no row: the decision's state does not change, so it is skipped.
  - The draw-kind check: `Delete` counts as Decision #8.
- `invariants.rs`:
  - `probe` gains `Delete` on any id with either level (R5, R16b).
  - The I6 property also asserts `kept_deleted_plaintexts()` are found (R6).
- New fixed-seed coverage test for R7, and unit tests for R2–R4 on the model, written first.

## Risks
- **Fixed-seed weights shift.** Some #8 draws become Deletes, so the forget rows are drawn less often. The C3 R17 / R21 row-coverage test and the C4 flag weights may need their counts re-measured. Measure; do not tune silently. Any count change is written here.
- **A model bug could hide a core bug.** The model's R2–R4 rules are pinned by unit tests on the model alone, and the core rules by C3's hand-written core tests. Agreement between the two is the property.

## Measured (2026-12-20)
- **Tests first** (b323b0d), on the skeleton (Delete refused, no forgotten flag): the 6 model tests and the core test failed for the stated reasons (the skeleton's refusal, `forgotten` never set, no level drawn).
- **The core agrees with the model** on every new draw without a core change:
  - the C3 and C4 agreement properties, flags included (C4 R19);
  - R16b with Delete probes;
  - the hand-written R5 sequence (both levels).
- **Two corrections while implementing:**
  - **My own R3 test** assumed a link confirmed to a Superseded decision stays Confirmed. It derives to History at once (Link #4), so the dependent is not flagged. The test now re-confirms only when the dependent was flagged, and still asserts the link goes to Content gone.
  - **`invariants.rs` `is_change`** (the I7 property's reading of C4 R1) counted a forget of a Deleted decision as a change, against C4 Q4 / decision 049. It did not count Delete as a change, against C4 R1. Both were brought in line with the approved text: Q4 removes a case, and C4 R1 adds Delete, which makes the check stricter. I7 failed on the first and passes now.
- **Fixed-seed counts** (`c4c_r7`, `events_c4`, 64 × 256):

  | Level | from Active | from Needs review | from Superseded | from Proposed | from Rejected |
  |---|---|---|---|---|---|
  | Exclude | 8 | 2 | 4 | — | — |
  | Retract | 8 | 3 | 12 | — | — |
  | Forget | 9 | 1 | 9 | 12 | 6 |

  - 12 forgets of an excluded or retracted decision.
  - 1,291 event steps with a kept Confirmed or History link to one.
  - The existing fixed-seed row and transition coverage tests (C3 R17 / R21, C4 R20, T5 R12) still pass unchanged, with no weight retuned.
- **Random seed:** 3 runs of generator, invariants and sim_chaos with `PHRONE_PROPTEST_RANDOM=1`, all green.

## Review (independent, on b99e049)
- No confirmed defect. The model and core match on every level and state, and no test was weakened.
- **Low 1** (fixed): the R3 forget was drawn the first time an excluded or retracted decision was picked, so kept-link states were short-lived. It is now weighted like the forget rows (`c % RARE_FORGET == 0`). At the fixed seed:
  - forgets of an excluded or retracted decision went from 12 to 3;
  - kept-link event steps went from 1,291 to 1,658;
  - every other count changed by at most 2.
- **Low 2** (fixed): the R6 kept-text check now also runs right after every exclude or retract, not only at sampled points.
- **Nits** (fixed): two comments still said the model has no Deleted → Deleted forget.
- **CI run 1** failed only `guard`. b99e049 had changed the message of an assertion in my own new C4c test, and guard rule R3 counts any removed assertion line. I rebuilt the branch (local, never pushed) so that line is unchanged, with a comment beside it. No owner trailer was written. Guard: 0 violations.
- While testing, `adapters_owner_only` (S15, T9d load flake) failed once in a full harness run. It passed alone and in a `--no-fail-fast` run (656 passed).
