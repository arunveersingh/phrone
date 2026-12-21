# 073 — Registry: keep two saves per turn (D1c) and no cached own-store names (D1d)

**Date:** 2026-12-21
**Origin:** the owner, answering Y38 (option B) and Y39 (option A): "aligned with your recommendations".
**Serves:** decision 026 (same-user agent), threat model (D1 re-review N1); specs/D1 R22 and review L2.

## Decision
1. **D1c (Y38, B).** Each turn keeps its two `projects.toml` saves: `pending=1` before the append, the head after. Keeping `pending=1` armed while the daemon runs is not done: it would let an agent kill the daemon, append one chain-valid event, and have it accepted silently as the daemon's own. R22's p99 of 22 ms is under the 50 ms budget.
2. **D1d (Y39, A).** `Registry::is_daemon_own` keeps canonicalizing the path and the own-store names on every call. Caching them at load would change behaviour when `turns.db` or `global.db` is created, removed or replaced by a link after load, for a saving of microseconds on a turn of about 20 ms.

## Consequences
- D1c and D1d are closed without a code change.
- If the turn budget comes under pressure later, D1c's measurement (option C: one save stubbed out, owner-run R22) is the first step before reopening it.
- Owner task still open, not blocking (from Y39): on a signed release `phroned`, check that another program reading its Keychain item gets a macOS prompt (threat T11, C2b R6 follow-up).
