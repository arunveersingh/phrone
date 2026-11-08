# 032 — Phrone learns from every review; approval gives way to earned autonomy

**Date:** 2026-11-08
**Origin:** owner-initiated question ("why this system is relying on human approval to become smart… no self improving logic?"). The assistant proposed the design and the owner approved it ("update").

## Context
- Reviews were used only to record truth. Every confirm, edit and reject is a labelled example that nothing learned from.
- The owner is the only ground truth. Outcomes are slow and noisy, and learning from the system's own output drifts (Exp 2b, decision 023).

## Decision
1. **Learning loops.** They learn only from the owner's reactions, never from Phrone's own unconfirmed output.

| Loop | Learns from | Improves | When |
|---|---|---|---|
| L1 Extractor | owner edits and rejects | candidates accepted without edits | v1 |
| L2 Merging and recall | accepted or rejected merges; dismissed "still true?" prompts | thresholds for "same question" and for showing a prompt | v1 |
| L3 Review ranking | skipped items | order and size of the review queue | v1 |
| L4 Principle discovery | confirmed decisions | principle proposals (formal model §9) | v1 |
| L5 Earned autonomy | measured precision per category | auto-confirming decisions | after v1, once data exists |

2. **Earned auto-confirm (L5):**
   - **Unlock:** for one category, the lower bound of the precision of unedited acceptances is ≥ 0.95, over at least 50 reviewed items.
   - **Each auto-confirm** is marked with provenance `engine_auto_confirmed`, can be undone, and appears in a weekly digest.
   - **Audit:** 5% are still sent to the owner at random.
   - **Revoke:** when measured precision drops below the bar, the category goes back to asking the owner.
   - **Owner control:** the owner can switch off one category or the whole of L5.
3. **What never improves itself:**
   - Principles still need the owner's yes (decision 009 unchanged).
   - Past decisions are never changed.
   - Phrone never trains on its own unconfirmed output.
   - A category never moves to auto-confirm without the measured evidence.
   - An auto-confirmed decision becomes evidence for learning only after a random audit, or after the owner has seen it in the digest without objecting.

## Consequences
- **Schema:**
  - New provenance `engine_auto_confirmed`. It ranks below every human value and is not admissible until audited or seen in the digest.
  - New events `learning.updated`, `autonomy.earned` and `autonomy.revoked`.
- **Formal model:** new §13 with the unlock rule. Invariant I5 now reads: a human event, **or** an auto-confirm under an unrevoked `autonomy.earned`.
- **Metrics:** review minutes per week should fall over time; edit rate per loop is tracked.
- **Scope (028):** L5 auto-confirms ledger entries only. It never acts on the owner's behalf, and the act/ask engine stays deferred.
