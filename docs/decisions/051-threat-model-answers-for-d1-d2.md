# 051 — Threat model answers for the daemon and capture (Y8: Q1, Q2, Q4, Q8, Q9, Q11)

**Date:** 2026-11-23
**Origin:** the owner, answering Y8 for D1 and D2: "I am okay with your recommendations" (all six recommendations below, as proposed in the session).
**Serves:** `docs/security/threat-model.md` §3 (T1, T2, T3, T4, T8, T14, T17) and §7; decisions 009, 010, 026, 033, 034, 036.

## Context
D1 builds `phroned` (single writer, socket API subset, project registry, `global.db`); D2 builds the turn shim, the spool and replay. The threat model left six questions open that decide what those two items must enforce. Attacker A1, the same-user agent, can read any file the owner's user can read, call the socket, and drive a terminal; any defence that rests on a secret file or a TTY prompt does not stop it.

## Decision
1. **Owner channel (Q2, T4).** Owner-only operations (accepting or rejecting a proposal, forget, settings, and any other operation the API marks owner-only) are never accepted over the socket, from any caller. They come only through the UI over Tauri IPC, behind an OS check (Touch ID or the keychain prompt). D1 leaves them out of the socket; the socket refuses them with a named error. No owner token file.
2. **Loopback TCP and the UI (Q4, T8).** D1 builds no TCP listener. The UI uses Tauri IPC, not the socket. When TCP is built later (opt-in, decision 010), it requires a Host/Origin check, a per-request token, and refuses requests that come from a browser.
3. **Rate limit, replay, self-resolution (Q11, T17), in D1:**
   - a per-session cap on `human_observed` writes; writes over the cap become proposals, never dropped silently;
   - each write carries a per-connection sequence number; a duplicate turn id is refused;
   - a point opened and resolved by the same caller is recorded as self-asserted, never as human.
   The cap's value is set in D1's design with its reason.
4. **Planning of 026's mitigations (Q8, T1, T2).**
   - Peer-credential hook identity is built in D1 (D1 owns the socket): the daemon reads the caller's uid and pid and checks the caller's binary hash.
   - Anchoring becomes a new backlog item after D2: the head hash is written periodically to a place the agent cannot rewrite unnoticed. Where that place is will be its own small owner question when that item is specified.
5. **Detecting removed hooks and swapped stores (Q1, T3).** Detection and a warning to the owner; nothing is blocked.
   - D1: the project registry records each store's id and head; a store whose id or head does not match is reported.
   - D2 (which installs the hooks): at start, the daemon checks the host's hook settings and the shim's binary hash, and reports a mismatch.
6. **Spooled turns (Q9, T14), in D2.** A spooled turn enters as unverified. It becomes `human_observed` only after the transcript cross-check passes (decision 026). The spool is not signed: any key the shim holds, the agent can read.

## Consequences
- Threat model: T4, T8, T17 become decided (051), verified by D1; T1's peer-credential half is planned in D1; T3 decided, verified by D1 (store) and D2 (hooks); T14 decided, verified by D2; T2 stays open until the anchoring item is specified, but now has an item.
- Before the UI exists, no owner-only operation can be performed through the daemon at all. Tests of those operations go through the core library (embedded mode, self-asserted per decision 026) or wait for the UI.
- D1's scope grows by peer credentials, the rate cap, sequence numbers, the self-resolution rule and the store check. D1's spec states each as a requirement with tests.
- Remaining Y8 questions: Q3 (before E1), Q6 (before M1), Q10 (not yet scheduled).
