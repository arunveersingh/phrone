# D3 — Tasks

- [x] Spec: requirements, design, tasks (2026-12-04); decision 058; sources `docs/sources/host-hooks-2026-12-04.md`
- [x] Owner reads the spec (tier 1, writes into the owner's host settings): owner chose the scope (decision 058) and said go ahead; review answers in decision 059
- [x] Failing tests written by a separate test author who sees only this spec
- [x] Implementation
- [x] `scripts/ci.sh` green (all 7 gates): run 6, 2026-12-07, 1818 pass, 0 fail, 22 ignored
- [x] Mutation testing on the modules of design §7: no unexplained surviving mutant (specs/D3/mutation.md)
- [x] Independent review; confirmed findings fixed with a regression test first
- [x] S15 `Status:` line active (owner's unlock and trailer)
- [x] Backlog, board and PLAN updated
- [ ] Owner, after the merge: `phrone hooks install --host claude-code`, then use Claude Code with `--record-fixtures` to collect the first real payloads (redact before committing); same later in Kiro (D3k) and Antigravity (D3g)
