# 064 — Extraction leaves out a turn it cannot read, and counts it

**Date:** 2026-12-08
**Origin:** E1a review round 2, finding 1. The assistant recommended "skip and count"; the owner chose it.

## Context
Extraction reads every live turn of `turns.db` in one pass (E1a review finding 3). One turn event it cannot read (a body without its fields, content that fails to decrypt, content with no text) made the whole pass fail, so every `POST /v0/extract` answered 500 until the store was repaired by hand.

## Decision
1. An unreadable turn event is left out, as a forgotten one is (E1a R14), and the other sessions are extracted. A store that cannot be listed at all still fails the run.
2. The daemon logs the sequence numbers it left out, and health's `extract` block gains `unreadable_turns`: the number left out by the last run (not a running total: every run reads the same events again).
3. `TurnLog::turns()` (every turn) still fails on such an event; only the extraction read skips it.

## Consequences
- A turn left out this way may hold the owner's reply to a proposal, so that proposal can end up `assistant_only` when 30 minutes have passed. Health shows the count, so it is not silent (decision 040).
- E1a R14 and R16 change; `spec/api-v0.md` is unchanged (health is not in §4.11).
