# 075 — Anchor (D2a): a store swapped in under a new id is a stated limit; role tags follow in D2d

**Date:** 2026-12-28
**Origin:** the owner, answering Y49 (review finding H1 on D2a): "okay with your recommendation" (option A).
**Serves:** decisions 069 and 074, threat-model T2; specs/D2a design §8 (H1).

## Context
The store id is a plain meta row, not part of the hash chain. An agent with the owner's uid can build a fresh store (new id) with rewritten history, put it in place of global.db, turns.db or a project db, and update `projects.toml`. The old anchor entries then name an id the daemon no longer has open, so R14 counts them as `other_stores` (not flagged) and the state reads `ok`. In-place rewrites that keep the id are detected.

## Decision
1. **D2a merges with this gap stated** in threat-model T2 (not "open" any more). `phrone anchor` already shows how many log entries belong to stores that are not open; the owner's noted fingerprint (`phrone anchor verify`) still shows a swap.
2. **Follow-up item D2d:** the anchor line gains a role (global, turns, or a hash of the project path), a new line version; the daemon flags `replaced` when the newest entry for a role names a different store id than the open one; `phrone anchor` lists the anchored store ids that are not open. Clearing `replaced` after a legitimate replacement (restoring a backup, re-creating a project) is an owner action and waits for R1a's owner route.

## Consequences
- D2a's merge is no longer blocked by Y49.
- Option B (role tags inside D2a) and C (no follow-up) are not taken.
