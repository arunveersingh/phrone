# C4b — Requirements: flag paths stored as parent links, rebuilt on read

**Tier 1** (core objects; the propagator is named by the threat model's integrity claims and by CLAUDE.md's tier-1 list): every gate, mutation run included.

**Serves:** specs/C4 R4, R5, R14 (what a flag records and how it is read; unchanged) and specs/C4 design "Cost", known limit 2 (review finding 2): every flag stores its full path, so a chain of depth n stores about n²/2 ids (a 2,000 chain about 2 M; a 10k chain about 50 M). Decision 049 (flags are derived state of the fold, rebuilt by replay; no event). No new decision: C4's design already names the fix ("store each flag's parent link and rebuild the path on read").

## User-visible behaviour
- **R1, same answers.** For every history, `Ledger::flags()` returns exactly what it returns today: the same flags (decision, cause, seq), in the same order (C4 R14), each with the same path (C4 R5: the first path the BFS finds, flagged decision first, cause last). The ledger's snapshot of flags (`ledger.rs`, `[decision, cause, seq, path]`) is unchanged, so replay and any stored comparison agree.
- **R2, linear storage.** WHEN a change propagates THEN the fold stores, for that change, at most one parent id per decision on a path of a flag it raised (review L1: not every decision the search reached), and each new flag stores no path: storage for one propagation is O(reached decisions), not O(reached × depth). A chain of depth n stores O(n) ids, not about n²/2.
- **R3, nothing kept for gone flags.** WHEN every flag raised by a change has been cleared (C4: the flagged decision moves on, `flags.retain`) THEN the parent map kept for that change is dropped too; storage does not grow with history alone.
- **R4, the path still reflects the time of the change.** A flag kept under C4 R4 (same decision and cause, raised earlier) keeps the path of the change that raised it, not of a later change with the same cause.

## Out of scope
- The BFS itself (order, links taken, R4 dedup): unchanged.
- The S20 budgets and any read-time cost target: reading a path costs O(path length), as building it did.
