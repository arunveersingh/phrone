# C4 — Tasks
Tier 1 (decision 048 C): every gate.

- [x] Spec drafted (requirements, design, tasks), 2026-11-23
- [x] Owner answers Q1–Q4 (requirements §9); spec updated with the answers
- [x] Failing tests written (separate author, sees only this spec): core tests R1–R14, harness and property tests R15–R20, S6 / S7 steps (R21)
- [x] Changed assertions listed in the commit (requirements §8); owner trailer at merge
- [x] Implementation: fold (clear, propagate, derive), `Ledger::flags()`, digest; model, `events_c4`, `CoreSut::flags()`
- [x] S6 and S7 `Status: active` (protected path, owner trailer)
- [ ] scripts/ci.sh green (all gates)
- [x] Mutation testing per round (`--in-diff`, `--test-package phrone-core`); one full run before merge (decision 050); no unexplained surviving mutants (design.md, Results)
- [x] Independent review of the diff; findings fixed with regression tests first
- [ ] Backlog, board and PLAN.md Status updated
