//! T8: latency budgets (`phrone_harness::bench`) and the real budget benches.
//!
//! Active tests (R1–R4, R6) are self-tests of the budget machinery and use
//! synthetic `Duration`s only: they never compare a real wall-clock timing against
//! a budget, because debug builds and shared CI machines are noisy (R6).
//!
//! The real budget benches (R5) are `#[ignore = "pending(...)"]`: they are listed by
//! `cargo test --test bench_budgets -- --ignored --list` and, run with `--ignored`,
//! each one panics until its blocker lands (never a silent pass). They will run in
//! release mode.

use std::time::{Duration, Instant};

use phrone_harness::bench::{
    self, BUDGETS, Budget, CheckError, Report, budget, check, measure, min_samples, percentile,
};

/// Fails loudly: a pending test must never pass vacuously.
fn pending(blocker: &str, what: &str) -> ! {
    panic!("pending({blocker}): {what} — not implemented yet");
}

fn ms(v: u64) -> Duration {
    Duration::from_millis(v)
}

/// `1 ms, 2 ms, …, n ms` in ascending order.
fn ramp_ms(n: u64) -> Vec<Duration> {
    (1..=n).map(ms).collect()
}

fn recall() -> &'static Budget {
    budget("recall").expect("recall budget exists")
}

fn hook() -> &'static Budget {
    budget("hook").expect("hook budget exists")
}

// ---------------------------------------------------------------- R1 budget table

#[test]
fn r1_table_has_exactly_recall_and_hook() {
    assert_eq!(BUDGETS.len(), 2, "exactly two budgets (decision 037)");
    let mut names: Vec<&str> = BUDGETS.iter().map(|b| b.name).collect();
    names.sort_unstable();
    assert_eq!(names, vec!["hook", "recall"]);
}

#[test]
fn r1_recall_is_p95_150ms() {
    let b = recall();
    assert_eq!(b.name, "recall");
    assert_eq!(b.percentile, 95);
    assert_eq!(b.limit, ms(150));
}

#[test]
fn r1_hook_is_p99_50ms() {
    let b = hook();
    assert_eq!(b.name, "hook");
    assert_eq!(b.percentile, 99);
    assert_eq!(b.limit, ms(50));
}

#[test]
fn r1_every_budget_cites_decision_037() {
    assert_eq!(
        BUDGETS.len(),
        2,
        "table must not be empty (no vacuous pass)"
    );
    for b in BUDGETS {
        assert!(
            !b.source.trim().is_empty(),
            "budget {} has no source",
            b.name
        );
        assert!(
            b.source.contains("037"),
            "budget {} source {:?} does not cite decision 037",
            b.name,
            b.source
        );
    }
}

#[test]
fn r1_lookup_returns_the_table_entry() {
    assert_eq!(
        BUDGETS.len(),
        2,
        "table must not be empty (no vacuous pass)"
    );
    for b in BUDGETS {
        let found = budget(b.name).expect("every table entry can be looked up");
        assert_eq!(found.name, b.name);
        assert_eq!(found.percentile, b.percentile);
        assert_eq!(found.limit, b.limit);
        assert_eq!(found.source, b.source);
    }
}

#[test]
fn r1_unknown_budget_is_an_error() {
    for name in ["decide", "", "recal", "hooks", "recall ", "p95"] {
        let r = budget(name);
        assert!(r.is_err(), "budget({name:?}) must be an error, got {r:?}");
    }
}

#[test]
fn r1_unknown_budget_error_names_it() {
    let e = budget("decide").expect_err("unknown budget");
    assert!(e.contains("decide"), "error {e:?} should name the budget");
}

#[test]
fn r1_budget_percentiles_are_valid() {
    assert_eq!(
        BUDGETS.len(),
        2,
        "table must not be empty (no vacuous pass)"
    );
    for b in BUDGETS {
        assert!(
            (1..=100).contains(&b.percentile),
            "budget {} percentile {} out of 1..=100",
            b.name,
            b.percentile
        );
        assert!(b.limit > Duration::ZERO);
    }
}

// ---------------------------------------------------------------- R2 percentile

