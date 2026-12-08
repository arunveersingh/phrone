# E1a — Tasks

- [x] Spec: requirements, design, tasks (2026-12-07); decisions 060, 061; rules measured on G1/G2 before tests (0 candidates)
- [x] Failing tests written by a separate test author who sees only this spec (ddbe810)
- [x] Implementation: `core/src/extract.rs`, `provider.rs`, turn log sessions; daemon job, route, health; `phrone extract`; cassettes `none-G1.json`, `none-G2.json`; S8, S9, S19 case 1 steps; injection corpus (19aa268)
- [ ] `scripts/ci.sh` green (all 7 gates): final run after review round 2
- [x] Mutation testing on design §8's modules: no unexplained surviving mutant (see `mutation.md`; round-2 lines being checked)
- [x] Independent review; confirmed findings fixed with a regression test first (see below)
- [x] S8, S9 `Status:` lines active (owner's unlock and trailer, d219df8); S19 stays pending until E1b
- [ ] Backlog, board and PLAN updated

## Review round 1 (on 19aa268)
Findings 1 (planted proposal, R8b), 3 (one pass), 5 (~~~ fences), 6 (full-width ?) and the index part of 2 were fixed test-first (c3297db, cc0ea3c); 6d (save_error) fixed. Decision 062: the forgotten-candidate part of 2 goes to R1, 4 (late reply) to the trigger item. Noted only: 6b (a session that changes cwd goes to the store of its first turn), 6c (a write that fails after the append is retried as a duplicate-free re-run by R13).

## Review round 2 (on c3297db..2bbe02f, after decision 063)
No high finding.
1. **Medium:** one unreadable turn failed every run. Decision 064 (owner): left out and counted (`unreadable_turns`). Fixed test-first.
2. **Low, test seam:** the seam did not stop like a kill. Fixed test-first.
3. **Low, performance:** when a store's index cannot be read, it is read again for each session of the run (correct result: every session of it is skipped). Not fixed: it happens only on a store that is already failing. Note for the item that adds the automatic trigger.
4. **Low:** a good pending save clears a `save_error` raised for another reason (the same as `turn()` since D1). The store itself still shows `Ahead`, so no event is hidden; only the message goes. Noted.
5. **Low, residual:** if the owner points `global.db` at a project store (symlink, hard link), `pending` is honoured on a file an agent can write. The same was already true for `turns.db`; added to decision 063's consequences.
6. **Low:** fences now follow CommonMark (length and info string). Fixed test-first.
