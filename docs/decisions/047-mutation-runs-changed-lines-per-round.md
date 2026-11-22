# 047 — Mutation runs: changed lines per round, one full run per item, focused tests

**Date:** 2026-11-23
**Origin:** the owner, after the C3 Y24 round. A full run of `core/src/objects.rs` and `ledger.rs` took about 90 minutes: 276 mutants, each rebuilt and tested against the whole workspace, one at a time. The owner said yes to the faster standard, from C4 on.

## Decision
1. **Each round inside an item** (first build, review fixes, owner-answer rounds): mutate only the lines the round changed.
   - `git diff <round base>..HEAD -- <changed core files> > <scratch>/round.diff`
   - `cargo mutants --in-diff <scratch>/round.diff ...`
2. **Once per item, before its merge:** one full run on every changed core module, as before.
3. **Focused tests in both cases.** Run only the tests that can catch a mutant in the mutated code: the package that holds it, plus the property tests that drive it through the `SystemUnderTest` seam (`--test-package`). Leave out targets that never call that code (scenarios, simulator, owner simulation, budgets). The item's design records the exact command; C4 fixes it first.
4. **Unchanged rules:**
   - `--timeout 180`.
   - One job at a time while other work runs; `-j` only when the machine is otherwise idle.
   - Every timeout is re-run on its own before it counts as caught.
   - Every surviving mutant is caught by a new test or explained in the item's design (CLAUDE.md, definition of done, gate 4).

## Consequences
- A round's run takes minutes instead of an hour. The full run moves to the end of the item, when the code is settled.
- Risk: a change in one line can make an untouched line's mutant survive. The full run before the merge catches that.
- The run-backlog skill (`.claude/skills/`) cannot be edited from a sandboxed session. It follows CLAUDE.md's gates, and CLAUDE.md now points here.