#[test]
fn r2_single_sample_is_every_percentile() {
    let s = [ms(7)];
    for p in [1u8, 50, 95, 99, 100] {
        assert_eq!(percentile(&s, p), Ok(ms(7)), "p{p} of one sample");
    }
}

#[test]
fn r2_twenty_samples_hand_computed() {
    // 1..=20 ms. rank = ceil(p/100 * 20).
    let s = ramp_ms(20);
    assert_eq!(percentile(&s, 95), Ok(ms(19)), "p95: rank 19");
    assert_eq!(percentile(&s, 96), Ok(ms(20)), "p96: rank ceil(19.2) = 20");
    assert_eq!(percentile(&s, 50), Ok(ms(10)), "p50: rank 10");
    assert_eq!(percentile(&s, 51), Ok(ms(11)), "p51: rank ceil(10.2) = 11");
    assert_eq!(percentile(&s, 5), Ok(ms(1)), "p5: rank 1");
    assert_eq!(percentile(&s, 6), Ok(ms(2)), "p6: rank ceil(1.2) = 2");
    assert_eq!(percentile(&s, 1), Ok(ms(1)), "p1: minimum");
    assert_eq!(percentile(&s, 100), Ok(ms(20)), "p100: maximum");
}

#[test]
fn r2_hundred_samples_hand_computed() {
    let s = ramp_ms(100);
    assert_eq!(percentile(&s, 99), Ok(ms(99)), "p99: rank 99");
    assert_eq!(percentile(&s, 1), Ok(ms(1)), "p1: minimum");
    assert_eq!(percentile(&s, 100), Ok(ms(100)), "p100: maximum");
}

#[test]
fn r2_hundred_samples_every_p_is_exact() {
    // With n = 100 the rank is exactly p; catches floating-point ceil errors
    // (e.g. 0.07 * 100 = 7.000000000000001 would round up to rank 8).
    let s = ramp_ms(100);
    for p in 1..=100u8 {
        assert_eq!(
            percentile(&s, p),
            Ok(ms(u64::from(p))),
            "p{p} of 1..=100 ms"
        );
    }
}

#[test]
fn r2_two_hundred_samples_rank_is_two_p() {
    let s = ramp_ms(200);
    for p in 1..=100u8 {
        assert_eq!(
            percentile(&s, p),
            Ok(ms(2 * u64::from(p))),
            "p{p} of 1..=200 ms"
        );
    }
}

#[test]
fn r2_small_n_rounds_rank_up() {
    let s = ramp_ms(10);
    assert_eq!(percentile(&s, 95), Ok(ms(10)), "ceil(9.5) = 10");
    assert_eq!(percentile(&s, 90), Ok(ms(9)), "rank 9");
    assert_eq!(percentile(&s, 91), Ok(ms(10)), "ceil(9.1) = 10");
    assert_eq!(percentile(&s, 11), Ok(ms(2)), "ceil(1.1) = 2");
    assert_eq!(percentile(&s, 10), Ok(ms(1)), "rank 1");

    let s3 = ramp_ms(3);
    assert_eq!(percentile(&s3, 33), Ok(ms(1)), "ceil(0.99) = 1");
    assert_eq!(percentile(&s3, 34), Ok(ms(2)), "ceil(1.02) = 2");
    assert_eq!(percentile(&s3, 67), Ok(ms(3)), "ceil(2.01) = 3");
    assert_eq!(percentile(&s3, 66), Ok(ms(2)), "ceil(1.98) = 2");
}

#[test]
fn r2_unsorted_input_is_sorted_first() {
    let s = [ms(5), ms(1), ms(4), ms(2), ms(3)];
    assert_eq!(percentile(&s, 1), Ok(ms(1)), "minimum");
    assert_eq!(percentile(&s, 20), Ok(ms(1)), "rank 1");
    assert_eq!(percentile(&s, 50), Ok(ms(3)), "rank ceil(2.5) = 3");
    assert_eq!(percentile(&s, 80), Ok(ms(4)), "rank 4");
    assert_eq!(percentile(&s, 81), Ok(ms(5)), "rank ceil(4.05) = 5");
    assert_eq!(percentile(&s, 100), Ok(ms(5)), "maximum");

    // Descending input.
    let d: Vec<Duration> = ramp_ms(20).into_iter().rev().collect();
    assert_eq!(percentile(&d, 95), Ok(ms(19)));
    assert_eq!(percentile(&d, 1), Ok(ms(1)));
}

