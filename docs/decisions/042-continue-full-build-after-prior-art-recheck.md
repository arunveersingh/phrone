# 042 — Continue the original build plan after the prior-art recheck

**Date:** 2026-11-09
**Origin:** owner decision ("I would recommend continuing as per the original plan") after the prior-art recheck (`docs/research/2026-11-09-prior-art-recheck.md`).

## Context
- The recheck found the following:
  - **Capture is common.** claude-mem (Apache-2.0, ~115k stars) does hooks, a local worker and a spool.
  - **RoBrain is the closest product,** about 6 months ahead in shipping, but with no origin field, no questions, no `assumes` flags, no hard gate, no principles from evidence and no forget.
  - **Phrone's judgment model and integrity layer were not found elsewhere.**
- The assistant recommended a thin prototype first: prove the decision 037 metrics in 2–3 weeks of dogfooding before building the integrity infrastructure.

## Decision
- **Keep the backlog order as it is:** T6 → T9 → T4b → T8b → C1 → C2 → … No prototype milestone.
- **The owner's goals:** possibly a business in the long term, open source for reputation, and helping people develop better with AI.

## Consequences
- **C1 is ready again.**
- **Risk accepted by the owner:** a longer time before anything is usable, while RoBrain keeps shipping. The thin-prototype alternative stays documented in the research note.
- **Not adopted, and still open for the owner:**
  - borrowing claude-mem's spool mechanics (with attribution) in the D2 spec;
  - importers from claude-mem, projectmem and RoBrain;
  - moving E1 / C4 earlier.
