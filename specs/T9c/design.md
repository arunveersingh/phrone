# T9c — Design

## Modules and interfaces
All in `harness/src/owner.rs`, next to `metrics` (section "metrics"):

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReviewTimes { pub accept: u64, pub edit: u64, pub reject: u64, pub skip: u64 }
impl ReviewTimes {
    /// Decision 056 §1: assumed, not measured.
    pub const ASSUMED: ReviewTimes = ReviewTimes { accept: 15, edit: 60, reject: 10, skip: 3 };
    pub fn seconds(&self, action: Action) -> u64;
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WeekLoad { pub week: usize, pub seconds: u64 }
impl WeekLoad { pub fn minutes(&self) -> f64; }
pub fn review_load(plan: &Plan, timeline: &[Entry], times: &ReviewTimes) -> Vec<WeekLoad>;
pub fn review_report(load: &[WeekLoad], times: &ReviewTimes) -> String;
```

`WeekMetrics` is not changed: tests build it with struct literals, and a new field would touch T9's tests for no gain. `review_load` walks the timeline the same way `metrics` counts `reviewed` (same week lookup, same filter), so `review_load` seconds = Σ over the week's reviews of the action's time.

Report format, one line each: `week 3: 5.0 min`, then (when the times are `ASSUMED`) `review times are assumed (decision 056 §1: accept 15 s, edit 60 s, reject 10 s, skip 3 s), not measured`. Minutes are printed with one decimal.

## Data (tables / events touched)
None. Pure functions over the plan and timeline.

## Failure modes and how they are handled
- Week not in the plan: ignored, as in `metrics`.
- Overflow: `u64` seconds; a plan would need more than 10^17 reviews. Not handled further.

## Tests that prove it (test name → requirement)
- `tests/owner/run.rs`:
  - `t9c_assumed_review_times_are_decision_056` → R1
  - `t9c_review_load_sums_each_action_per_week` (hand-built timeline: one of each action, an audit, an ask, an engine event, a week outside the plan) → R2, R3
  - `t9c_review_load_with_other_times` (measured-style times give other seconds) → R1, R2
  - `t9c_report_says_assumed_only_for_assumed_times` → R4
- `tests/owner/pending.rs`: `r16_review_minutes_per_week` active → R5; G4 reason → R6.
- `t9c_review_load_catches_any_swap_of_two_times`, `t9c_report_rounds_to_one_decimal_and_pins_the_assumed_line` → R2, R4 (review findings L1–L3).
- Negative control: the hand-built test fails if audits, asks or out-of-plan weeks are counted wrongly; the swap test holds 1, 2, 3 and 4 reviews of the four actions, so swapping any two actions' times changes the sum (checked by swapping accept and skip in the code: the test fails).

## Review (independent, 2026-12-08)
No high or medium finding. L1 (one of each action could not catch a swap of two times), L2 (99 s sits on a rounding tie) and L3 (the assumed line was not pinned whole) are answered by two added tests. The existing assertions are kept as they are: changing an assertion line counts as removing one under the guard (R3), which needs the owner. L4 (a set of times other than `ASSUMED` that is still not measured gets no caveat) is R4 as written: only X2 passes other times, and they are measured.
