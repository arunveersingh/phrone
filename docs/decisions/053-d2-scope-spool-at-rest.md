# 053 — D2 scope: generic shim and spool; host checks move to D3; plain spool; no claude-mem reuse

**Date:** 2026-11-24
**Origin:** the owner, at the D2 spec step, choosing the recommended option on three questions the assistant put (session 6).
**Serves:** D2, D3; decisions 026, 033, 034, 040, 042 (backlog note on claude-mem), 051 §5 and §6.

## Context
- D1's spec (`specs/D1/requirements.md`, "Later items") gave D2 the shim, the spool and replay, and also two host-specific checks: the daemon checking each host's hook settings at start (051 §5), and the transcript cross-check that upgrades a spooled turn (051 §6, 026). Both need to know each host's hook format and where it passes a transcript, which is what D3's mapping files describe.
- A spooled turn holds the owner's words on disk until the daemon replays it; `turns.db` stores them encrypted.
- The backlog note on D2 (owner, 2026-11-09, decision 042) allowed reusing claude-mem's spool (Apache-2.0) only after re-evaluating it with the owner at the spec step.

## Decision
1. **Scope.** D2 builds the generic shim (`phrone turn`, host, session and project given as flags, the text on stdin), the spool and its replay. The hook-settings check, the transcript cross-check, installing hooks into a host's settings and `owner_only` detection move to D3. Until D3, a spooled turn stays `unverified`; it never becomes `human_observed` in D2 (051 §6 holds: nothing is upgraded without the check).
2. **Spool at rest.** One plain JSON file per turn, mode 0600, in a 0700 folder of the owner's user, deleted once the daemon has stored the turn. No encryption and no new dependency. The same words are in the host's own transcript, which the same-user agent can already read (threat model A1).
3. **No claude-mem reuse.** The spool is written from scratch, to decision 040 and threat T14; no licence or attribution work.

## Consequences
- D3's scope grows by the two checks, the hook install and `owner_only` detection; D3 states them as requirements.
- Threat model: T3's hook half and T14's cross-check half are verified by D3, not D2. T14's other half (spooled turns enter unverified) is verified by D2.
- A spool left on disk (daemon not started again) keeps plain text until replay; its folder mode is the only protection, as for the host's own transcript.
