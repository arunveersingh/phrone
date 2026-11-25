# D2 — Tasks
- [x] Decision 053 recorded (owner's answers at the spec step)
- [x] Failing tests written (separate test author, sees only this spec): `core/tests/spool.rs`, `cli/tests/turn.rs`, `cli/tests/binary.rs`, `daemon/tests/spool.rs`, bodies in `tests/sim/daemon.rs`
- [x] Implementation: `core/src/spool.rs`, `cli/`, `daemon/src/spool.rs`, health, `harness/src/steps.rs` (S12, S13)
- [x] S12 and S13 `Status:` lines: owner's unlock (protected), 2026-11-25; the hook benches' blocker re-labelled to D2b (owner)
- [x] scripts/ci.sh green (all gates): 7/7 PASS, 2026-11-25 (26 min)
- [x] Mutation testing: new files full run, no unexplained surviving mutant (`specs/D2/mutation.md`)
- [x] Owner-run: shim binary against a bound `phroned` (`cli/tests/binary_owner.rs`, 3 passed); `r10_s13_three_hosts_busy_against_phroned` (passed), 2026-11-25
- [x] Independent review; findings fixed with regression tests (design §7; decision 054 for M1 and L1)
- [x] Backlog, board and PLAN.md Status updated (decision log rows 053, 054; new item D2b)
