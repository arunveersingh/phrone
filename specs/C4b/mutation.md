# C4b mutation testing

`cargo mutants --in-diff .worktrees/C4b-src.diff -j 1` (the diff of `core/src` against main, after the review fix, 5da2f46), fast suite (`.cargo/mutants.toml`; baseline 32 s, auto timeout 99 s). Log: `.worktrees/logs/C4b-mut-1.log`.

**22 mutants in 4 min: 20 caught, 1 unviable, 1 missed, 0 timeouts.**

The one missed: `Fold::apply` line 915, `kind == ObjectKind::Decision && matches!(n, 5..=8)` → `||`. C4's known equivalent (line 829 then; `specs/C4/design.md`, "Mutation testing"): flags are keyed by decision, so a step of another kind clears nothing, and the only other decision steps that are events (#2, #3) start from Proposed, which never holds a flag. Still equivalent under C4b: `clear_flags` on an id with no flags removes nothing and so decrements no tree's `live`.

No unexplained survivor.
