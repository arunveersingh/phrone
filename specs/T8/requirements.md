# T8 — Requirements

**Serves:** `spec/test-harness-v0.md` §1 (`bench/` budgets) and the diagram line "Budgets: recall ≤ 150 ms, hook ≤ 50 ms"; decision 037 (Health: recall p95 ≤ 150 ms, hook p99 ≤ 50 ms); decision 010 / `spec/api-v0.md` (measure `decide` p99 in Phase 1); red-team F25 (budgets are UX targets; measure p99 including fsync); scenarios S12 (hooks ≤ 50 ms while the daemon is down) and S20 (10 000 decisions: recall p95 ≤ 150 ms, hook p99 ≤ 50 ms); CLAUDE.md DoD gate 3 ("budgets where relevant").

## User-visible behaviour
- R1 **Budget table.** The budgets live in one place, `phrone_harness::bench::BUDGETS`: `recall` p95 ≤ 150 ms and `hook` p99 ≤ 50 ms (decision 037), each with its source cited. `budget(name)` looks one up; an unknown name is an error.
- R2 **Percentile.** `percentile(samples, p)` uses the nearest-rank method: sort ascending, take the element at rank ⌈p/100 · n⌉ (1-based). p in 1..=100; an empty sample set or p outside 1..=100 is an error. p100 is the maximum; p1 of n ≤ 100 samples is the minimum.
- R3 **Measure.** `measure(warmup, n, f)` runs `f` `warmup` times unmeasured, then `n` times, timing each call with a monotonic clock; returns the `n` durations. It never sleeps itself.
- R4 **Check.** `check(budget, samples)` returns a report `{ name, percentile, observed, limit, n }` and `Ok` when observed ≤ limit, `Err(report)` otherwise; the report's `Display` is one line: `budget <name>: p<P> = <observed> ms (limit <limit> ms, n = <n>) PASS|FAIL`. Too few samples for a meaningful percentile (n < 100 / (100 − P), i.e. fewer than 20 for p95 and 100 for p99) is an error, never a pass.
- R5 **Bench targets.** `bench/budgets.rs` (a `[[test]]` of `phrone-harness`): self-tests of R1–R4 with synthetic timings (active), plus the real budget benches `#[ignore = "pending(<WP>)"]`: recall p95 over 10 000 decisions (pending K1, S20), hook p99 with the daemon up (pending D2) and down (pending D2, S12), including process start and fsync (F25). Pending benches fail when run with `--ignored` (never a silent pass).
- R6 **No flakiness in CI.** Active tests never compare real wall-clock timings against a budget (debug builds and shared CI machines are noisy); real budgets are checked by the pending benches, which will run in release mode.

## Out of scope
- The daemon, hook shim and recall themselves; nightly trend tracking; criterion-style statistics.