#[test]
fn r2_does_not_reorder_callers_slice() {
    let s = vec![ms(5), ms(1), ms(4)];
    let before = s.clone();
    let _ = percentile(&s, 50);
    assert_eq!(s, before);
}

#[test]
fn r2_duplicates() {
    let s = [ms(2), ms(9), ms(2), ms(2)];
    assert_eq!(percentile(&s, 75), Ok(ms(2)), "rank 3 of [2,2,2,9]");
    assert_eq!(percentile(&s, 76), Ok(ms(9)), "rank ceil(3.04) = 4");
    assert_eq!(percentile(&s, 1), Ok(ms(2)));

    let same = vec![ms(42); 37];
    for p in [1u8, 50, 95, 99, 100] {
        assert_eq!(percentile(&same, p), Ok(ms(42)));
    }
}

#[test]
fn r2_p100_is_maximum_and_p1_minimum_for_n_up_to_100() {
    for n in 1..=100u64 {
        // Shuffle-ish deterministic order: multiply by a unit mod a prime > n.
        let s: Vec<Duration> = (0..n).map(|i| ms((i * 37) % 101 + 1000)).collect();
        let max = *s.iter().max().expect("non-empty");
        let min = *s.iter().min().expect("non-empty");
        assert_eq!(percentile(&s, 100), Ok(max), "p100, n = {n}");
        assert_eq!(percentile(&s, 1), Ok(min), "p1, n = {n}");
    }
}

#[test]
fn r2_keeps_sub_millisecond_precision() {
    let s = [
        Duration::from_nanos(1),
        Duration::from_micros(150_250),
        Duration::from_nanos(150_250_001),
    ];
    assert_eq!(percentile(&s, 100), Ok(Duration::from_nanos(150_250_001)));
    assert_eq!(percentile(&s, 50), Ok(Duration::from_micros(150_250)));
    assert_eq!(percentile(&s, 1), Ok(Duration::from_nanos(1)));
}

#[test]
fn r2_empty_is_an_error() {
    for p in [1u8, 50, 95, 99, 100] {
        assert!(percentile(&[], p).is_err(), "p{p} of no samples");
    }
}

#[test]
fn r2_p_outside_1_to_100_is_an_error() {
    let s = ramp_ms(100);
    for p in [0u8, 101, 200, 255] {
        assert!(percentile(&s, p).is_err(), "p{p} must be rejected");
    }
}

// ---------------------------------------------------------------- min_samples

#[test]
fn min_samples_hand_computed() {
    assert_eq!(min_samples(95), 20, "ceil(100 / 5)");
    assert_eq!(min_samples(99), 100, "ceil(100 / 1)");
    assert_eq!(min_samples(50), 2, "ceil(100 / 50)");
    assert_eq!(min_samples(100), 1, "p100 needs one sample");
    assert_eq!(min_samples(90), 10, "ceil(100 / 10)");
    assert_eq!(min_samples(97), 34, "ceil(100 / 3) = ceil(33.3)");
    assert_eq!(min_samples(98), 50, "ceil(100 / 2)");
    assert_eq!(min_samples(1), 2, "ceil(100 / 99) = ceil(1.01)");
    assert_eq!(min_samples(80), 5, "ceil(100 / 20)");
    assert_eq!(min_samples(67), 4, "ceil(100 / 33) = ceil(3.03)");
}

#[test]
fn min_samples_matches_budgets() {
    assert_eq!(min_samples(recall().percentile), 20);
    assert_eq!(min_samples(hook().percentile), 100);
}

// ---------------------------------------------------------------- R3 measure

