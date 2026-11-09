//! Latency budgets and the tools to check them (specs/T8).
//!
//! Budgets come from decision 037 (Health: recall p95 ≤ 150 ms, hook p99 ≤
//! 50 ms). They are UX targets (red-team F25). Real benches run in release
//! mode and are pending until recall (K1) and the hook shim (D2) exist.

use std::fmt;
use std::time::{Duration, Instant};

/// One latency budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub name: &'static str,
    pub percentile: u8,
    pub limit: Duration,
    pub source: &'static str,
}

/// Every budget, in one place.
pub static BUDGETS: &[Budget] = &[
    Budget {
        name: "recall",
        percentile: 95,
        limit: Duration::from_millis(150),
        source: "decision 037 (Health: recall p95 ≤ 150 ms); scenario S20",
    },
    Budget {
        name: "hook",
        percentile: 99,
        limit: Duration::from_millis(50),
        source: "decision 037 (Health: hook p99 ≤ 50 ms); scenarios S12, S20",
    },
];

/// Look up a budget by name.
pub fn budget(name: &str) -> Result<&'static Budget, String> {
    BUDGETS
        .iter()
        .find(|b| b.name == name)
        .ok_or_else(|| format!("unknown budget {name:?}"))
}

/// Nearest-rank percentile: the element at rank ⌈p·n/100⌉ (1-based) of the
/// sorted samples. `p` must be in 1..=100.
pub fn percentile(samples: &[Duration], p: u8) -> Result<Duration, String> {
    if samples.is_empty() {
        return Err("no samples".into());
    }
    if !(1..=100).contains(&p) {
        return Err(format!("percentile {p} is outside 1..=100"));
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    Ok(sorted[rank(p, sorted.len()) - 1])
}

/// Nearest rank ⌈p·n/100⌉ (at least 1), computed without overflow.
fn rank(p: u8, n: usize) -> usize {
    let r = (u128::from(p) * n as u128).div_ceil(100).max(1);
    usize::try_from(r).unwrap_or(usize::MAX)
}

/// Fewest samples for which p`p` is not simply the maximum: ⌈100 / (100 − p)⌉.
pub fn min_samples(p: u8) -> usize {
    if p >= 100 {
        1
    } else {
        100usize.div_ceil(100 - usize::from(p))
    }
}

/// Run `f` `warmup` times unmeasured, then `n` times, timing each call.
pub fn measure<F: FnMut()>(warmup: usize, n: usize, mut f: F) -> Vec<Duration> {
    for _ in 0..warmup {
        f();
    }
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let start = Instant::now();
        f();
        out.push(start.elapsed());
    }
    out
}

/// The outcome of a budget check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    pub name: &'static str,
    pub percentile: u8,
    pub observed: Duration,
    pub limit: Duration,
    pub n: usize,
}

/// Milliseconds with 3 decimals, rounded UP to the microsecond, so a value
/// over a limit never prints equal to it.
fn ms(d: Duration) -> String {
    let micros = d.as_nanos().div_ceil(1000);
    format!("{}.{:03}", micros / 1000, micros % 1000)
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let verdict = if self.observed <= self.limit {
            "PASS"
        } else {
            "FAIL"
        };
        write!(
            f,
            "budget {}: p{} = {} ms (limit {} ms, n = {}) {verdict}",
            self.name,
            self.percentile,
            ms(self.observed),
            ms(self.limit),
            self.n
        )
    }
}

/// Why a check did not pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckError {
    OverBudget(Report),
    TooFewSamples {
        needed: usize,
        got: usize,
    },
    Empty,
    /// The budget's percentile is outside 1..=100.
    BadPercentile(u8),
}

impl fmt::Display for CheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CheckError::OverBudget(r) => write!(f, "{r}"),
            CheckError::TooFewSamples { needed, got } => {
                write!(f, "too few samples: {got}, need at least {needed}")
            }
            CheckError::Empty => write!(f, "no samples"),
            CheckError::BadPercentile(p) => write!(f, "percentile {p} is outside 1..=100"),
        }
    }
}

/// Check `samples` against `b`. Too few samples is an error, never a pass.
pub fn check(b: &Budget, samples: &[Duration]) -> Result<Report, CheckError> {
    if !(1..=100).contains(&b.percentile) {
        return Err(CheckError::BadPercentile(b.percentile));
    }
    if samples.is_empty() {
        return Err(CheckError::Empty);
    }
    let needed = min_samples(b.percentile);
    if samples.len() < needed {
        return Err(CheckError::TooFewSamples {
            needed,
            got: samples.len(),
        });
    }
    let observed =
        percentile(samples, b.percentile).map_err(|_| CheckError::BadPercentile(b.percentile))?;
    let report = Report {
        name: b.name,
        percentile: b.percentile,
        observed,
        limit: b.limit,
        n: samples.len(),
    };
    if observed <= b.limit {
        Ok(report)
    } else {
        Err(CheckError::OverBudget(report))
    }
}

/// Review regressions (T8 independent review).
#[cfg(test)]
mod review_tests {
    use super::*;

    /// Finding 1: over budget by less than a microsecond must not print equal numbers.
    #[test]
    fn display_never_shows_fail_with_equal_numbers() {
        let r = Report {
            name: "recall",
            percentile: 95,
            observed: Duration::from_millis(150) + Duration::from_nanos(900),
            limit: Duration::from_millis(150),
            n: 20,
        };
        assert_eq!(
            r.to_string(),
            "budget recall: p95 = 150.001 ms (limit 150.000 ms, n = 20) FAIL"
        );
        let tiny = Report {
            observed: Duration::from_nanos(999),
            ..r
        };
        assert!(tiny.to_string().contains("p95 = 0.001 ms"), "{tiny}");
    }

    /// Finding 2: a bad percentile is reported as such, not as "no samples".
    #[test]
    fn check_rejects_a_bad_percentile() {
        for p in [0u8, 101] {
            let b = Budget {
                name: "x",
                percentile: p,
                limit: Duration::from_millis(1),
                source: "test",
            };
            assert_eq!(
                check(&b, &[Duration::ZERO; 200]),
                Err(CheckError::BadPercentile(p))
            );
        }
    }

    /// Finding 5: the rank is computed without overflow.
    #[test]
    fn rank_has_no_overflow() {
        assert_eq!(rank(100, usize::MAX), usize::MAX);
        assert_eq!(rank(1, usize::MAX), usize::MAX.div_ceil(100));
        assert_eq!(rank(95, 20), 19);
        assert_eq!(rank(1, 1), 1);
    }
}
