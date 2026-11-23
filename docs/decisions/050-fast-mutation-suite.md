# 050 — Mutation runs use a fast suite; the property pass only for survivors

**Date:** 2026-11-23
**Origin:** the owner, during C4: "we are spending only 5% working and remaining time waiting for mutation testing", then "step back and think what's wrong with your mutations tests", then "go ahead".

## Context
C4's full mutation run (both core files, `--test-package phrone-core`, timeout 105 s) took 81 minutes for 312 mutants. The second pass (survivors and timeouts against the whole workspace, timeout 900 s) was on course for another 1.5–2 hours. Measured from cargo-mutants' logs (`outcomes.json`, `log/baseline.log`), 2026-11-23:
- The unmutated core suite took 53 s. One test, `r3_deep_chain_and_wide_fan_in` (`core/tests/ledger_c4.rs`, a 2,000-deep chain), took 30 s of it. Every other test binary finished in under 4 s, most in under 0.5 s. The test is slow because every flag stores its full path (about 2 M ids on that chain; follow-up C4b) and the build is unoptimised.
- cargo-mutants runs the whole suite for every mutant, so a mutant that a fast test catches still waits for the slow one: the median caught mutant took 45 s.
- On C4's changed lines, no caught mutant was caught only by that test (37 caught logs with a failing test, every one also failed another test).
- The timeout followed the slow suite, so each mutant that loops forever cost 105 s, and 900 s in the second pass. The second pass on C4's changed lines spent 4,500 s on 5 mutants and caught none: it only confirmed that loops loop.
- C4's design assumed a 15 s baseline, carried over from C3; nobody re-measured it when C4's tests landed.

## Decision (amends 048 B)
1. **Scale tests stay out of mutation runs.** A test that exists to show behaviour at size (deep chains, wide fan-in, long sequences) and takes more than about 1 s is listed in `.cargo/mutants.toml` (`additional_cargo_test_args`, `--skip <name>`), with its reason in the item's design. CI still runs it on every change.
2. **The timeout comes from the measured baseline**: `timeout_multiplier = 3`, `minimum_test_timeout = 20` in the same file; no hand-set `--timeout`. The run prints the value it chose; the design records it.
3. **The property pass is not a merge gate.** It runs only for a mutant that survives the core run: that mutant alone, against the whole workspace (`--test-workspace=true`), timeout 900 s.
4. **Timeouts** are re-run alone with the same fast suite before they count as caught (047 point 4, now cheap).
5. **A run is valid only if its tests ran.** The skip list and timeout settings live in `.cargo/mutants.toml` only, never also on the command line: given twice, the second `--` turns the rest into name filters and every test is filtered out, so every mutant "passes" (this happened once on C4; that run was discarded). Never `--baseline=skip`; before reading a result, check that `log/baseline.log` shows `cargo test ... -- --skip <name>` once and that its passed count matches a plain `cargo test -p <pkg>` minus the skipped tests.
6. **Nothing heavy beside a run**, including subagents that build or test. A loaded machine turns slow passes into false timeouts (C4: 25 timeouts at 55 s under load, see C4's design).
7. 047 points 1, 2 and 4 stay: changed lines per round, one full run per item before merge, every survivor caught or explained.

## Consequences
- Projected: a full run of both core files 15–20 minutes. Measured on C4: 46 min at `-j 3` on a loaded machine, plus 18 min re-running the 26 uncaught alone, against 81 min plus a 1.5–2 h second pass before. The projection was too low: the 18 s baseline includes cargo's own start-up and doc tests, a caught mutant still takes 13–20 s, and the 12 loop mutants cost a full timeout each. The loop bound (C4d) and a quiet machine are the next gains.
- Mutation runs no longer show that a listed scale test catches anything. CI still runs it; the evidence above says it caught nothing unique on C4.
- A mutant only the property tests would catch shows up as a core survivor and still meets them in point 3.
- Each mutant that loops still costs one timeout (now about 55 s). A bound on `Fold::derive`'s passes and on the cycle search would make such a mutant fail at once; that is a separate tier-1 item (follow-up C4d), not part of C4.
