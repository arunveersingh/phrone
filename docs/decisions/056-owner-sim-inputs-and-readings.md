# 056 — Simulated owner (T9): starting review times, three readings of harness §6, G4 as T6d, T9 in the random-seed pass, tests stay in tests/owner/

**Date:** 2026-11-28
**Origin:** the owner, choosing the recommended option on the five points of Y19 the assistant put (session 7).
**Serves:** T9, T6d, X1; decision 037 (review minutes per week); `spec/test-harness-v0.md` §1, §6.

## Context
T9 (L5 simulated owner, merged 9aa5770) needed inputs and readings the assistant should not settle alone; the checks that depend on them stay `pending(owner Y19)`.

## Decision
1. **Review times.** Starting values for the simulated owner: accept 15 s, edit 60 s, reject 10 s, skip 3 s. They are the assistant's proposal, not measured. Measured medians replace them once dogfooding (X2) starts.
2. **Readings of harness §6, confirmed:**
   - skip wins over accept, edit and reject, and only synthetic sessions mark an item as low value (golden labels carry no value);
   - a skip means "not now": a skipped item may be shown again;
   - when the owner dismisses "already decided" because the recorded decision is an auto-confirm the gold labels call wrong, the re-ask counts as a wrong recall and as a missed repeat, not a caught one.
3. **G4 gets an item, T6d,** after T6c: re-asks in new wordings written by a model other than the extractor, 20% checked by the owner. It needs a second model, so it comes back to the owner for the spend cap.
4. **T9's seeded test joins the random-seed pass** of `scripts/ci.sh`. That file is protected, so the commit needs the owner trailer (item T9b).
5. **T9's tests stay in `tests/owner/`,** where the guard already protects assertions. Harness §1 is corrected: `evals/owner-sim/` is no longer named.

## Consequences
- T9c activates the review-time check with the values in point 1; the `pending(owner Y19)` tests for points 1 and 2 can become active then.
- Harness §1 layout lists `tests/owner/` for L5.
- The review-minutes target in decision 037 is checked against assumed times until X2; any report states that.
