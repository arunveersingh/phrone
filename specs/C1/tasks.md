# C1 — Tasks
1. Tests first (a separate subagent that sees only this spec): `core/tests/*.rs` for R1–R7, and the harness adapter test plan for R8. All fail or do not compile until implemented.
2. Implement `core` (pick the JCS crate by the vectors), then the harness adapter, then un-ignore I1 and I8.
3. `scripts/ci.sh` (fixed and random seeds), then mutants on `core/src/*`, then review, then merge.
