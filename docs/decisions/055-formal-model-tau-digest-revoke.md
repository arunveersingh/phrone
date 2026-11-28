# 055 — Formal model: τ = 0.7; digest-seen auto-confirms are learning evidence; a revoke sends unaudited auto-confirms back to review

**Date:** 2026-11-28
**Origin:** the owner, choosing the recommended option A on the three points of Y18 the assistant put (found while building T9; session 7).
**Serves:** L1, X1, T9; scenario S16; invariants I5, I9; decision 032 §3; formal model §9, §11, §12, §13.

## Context
1. **Principle bar.** Formal model §9 proposes a principle when the 5th percentile of Beta(k+1, m+1) is above τ, "for example τ = 0.8", and says 12 of 13 agreeing decisions are enough. Computed exactly, 12 for and 1 against gives 0.703, so at 0.8 nothing is proposed and the protected scenario S16 would fail.
2. **Digest.** Decision 032 §3 lets an auto-confirmed decision count as learning evidence after a random audit or after the owner saw it in the weekly digest without objecting. I9 and harness §6 say "no unaudited auto-confirm", which leaves the digest out.
3. **Revoke.** I5 requires an active auto-confirmed decision to sit inside an *unrevoked* `autonomy.earned` window; decision 032 only says the category goes back to asking the owner.

## Decision
1. **τ = 0.7.** A principle is proposed when Q₀.₀₅(Beta(k+1, m+1)) > 0.7. S16 holds as written: 12 of 13 gives 0.703 and passes; 3 of 3 gives 0.473 and fails. No protected file changes.
2. **Decision 032 §3 stands.** Learning inputs are owner-reviewed events: `human_explicit` events, audited auto-confirms, and auto-confirms the owner saw in a weekly digest without objecting. I9 and harness §6 are reworded to say so.
3. **I5 read literally.** When a category's autonomy is revoked, its auto-confirmed decisions that were not yet audited or digest-seen stop being active and go back to the owner's review queue: the precision that justified them has failed.

## Consequences
- Formal model §9 states τ = 0.7 (no longer "for example"); §11 I9, §12 and harness §6 name the digest. I5's text is unchanged.
- When L1 adds τ to `evals/thresholds.toml` (protected), that commit needs the owner trailer.
- X1 must define the event that records "seen in the digest without objecting", so a verifier can check I9 from the ledger.
- T9 models reading B for the revoke and marks it as a reading; X1 builds rule 3 and T9's model follows it then.
- Not a choice, recorded for the owner: the L5 unlock (Q₀.₀₅ ≥ 0.95 and at least 50 reviews) needs 58 unedited accepts with none edited or rejected, 91 with 1, 121 with 2. One failed audit right after an unlock at 58 drops the bound to 0.923 and revokes.
