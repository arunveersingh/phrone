# V1d — Mutation testing

Run 1: `cargo mutants --in-diff .worktrees/V1d-src.diff -j 1` (the diff of `cli/src` against main, 86b30c9), fast suite; baseline 23 s, timeout 71 s. Log: `.worktrees/logs/V1d-mut-1.log`. 2026-12-22.

**8 mutants: 6 caught, 2 missed.** Missed: `settle` → `Ok(())` (305) and its guard → `true` (306); both let every error through. No socket test can make setting a timeout fail with another error (the review predicted it, L1).

Fix: `v1d_r3_settle_returns_other_errors` calls `settle` directly with other error kinds and requires them back (R3). Run 2 on the new diff, `--re settle`: **4 mutants, 4 caught.**

No surviving mutant.
