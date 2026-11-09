# T4b — Tasks
1. Tests first (a separate subagent that sees only this spec): update the expected table and add the R1, R2, R3 and R4 tests. Confirm the new tests fail.
2. Implement in `tests/models/mod.rs`.
3. Update `specs/T4/design.md` and the page text.
4. `scripts/ci.sh`, then mutants on `tests/models/mod.rs`, then review, then merge.