#[test]
fn r3_returns_exactly_n_samples_and_calls_f_warmup_plus_n_times() {
    for (warmup, n) in [(0usize, 0usize), (0, 1), (3, 0), (5, 20), (10, 100), (1, 7)] {
        let mut calls = 0usize;
        let samples = measure(warmup, n, || calls += 1);
        assert_eq!(samples.len(), n, "warmup {warmup}, n {n}: sample count");
        assert_eq!(calls, warmup + n, "warmup {warmup}, n {n}: calls of f");
    }
}

#[test]
fn r3_times_each_call() {
    // Every measured call sleeps at least 2 ms, so every sample is at least 2 ms
    // (a lower bound from the monotonic clock: never flaky).
    let samples = measure(0, 5, || std::thread::sleep(ms(2)));
    assert_eq!(samples.len(), 5);
    for s in &samples {
        assert!(*s >= ms(2), "sample {s:?} shorter than the call it timed");
    }
}

#[test]
fn r3_warmup_calls_are_not_measured() {
    // Warmup calls are instant; measured calls sleep ≥ 2 ms. If any warmup call were
    // returned as a sample, or a measured call dropped, some sample would be < 2 ms
    // (warmup calls are a counter increment). Lower bound only: never flaky.
    let warmup = 50usize;
    let mut calls = 0usize;
    let samples = measure(warmup, 3, || {
        calls += 1;
        if calls > warmup {
            std::thread::sleep(ms(2));
        }
    });
    assert_eq!(calls, warmup + 3);
    assert_eq!(samples.len(), 3);
    for s in &samples {
        assert!(
            *s >= ms(2),
            "sample {s:?} came from an unmeasured warmup call"
        );
    }
}

#[test]
fn r3_never_sleeps_itself() {
    // 2 000 calls of an empty closure. Any per-call sleep (even 1 ms) by measure
    // itself would take ≥ 2 s. This bound is loose on purpose; it is not a budget.
    let start = Instant::now();
    let samples = measure(1_000, 2_000, || {});
    let total = start.elapsed();
    assert_eq!(samples.len(), 2_000);
    assert!(
        total < Duration::from_secs(2),
        "measure took {total:?} for 3 000 no-op calls: it must not sleep"
    );
    let sum: Duration = samples.iter().sum();
    assert!(
        sum <= total,
        "samples ({sum:?}) exceed the wall time ({total:?})"
    );
}

// ---------------------------------------------------------------- R4 check

#[test]
fn r4_pass_returns_report() {
    let r = check(recall(), &vec![ms(100); 20]).expect("100 ms is within 150 ms");
    assert_eq!(
        r,
        Report {
            name: "recall",
            percentile: 95,
            observed: ms(100),
            limit: ms(150),
            n: 20,
        }
    );
}

#[test]
fn r4_report_uses_the_budget_percentile() {
    // 1..=20 ms: p95 is the 19th value, not the max or the mean.
    let r = check(recall(), &ramp_ms(20)).expect("19 ms is within 150 ms");
    assert_eq!(r.observed, ms(19));
    assert_eq!(r.n, 20);

    // hook p99 over 1..=100 ms is 99 ms: over 50 ms.
    let shifted: Vec<Duration> = ramp_ms(100);
    match check(hook(), &shifted) {
        Err(CheckError::OverBudget(r)) => {
            assert_eq!(r.observed, ms(99));
            assert_eq!(r.percentile, 99);
            assert_eq!(r.limit, ms(50));
            assert_eq!(r.n, 100);
            assert_eq!(r.name, "hook");
        }
        other => panic!("expected OverBudget, got {other:?}"),
    }
}

#[test]
fn r4_one_outlier_in_twenty_passes_p95_two_fail() {
    let mut s = vec![ms(100); 19];
    s.push(Duration::from_secs(10));
    assert!(
        check(recall(), &s).is_ok(),
        "one outlier in 20 is above p95"
    );

    let mut s2 = vec![ms(100); 18];
    s2.push(Duration::from_secs(10));
    s2.insert(0, Duration::from_secs(10));
    match check(recall(), &s2) {
        Err(CheckError::OverBudget(r)) => assert_eq!(r.observed, Duration::from_secs(10)),
        other => panic!("two outliers in 20 reach p95; expected OverBudget, got {other:?}"),
    }
}

