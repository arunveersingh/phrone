# 063 — A pending write is honoured on global.db too

**Date:** 2026-12-08
**Origin:** E1a mutation run 2 (Y28). The assistant recommended A; the owner chose it.

## Context
- D1 (review L2, re-review N1) records each daemon write as `pending = 1` in `projects.toml` before it appends, and moves the head after. At the next start a store ahead by no more than its pending write is `Ok`. N1 limits this to the `turns.db` next to `projects.toml`: project stores sit in folders an agent can write, so a `pending` there could hide an event written behind the daemon.
- E1a writes candidates to `global.db` with the same wiring, but the registry ignores `pending` there. A daemon killed between a candidate append and the head save leaves `global.db` reported `Ahead { unrecorded: 1 }` at every start after: a false warning that never clears.

## Decision
1. The registry honours `pending` (still 0 or 1) on the entry of the `global.db` next to `projects.toml`, compared canonically, as on `turns.db`.
2. At start, `global.db` gets the same handling as `turns.db`: `Ok` past its recorded head means the daemon's own write, so the head moves on; a stale `pending` with the store at its recorded count is cleared (re-review N2a).
3. Project stores and any other entry stay as N1 left them: `pending` is ignored.

## Consequences
- The trust limit D1 accepted for `turns.db` (design, "pending trusts the daemon's own record") now also covers `global.db`. Both files are in Phrone's home folder; T2 anchoring is what closes it.
- A kill during extraction into a registered project store still leaves that store `Ahead { 1 }`. That case is accepted and documented in E1a's design.
- Review round 2, finding 5: canonical comparison means that if the owner makes `global.db` (or `turns.db`) a symlink or hard link to a store an agent can write, `pending` is honoured on that file. Only the owner can set that up; it is the same trust limit.
