# 074 — Anchor (D2a): no chain events, one read route, a stated limit

**Date:** 2026-12-23
**Origin:** the owner, answering Y47 Q1–Q3: "I am okay with your recommendations on open points" (A, A, A).
**Serves:** decision 069 (anchor: root-owned log + fingerprint), 026 (threat T2), decision-record-v0 §6.9, api-v0 §4.8; specs/D2a design §0.

## Decision
1. **No `anchor.published` events from the local helper (Q1 A).** The root-owned append-only log is the record. An event would move each store's head on every anchor and so trigger the next anchor 15 minutes later, forever. §6.9 stays for the remote anchor (069 §3) and any receipt-bearing anchor later.
2. **One read-only route `GET /v0/anchor` (Q2 A).** It returns the anchor state, the last acknowledged time and the check summary, and per store the id, head seq and fingerprint. With `?store=<id>&seq=<n>` it returns the fingerprint at that seq, or `no-event`. It is served on the ordinary socket: it reveals only hash prefixes the agent can compute anyway. It is added to api-v0 §4.8. `POST /v0/verify` stays unbuilt.
3. **A stated limit in threat-model T2 (Q3 A).** The phrone binaries are owned by the owner's user, so the agent can replace them with ones that report "ok". The root-owned log stays correct and world-readable; an independent check (a freshly built `phrone`, or the log's last line compared by eye with a fingerprint the owner noted) still detects a rewrite. The helper does not parse the stores as root. A root-side check may be a later item.

## Consequences
- D2a is ready: specs/D2a loses its draft status; tests can be written.
- The fingerprint into the key-backup folder (069 §2) waits for C2c (Y31): follow-up item D2c.
