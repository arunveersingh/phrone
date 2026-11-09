# 040 — Capture: a lost turn is allowed only when storage fails, and is never silent

**Date:** 2026-11-09
**Origin:** backlog Y6 (simulator chaos). The assistant proposed the rule; the owner approved it ("Y6: okay").

## Context
- Harness spec §4 promised "zero lost turns" while also testing a full disk and a corrupt spool file.
- On a full disk nothing can be saved anywhere, so the promise could not be kept honestly.

## Decision
1. A turn may be lost only when:
   - the disk cannot store it (full or failing); or
   - its stored spool entry is damaged.
2. Every loss is counted and shown to the owner. A loss is never silent.
3. **Spool writes are atomic.** The hook writes a temporary file and renames it into the spool only when the write is complete. A crash therefore leaves either a whole turn or a leftover temp file, which the daemon reports at its next start.
4. **Damaged entries are set aside and kept, never deleted, and shown.** A forged entry and a damaged one can look alike (threat T14).
5. **Full disk:** the hook prints a one-line warning to the host and exits within its budget. It never blocks the agent. The daemon reports "capture failed at …" when it next runs.

## Consequences
- Harness §4 check changes from "zero lost turns" to "zero silent losses": every turn is replayed exactly once, or counted and shown as lost.
- The pending chaos checks in `tests/sim/` follow this rule when D1/D2 build the real daemon and hook.