#[test]
fn r4_fail_is_over_budget_with_report() {
    let s = vec![ms(151); 20];
    match check(recall(), &s) {
        Err(CheckError::OverBudget(r)) => assert_eq!(
            r,
            Report {
                name: "recall",
                percentile: 95,
                observed: ms(151),
                limit: ms(150),
                n: 20,
            }
        ),
        other => panic!("expected OverBudget, got {other:?}"),
    }
}

#[test]
fn r4_boundary_observed_equal_to_limit_passes() {
    let r = check(recall(), &vec![ms(150); 20]).expect("observed == limit passes");
    assert_eq!(r.observed, ms(150));

    let r = check(hook(), &vec![ms(50); 100]).expect("observed == limit passes");
    assert_eq!(r.observed, ms(50));
}

#[test]
fn r4_one_nanosecond_over_fails() {
    let over = ms(150) + Duration::from_nanos(1);
    assert!(matches!(
        check(recall(), &vec![over; 20]),
        Err(CheckError::OverBudget(_))
    ));
    let over = ms(50) + Duration::from_nanos(1);
    assert!(matches!(
        check(hook(), &vec![over; 100]),
        Err(CheckError::OverBudget(_))
    ));
}

#[test]
fn r4_too_few_samples_is_an_error_never_a_pass() {
    // 19 tiny samples for p95: would "pass", but too few to mean anything.
    match check(recall(), &vec![Duration::from_nanos(1); 19]) {
        Err(CheckError::TooFewSamples { needed, got }) => {
            assert_eq!(needed, 20);
            assert_eq!(got, 19);
        }
        other => panic!("expected TooFewSamples for 19 p95 samples, got {other:?}"),
    }
    match check(hook(), &vec![Duration::from_nanos(1); 99]) {
        Err(CheckError::TooFewSamples { needed, got }) => {
            assert_eq!(needed, 100);
            assert_eq!(got, 99);
        }
        other => panic!("expected TooFewSamples for 99 p99 samples, got {other:?}"),
    }
    // Too few beats over budget: still TooFewSamples, not OverBudget.
    assert!(matches!(
        check(recall(), &[Duration::from_secs(10)]),
        Err(CheckError::TooFewSamples { needed: 20, got: 1 })
    ));
}

#[test]
fn r4_minimum_sample_count_is_enough() {
    assert!(check(recall(), &vec![ms(1); 20]).is_ok());
    assert!(check(hook(), &vec![ms(1); 100]).is_ok());
}

#[test]
fn r4_check_works_for_any_budget_value() {
    let b = Budget {
        name: "synthetic",
        percentile: 50,
        limit: ms(10),
        source: "test",
    };
    let r = check(&b, &[ms(10), ms(30)]).expect("p50 of [10, 30] = 10 ms");
    assert_eq!(r.name, "synthetic");
    assert_eq!(r.percentile, 50);
    assert_eq!(r.observed, ms(10));
    assert_eq!(r.limit, ms(10));
    assert_eq!(r.n, 2);
    assert!(matches!(
        check(&b, &[ms(10)]),
        Err(CheckError::TooFewSamples { needed: 2, got: 1 })
    ));
}

#[test]
fn r4_empty_is_an_error() {
    assert!(matches!(check(recall(), &[]), Err(CheckError::Empty)));
    assert!(matches!(check(hook(), &[]), Err(CheckError::Empty)));
}

#[test]
fn r4_check_error_display_is_informative() {
    let over = Report {
        name: "recall",
        percentile: 95,
        observed: ms(151),
        limit: ms(150),
        n: 20,
    };
    let line = over.to_string();
    let e = CheckError::OverBudget(over).to_string();
    assert!(
        e.contains(&line),
        "{e:?} should contain the report {line:?}"
    );

    let e = CheckError::TooFewSamples {
        needed: 20,
        got: 19,
    }
    .to_string();
    assert!(e.contains("20") && e.contains("19"), "{e:?}");

    assert!(!CheckError::Empty.to_string().is_empty());
}

// ---------------------------------------------------------------- R4 report Display

