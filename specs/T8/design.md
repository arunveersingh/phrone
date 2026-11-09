# T8 — Design
- `harness/src/bench.rs` → `phrone_harness::bench`:
  - `pub struct Budget { pub name: &'static str, pub percentile: u8, pub limit: Duration, pub source: &'static str }`
  - `pub const BUDGETS: &[Budget]`; `pub fn budget(name: &str) -> Result<&'static Budget, String>`
  - `pub fn percentile(samples: &[Duration], p: u8) -> Result<Duration, String>` (nearest rank)
  - `pub fn min_samples(p: u8) -> usize` = ⌈100 / (100 − p)⌉ for p < 100 (p = 100 → 1)
  - `pub fn measure<F: FnMut()>(warmup: usize, n: usize, f: F) -> Vec<Duration>` (`std::time::Instant`)
  - `pub struct Report { pub name: &'static str, pub percentile: u8, pub observed: Duration, pub limit: Duration, pub n: usize }` + `Display` (ms with 3 decimals)
  - `pub fn check(b: &Budget, samples: &[Duration]) -> Result<Report, CheckError>`; `enum CheckError { OverBudget(Report), TooFewSamples { needed, got }, Empty }` (`Debug`, `Display`)
- `bench/budgets.rs` registered as `[[test]] name = "bench_budgets", path = "../bench/budgets.rs"`.
- No new dependency.

## After review
- `Report` prints milliseconds rounded UP to the microsecond, so an over-budget value never prints equal to its limit.
- `check` returns `BadPercentile(p)` for a budget outside 1..=100 (not `Empty`).
- The nearest rank is computed in u128 (no overflow on 32-bit targets).
- Known limit: the R6 self-scan in `bench/budgets.rs` is a reminder, not enforcement (it misses aliases, helpers and other files). Review keeps R6.
- Owner question Y7: `bench/**` and the `BUDGETS` table are not protected paths. They are owner pass bars (decision 037), like `evals/thresholds.toml`; protecting them changes the protected list.

## Mutation testing
bench.rs after the review fixes: 28 mutants, 26 caught, 2 unviable, 0 missed.
