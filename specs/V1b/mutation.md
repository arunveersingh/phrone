# V1b — Mutation testing

`cargo mutants --in-diff .worktrees/V1b-src.diff -j 1` (the diff of `core/src` and `daemon/src` against main, after the review fix, 88c8b9c), fast suite (`.cargo/mutants.toml`; baseline 120 s, auto timeout 362 s). Log: `.worktrees/logs/V1b-mut-1.log`. 2026-12-21.

**58 mutants in 72 min: 47 caught, 7 unviable, 0 missed, 4 timeouts.**

The 4 timeouts were run again alone (decision 050; `.worktrees/logs/V1b-mut-2-timeouts.log`, baseline 90 s, timeout 272 s): 4 timeouts again. Each explained:

| mutant | what it does | explained |
|---|---|---|
| `writer.rs:773` `slice -> bool` with `false` | a read is never done | endless by construction: the writer slices forever |
| `writer.rs:776` `r.at += 1` → `*= 1` | the store index stays at 0 | endless by construction: the skip loop never ends |
| `writer.rs:781` `left == 0` → `!=` | every slice returns before reading | endless by construction: the read never moves |
| `writer.rs:775` `s.next >= s.pin` → `<` | every store is skipped at once; reads answer empty | caught: applied by hand, 12 of 14 `v1b_slices` tests fail within seconds. The package run timed out because another test in the package did not finish within 272 s with this mutant (not identified) |

No surviving mutant. The core part (`Store::stored_range`) had no timeout or survivor.