#[test]
fn r4_report_display_pass_exact() {
    let r = Report {
        name: "recall",
        percentile: 95,
        observed: Duration::from_micros(123_456),
        limit: ms(150),
        n: 20,
    };
    assert_eq!(
        r.to_string(),
        "budget recall: p95 = 123.456 ms (limit 150.000 ms, n = 20) PASS"
    );
}

#[test]
fn r4_report_display_fail_exact() {
    let r = Report {
        name: "hook",
        percentile: 99,
        observed: Duration::from_micros(50_001),
        limit: ms(50),
        n: 100,
    };
    assert_eq!(
        r.to_string(),
        "budget hook: p99 = 50.001 ms (limit 50.000 ms, n = 100) FAIL"
    );
}

#[test]
fn r4_report_display_boundary_is_pass() {
    let r = Report {
        name: "hook",
        percentile: 99,
        observed: ms(50),
        limit: ms(50),
        n: 10_000,
    };
    assert_eq!(
        r.to_string(),
        "budget hook: p99 = 50.000 ms (limit 50.000 ms, n = 10000) PASS"
    );
}

#[test]
fn r4_report_display_small_and_large_values() {
    let r = Report {
        name: "recall",
        percentile: 95,
        observed: Duration::from_micros(7),
        limit: Duration::from_secs(2),
        n: 20,
    };
    assert_eq!(
        r.to_string(),
        "budget recall: p95 = 0.007 ms (limit 2000.000 ms, n = 20) PASS"
    );
}

#[test]
fn r4_report_display_is_one_line_and_matches_check() {
    let r = check(recall(), &vec![ms(100); 20]).expect("pass");
    let line = r.to_string();
    assert!(!line.contains('\n'), "{line:?}");
    assert_eq!(
        line,
        "budget recall: p95 = 100.000 ms (limit 150.000 ms, n = 20) PASS"
    );
}

// ---------------------------------------------------------------- R6 no flakiness

/// Active tests never feed `measure` output into `check`: a test that does both
/// must be `#[ignore = "pending(...)"]` (a real bench, run in release mode).
#[test]
fn r6_active_tests_never_check_real_timings_against_budgets() {
    let src = include_str!("budgets.rs");
    // Built with concat! so this test's own text does not match.
    let test_attr = concat!("#[", "test]");
    let measure_call = concat!("measure", "(");
    let check_call = concat!("check", "(");
    let ignore_attr = concat!("#[", "ignore");
    let chunks: Vec<&str> = src.split(test_attr).skip(1).collect();
    assert!(chunks.len() > 10, "expected to find the tests in this file");
    for chunk in chunks {
        let header = chunk.lines().take(3).collect::<Vec<_>>().join("\n");
        if chunk.contains(measure_call) && chunk.contains(check_call) {
            assert!(
                header.contains(ignore_attr),
                "an active test times real code against a budget:\n{header}"
            );
        }
    }
    // The module path is used so `bench` stays referenced even if imports change.
    let _ = bench::BUDGETS;
}

// ---------------------------------------------------------------- R5 real benches

/// S20: recall p95 ≤ 150 ms over 10 000 decisions (decision 037).
#[test]
#[ignore = "pending(K1 recall)"]
fn r5_recall_p95_over_10000_decisions() {
    pending(
        "K1 recall",
        "seed 10 000 decisions (S20), measure recall, check(budget(\"recall\")) in release",
    )
}

/// hook p99 ≤ 50 ms with the daemon up, including process start and fsync (F25).
#[test]
#[ignore = "pending(D2b hook benches)"]
fn r5_hook_p99_with_daemon_up() {
    pending(
        "D2b hook benches",
        "spawn the hook shim per call (process start + fsync), check(budget(\"hook\"))",
    )
}

/// S12: hook p99 ≤ 50 ms with the daemon down (spool path), including process start
/// and fsync (F25).
#[test]
#[ignore = "pending(D2b hook benches)"]
fn r5_hook_p99_with_daemon_down() {
    pending(
        "D2b hook benches",
        "daemon down (S12): spawn the hook shim per call into the spool, check(budget(\"hook\"))",
    )
}
