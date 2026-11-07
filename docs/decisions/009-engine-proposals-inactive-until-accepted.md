# 009 — Engine-proposed principles are inactive until the owner accepts them

**Date:** 2026-11-07
**Origin:** owner-approved proposal ("yes")

## Context
The engine extracts candidate principles from past decisions. If they took effect immediately, the agent could start acting on rules the owner never saw.

## Decision
Engine proposals enter as `proposed`. `decide` and `predict` ignore them until the owner accepts them in the UI (or through an owner_ui token). No auto-accept in v0.

## Consequences
- Every principle the agent acts on has been seen and approved by a human.
- Principles screen needs a review queue for proposals; Pending questions may surface them.
- Principle schema gains a `status: proposed | active | retired` field (v0.2 change to `spec/decision-record-v0.md` §5.5).
- Shadow evaluation of proposals (scoring without acting) is still allowed and is how the UI shows "this would have predicted 9 of your last 10".
