# C2 — Tasks
1. Tests first (a separate subagent): `core/tests/keys.rs` (R1), `core/tests/content.rs` (R2–R5). The harness positive-control test plan is in its report.
2. Implement `core/src/keys.rs` and the store additions, then the harness `CoreSut` and un-ignoring I6.
3. CI, then mutants on `keys.rs` / `store.rs`, then review, then merge.
