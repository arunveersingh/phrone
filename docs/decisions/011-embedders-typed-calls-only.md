# 011 — Embedders use typed calls only; raw events only for a short-lived importer role

**Date:** 2026-11-07
**Origin:** owner-approved proposal (approved 010–013 in one reply)

## Context
The API offers both typed calls (`decisions.open`, `decide`, `resolve`, …) and raw `events.emit`. Raw access gives flexibility but lets clients write records that are well-formed but meaningless or out of order.

## Decision
- `adapter` and `embedder` tokens get **typed calls only**.
- Raw `events.emit` is available only to a new **`importer`** role: issued from the UI, short-lived, used for import, migration and replay tooling.
- Both paths go through **one validator** in the core: schema validation, core-owned header fields, provenance ceiling from the token, allowed event kinds per role, cross-event checks (resolve needs an open point, action needs a prior prediction), idempotency keys.

## Consequences
- The core can change event shapes inside v0 without breaking embedders.
- New surfaces that typed calls can't express get new typed calls, not raw access.
- Imported bundles are verified (chain, digests, signatures) before acceptance.
