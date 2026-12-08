# T9c — Requirements

**Serves:** decision 056 §1 (starting review times), §2 (the three readings, confirmed), §3 (G4 is T6d); decision 037 (owner cost: review minutes per week, ≤ 10, falling); `spec/test-harness-v0.md` §6 (L5 check "review minutes per week"); specs/T9 R12, R13, R16. No scenario or invariant changes.

**Tier 2** (harness, decision 048): spec with sources, tests first by the implementer, `scripts/ci.sh` green, one independent review, gates 6 and 7.

## User-visible behaviour

- **R1, review times.** `ReviewTimes { accept, edit, reject, skip }` holds the seconds per action. `ReviewTimes::ASSUMED` is the decision 056 §1 starting set: accept 15 s, edit 60 s, reject 10 s, skip 3 s. `seconds(action)` returns the value for one action. The values are assumed, not measured: X2's measured medians replace them by passing another `ReviewTimes`, so no caller hard-codes the numbers.
- **R2, load per week.** `review_load(plan, timeline, times)` returns one `WeekLoad { week, seconds }` per plan week, in plan order. `seconds` is the sum of `times.seconds(action)` over that week's `Reviewed` entries, with every action and audits included (an audit is a review: the same rule as `WeekMetrics::reviewed`, specs/T9 R12). Entries whose week is not in the plan are ignored. `Asked` entries (a recall the owner accepts or dismisses) and engine events cost nothing: decision 056 gives times for the four review actions only.
- **R3, minutes.** `WeekLoad::minutes()` is `seconds / 60` as `f64`, with no rounding.
- **R4, report says "assumed".** `review_report(load, times)` returns one line per week (`week <n>: <m.m> min`) and, whenever `times == ReviewTimes::ASSUMED`, a line stating that the times are assumed (decision 056 §1), not measured. Decision 056's consequences require that any report says so.
- **R5, the pending test becomes active.** `r16_review_minutes_per_week` (tests/owner/pending.rs) loses its `#[ignore]` and checks R1–R4 on the reference target: in the one clean category plan of T9 R13, weeks 1–3 each cost 20 × 15 s = 300 s (5.0 min), and every later week costs less than week 3. The 037 bar (≤ 10 min, falling through L1–L3) is not asserted: the reference target does not learn, and the bars are X2's (T9 out of scope, unchanged).
- **R6, the G4 test's blocker.** `r16_re_asks_in_new_wordings_from_g4` stays pending, with reason `pending(T6d golden set G4)` instead of `pending(owner Y19)`, since Y19 is answered and G4 is item T6d (decision 056 §3).
- **R7, readings confirmed.** The three `Reading, Y19 (2)` notes in specs/T9/requirements.md are marked "confirmed by decision 056 §2". No behaviour changes: T9 already implements them, and its tests already pin them (policy.rs skip wins; run.rs skipped audit shown again; recall of an auto-confirm the gold labels call wrong).

## Out of scope
- The 037 bars and the "falling" trend (X2, L1).
- Time for recall prompts and for typed confirmation (decision 057 §1): no time is decided for them.
- Measured times (X2).
