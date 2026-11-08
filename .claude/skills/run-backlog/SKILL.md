---
name: run-backlog
description: Run one round of the autonomous Phrone build loop. Picks the next ready backlog item, writes its spec and failing tests, implements until green, passes every bug gate, merges, updates backlog/backlog.yaml and BOARD.html. Use with /loop /run-backlog.
---

# One round of the build loop

Follow CLAUDE.md "Build workflow" and "Definition of done" exactly. Never skip a gate.

1. **Pick.** Read `backlog/backlog.yaml`. Take the first item with `status: ready` whose `depends` are all done. If none:
   - set `now: null`;
   - add a log line "idle: nothing ready";
   - run `python3 scripts/board.py`;
   - stop the loop (ScheduleWakeup with stop: true).
2. **Announce.** Set `now: {id, title, step: spec, round: 1, since: <time>, tests: "-"}`. Set the item to `in_progress`. Run `python3 scripts/board.py`. Create branch `wp/<id>` from main.
3. **Spec.** Write `specs/<id>/requirements.md`, `design.md` and `tasks.md` from `specs/_template/`.
   - Requirements must cite the scenarios, invariants and decisions the item serves.
   - If the item needs a decision not already in `docs/decisions/`: add it to `needs_you` with the options, notify the owner, set the item to `needs_you`, and go to step 1 for another item.
4. **Tests first.** Spawn a separate subagent: "test author, sees only the spec". It writes failing tests for the spec, never implementation.
   - Run them, and confirm they fail for the right reason.
   - Protected paths are blocked by the hook. If they need changing, that's a `needs_you`.
5. **Implement.** Loop: edit, run the relevant tests, read the failure, fix. Update `now.step`, `now.tests` and `now.round` and re-render the board each round.
   - **Stop condition:** 3 rounds with no new test passing. Write a report (failing test, what was tried, best hypothesis) to `needs_you`, set the item to `blocked`, and go to step 1.
6. **Gates.** Run `scripts/ci.sh`. All must pass:
   - fmt
   - clippy `-D warnings`
   - all tests and scenarios
   - guard-tests
   - deny/audit
   - mutation testing on changed core modules
   - budgets
7. **Review.** Spawn an independent reviewer subagent (or `/code-review`) on the diff. Fix confirmed findings. Every bug found gets a failing regression test first.
8. **Merge.** Squash-merge `wp/<id>` into main with message `<id>: <title>`. Never use `--no-verify`. Never push. Delete the branch.
9. **Record.**
   - Move the item to `done` with `{id, title, commit, when}`.
   - Append log lines.
   - Set `health` to `{tests, mutants_caught, clippy, last_run}`.
   - Set `now: null`.
   - Run `python3 scripts/board.py`.
   - Commit `backlog/backlog.yaml`.
10. **Next.** Continue with step 1 in the same loop. If anything went to `needs_you` this round, send a push notification if the tool is available.
