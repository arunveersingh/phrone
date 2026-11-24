# D1 — Tasks
Tier 1 (requirements, top).

- [x] Owner answers Q1–Q11 (requirements §6; decision 052); spec updated to the answers
- [x] Owner confirms Q1's macOS executable path: `phrone-sys` (Y26, decision 052)
- [x] Gate-6 note for any new dependency or `unsafe` chosen in Q1 (licence checked against `deny.toml`)
- [x] `spec/api-v0.md` §4.10 Turns (Q6)
- [x] Failing tests written by a separate test author from the spec alone (design §7), shown failing
- [x] `core`: `Store::store_id`, `Store::hash_at`; `registry.rs`; `turnlog.rs`
- [x] `daemon/` crate `phroned`: lock, files, start-up, HTTP, routes, peer and caller, writer, limits, health
- [x] Harness: `PhronedTarget`; r10 S13 and kill-chaos tests un-ignored; r10 S12's pending reason changed to `D2 spool` (not weakened)
- [x] `tests/ci/release_feature_test.sh` (R20)
- [x] Bind tests run (sandbox allowance or owner run, Q11); budget p50/p99 recorded in design §12
- [ ] scripts/ci.sh green (all gates)
- [x] Mutation testing (design §11): changed lines per round, one full run per package before merge; no unexplained survivors
- [x] Independent review of the diff; every confirmed finding fixed with a regression test first
- [x] Threat model: T1 (peer-credential half), T3 (store half), T4, T8, T16, T17 (first two rules) marked verified by D1 only after the tests pass; T17's third rule stays with the item that ships decision points (R14)
- [ ] Backlog, board and PLAN.md Status updated
