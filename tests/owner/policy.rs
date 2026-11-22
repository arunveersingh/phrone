//! T9 R1, R8, R10: the owner's review policy, the unlock rule and the audit-rate check.
//!
//! Written from `specs/T9/requirements.md` and `specs/T9/design.md` only (tests first).
//! Every expected value is a number printed in the spec, or is computed in this file
//! without calling the function under test.
//!
//! Choices beyond the spec:
//! - Oracles for R8 and R10 are plain `f64` loops over the binomial terms. They panic
//!   instead of answering when a probability is too close to its threshold to call in
//!   `f64`. On the grids used here the closest cases are 2.4e-5 away from 0.05 (R8)
//!   and 0.25 % away from 5e-7 (R10), so they always answer.
//! - R8, large counts beyond the two examples in the spec: only pairs that Cantelli's
//!   inequality decides for certain are asserted (see `certain`).
//! - R8, "no input overflows or panics": besides `(u64::MAX, 0)`, `(u64::MAX, u64::MAX)`
//!   and `(0, u64::MAX)`, four more pairs whose sum is past `u64::MAX`:
//!   `(u64::MAX, 1)`, `(u64::MAX, 10)`, `(2^63, 2^63)` and `(u64::MAX − 1, u64::MAX)`.
//!   None needs a long sum: `r` is tiny, or far above the mean of the binomial.
//! - R8, the exact values beyond the table (r = 11 … 5000) are the spec's. This file's
//!   plain `f64` sum confirms them up to r = 400; for r = 1000 and r = 5000 `0.95^n`
//!   underflows, so those two are taken from the spec as they stand.
//! - R10 timelines are built by hand. Item ids are arbitrary: the check takes no plan.
//! - Random inputs come from a local SplitMix64, seeded from a fixed list plus
//!   `support::seed()`.

#[path = "../properties/support/mod.rs"]
mod support;

use phrone_harness::owner::{
    Action, EngineEvent, Entry, Judgement, check_audit_rate, decide, unlock_rule,
};

// ---------------------------------------------------------------- helpers

/// SplitMix64: a local, deterministic source of test inputs.
struct Mix(u64);

impl Mix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A value in `0..bound` (`bound > 0`).
    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
}

/// Fixed seeds, plus the one from `tests/properties/support`: fixed by default, random
/// with `PHRONE_PROPTEST_RANDOM=1`, chosen by hand with `PHRONE_PROPTEST_SEED=<u64>`.
fn seeds() -> Vec<u64> {
    let extra = support::seed();
    eprintln!("seed from support: PHRONE_PROPTEST_SEED={extra}");
    vec![0, 1, 2, 42, 0xDEAD_BEEF, u64::MAX, extra]
}

/// `0.95^n` by repeated multiplication.
fn pow_095(n: u64) -> f64 {
    let mut p = 1.0_f64;
    for _ in 0..n {
        p *= 0.95;
    }
    p
}

/// `P(Bin(n, 0.05) ≤ r)`: term 0 is `0.95^n`, and each next term is the previous one
/// times `(n − i + 1) / i · 0.05 / 0.95`.
fn lower_tail(n: u64, r: u64) -> f64 {
    let mut term = pow_095(n);
    let mut sum = term;
    for i in 1..=r.min(n) {
        term *= (n - i + 1) as f64 / i as f64 * (0.05 / 0.95);
        sum += term;
    }
    sum
}

/// R8 by its closed form, for counts small enough for plain `f64` (`a + r` below 1000).
fn closed_form(a: u64, r: u64) -> bool {
    assert!(a + r < 1000, "oracle: counts too large for the plain loop");
    let p = lower_tail(a + r + 1, r);
    assert!(
        (p - 0.05).abs() > 1e-9,
        "oracle: a={a} r={r} is too close to 0.05 to call in f64"
    );
    a + r >= 50 && p <= 0.05
}

/// R8 for large counts, only where it is certain without the binomial sum.
///
/// Let `X ~ Bin(n, 0.05)` with mean `m` and standard deviation `s`. Cantelli's
/// inequality gives `P(X ≤ m − k·s) ≤ 1 / (1 + k²)` and `P(X ≤ m + k·s) ≥ 1 − 1 / (1 + k²)`.
/// So `r ≤ m − 5·s` means the sum is at most 1/26 (the rule holds), and `r ≥ m + s`
/// means it is at least 1/2 (the rule fails). In between this returns `None`.
fn certain(a: u64, r: u64) -> Option<bool> {
    // `n` in `f64`, so that the oracle itself cannot overflow near `u64::MAX`.
    let n = a as f64 + r as f64 + 1.0;
    let mean = 0.05 * n;
    let sd = (n * 0.05 * 0.95).sqrt();
    let z = (r as f64 - mean) / sd;
    if z <= -5.0 {
        assert!(
            a.saturating_add(r) >= 50,
            "oracle: five deviations below the mean needs n ≥ 475"
        );
        Some(true)
    } else if z >= 1.0 {
        Some(false)
    } else {
        None
    }
}

/// The R10 test level.
const LEVEL: f64 = 5e-7;

/// `(P(X ≤ a), P(X ≥ a))` for `X ~ Bin(n, 0.05)`, each summed term by term.
fn tails(n: u64, a: u64) -> (f64, f64) {
    let mut term = pow_095(n);
    let (mut le, mut ge) = (0.0_f64, 0.0_f64);
    for i in 0..=n {
        if i > 0 {
            term *= (n - i + 1) as f64 / i as f64 * (0.05 / 0.95);
        }
        if i <= a {
            le += term;
        }
        if i >= a {
            ge += term;
        }
    }
    (le, ge)
}

/// R10 by its definition: accepted unless one of the two tails is below the level.
fn audit_rate_ok(n: u64, a: u64) -> bool {
    let (le, ge) = tails(n, a);
    for tail in [le, ge] {
        assert!(
            (tail / LEVEL - 1.0).abs() > 1e-6,
            "oracle: N={n} A={a} is too close to the level to call in f64"
        );
    }
    !(le < LEVEL || ge < LEVEL)
}

fn auto(k: u64) -> Entry {
    Entry::Engine(EngineEvent::AutoConfirmed {
        item: format!("i{k}"),
        category: "process".to_string(),
    })
}

fn audit_of(k: u64, action: Action) -> Entry {
    Entry::Reviewed {
        week: 1,
        item: format!("i{k}"),
        action,
        audit: true,
    }
}

/// `n` auto-confirmed items, then audits (all accepted) of the first `a` of them.
fn audit_timeline(n: u64, a: u64) -> Vec<Entry> {
    let mut t: Vec<Entry> = (0..n).map(auto).collect();
    t.extend((0..a).map(|k| audit_of(k, Action::Accept)));
    t
}

#[track_caller]
fn assert_audit_rate(what: &str, timeline: &[Entry], want_ok: bool) {
    let got = check_audit_rate(timeline);
    assert_eq!(got.is_ok(), want_ok, "{what}: got {got:?}");
}

// ---------------------------------------------------------------- R1 (review policy)

#[test]
fn r1_correct_is_accepted() {
    assert_eq!(decide(Judgement::Correct, false), Action::Accept);
}

#[test]
fn r1_partly_right_is_edited() {
    assert_eq!(decide(Judgement::PartlyRight, false), Action::Edit);
}

#[test]
fn r1_wrong_is_rejected() {
    assert_eq!(decide(Judgement::Wrong, false), Action::Reject);
}

#[test]
fn r1_low_value_is_skipped_whatever_the_judgement() {
    for judgement in [Judgement::Correct, Judgement::PartlyRight, Judgement::Wrong] {
        assert_eq!(decide(judgement, true), Action::Skip, "{judgement:?}");
    }
}

/// The reading asked in Y19 (2): a wrong, low-value item is skipped, not rejected.
#[test]
fn r1_skip_wins_over_reject() {
    assert_eq!(decide(Judgement::Wrong, true), Action::Skip);
    assert_ne!(decide(Judgement::Wrong, true), Action::Reject);
}

/// Pure: the same input always gives the same action, in any order of calls.
#[test]
fn r1_decide_is_pure_and_never_random() {
    let table = [
        (Judgement::Correct, false, Action::Accept),
        (Judgement::PartlyRight, false, Action::Edit),
        (Judgement::Wrong, false, Action::Reject),
        (Judgement::Correct, true, Action::Skip),
        (Judgement::PartlyRight, true, Action::Skip),
        (Judgement::Wrong, true, Action::Skip),
    ];
    for round in 0..200 {
        for step in 0..table.len() {
            let (judgement, low_value, want) = table[(step * 5 + round) % table.len()];
            assert_eq!(
                decide(judgement, low_value),
                want,
                "round {round}: {judgement:?}, low value {low_value}"
            );
        }
    }
}

// ---------------------------------------------------------------- R8 (unlock rule)

/// `(r, smallest a that unlocks)`, copied from the table in R8.
const UNLOCK_TABLE: [(u64, u64); 11] = [
    (0, 58),
    (1, 91),
    (2, 121),
    (3, 149),
    (4, 176),
    (5, 202),
    (6, 227),
    (7, 252),
    (8, 277),
    (9, 301),
    (10, 325),
];

#[test]
fn r8_unlock_boundaries_match_the_table() {
    // The oracle of this file agrees with the spec's table.
    for (r, a) in UNLOCK_TABLE {
        assert!(closed_form(a, r), "oracle: a={a} r={r} must unlock");
        assert!(!closed_form(a - 1, r), "oracle: a={} r={r} must not", a - 1);
    }
    for (r, a) in UNLOCK_TABLE {
        assert!(unlock_rule(a, r), "a={a} r={r} must unlock");
        assert!(
            !unlock_rule(a - 1, r),
            "a={} r={r} is one accept short and must not unlock",
            a - 1
        );
    }
}

/// `(r, smallest a that unlocks)`: the further exact values listed under the table in R8.
const UNLOCK_BEYOND_THE_TABLE: [(u64, u64); 7] = [
    (11, 349),
    (50, 1209),
    (100, 2252),
    (200, 4284),
    (400, 8272),
    (1000, 20044),
    (5000, 97298),
];

#[test]
fn r8_unlock_boundaries_beyond_the_table_match_the_spec() {
    // The closed form in plain `f64` agrees with the spec where it can be summed
    // (`0.95^n` underflows above some 13 000).
    for (r, a) in UNLOCK_BEYOND_THE_TABLE {
        if a + r < 10_000 {
            let unlocks = lower_tail(a + r + 1, r);
            let one_less = lower_tail(a + r, r);
            assert!(unlocks < 0.05 - 1e-9, "oracle: a={a} r={r} gives {unlocks}");
            assert!(
                one_less > 0.05 + 1e-9,
                "oracle: a={} r={r} gives {one_less}",
                a - 1
            );
        }
    }
    for (r, a) in UNLOCK_BEYOND_THE_TABLE {
        assert!(unlock_rule(a, r), "a={a} r={r} must unlock");
        assert!(
            !unlock_rule(a - 1, r),
            "a={} r={r} is one accept short and must not unlock",
            a - 1
        );
    }
}

#[test]
fn r8_fifty_reviews_are_not_enough() {
    assert!(!unlock_rule(50, 0), "50 clean accepts must not unlock");
    assert!(!unlock_rule(49, 1), "49 accepts and 1 edit must not unlock");
}

#[test]
fn r8_nothing_reviewed_does_not_unlock() {
    for r in [0, 1, 500] {
        assert!(!closed_form(0, r), "oracle: a=0 r={r}");
    }
    assert!(!unlock_rule(0, 0));
    assert!(!unlock_rule(0, 1));
    assert!(
        !unlock_rule(0, 500),
        "only edits and rejects must not unlock"
    );
}

/// Every pair with `a ≤ 420` and `r ≤ 14` against the closed form of R8.
#[test]
fn r8_matches_the_closed_form_on_a_grid() {
    let mut grid: Vec<(u64, u64, bool)> = Vec::new();
    for r in 0..=14 {
        for a in 0..=420 {
            grid.push((a, r, closed_form(a, r)));
        }
    }
    for (a, r, want) in grid {
        assert_eq!(unlock_rule(a, r), want, "a={a} r={r}");
    }
}

/// Mostly edits and rejects: the sum is close to 1, far above 0.05.
#[test]
fn r8_many_edits_and_rejects_do_not_unlock() {
    let cases = [(10, 60), (58, 58), (100, 100), (325, 30), (300, 500)];
    for (a, r) in cases {
        assert!(!closed_form(a, r), "oracle: a={a} r={r}");
    }
    for (a, r) in cases {
        assert!(!unlock_rule(a, r), "a={a} r={r} must not unlock");
    }
}

/// For a fixed `r`, once the rule holds it holds for every larger `a`.
#[test]
fn r8_monotone_in_accepts_for_a_fixed_r() {
    let rs = [0, 1, 2, 5, 10, 11, 14, 20, 50, 100, 1000];
    // Each scan ends at a value that unlocks for certain.
    for r in rs {
        let last = 1000 * (r + 10);
        assert_eq!(certain(last, r), Some(true), "oracle: a={last} r={r}");
    }
    for r in rs {
        let last = 1000 * (r + 10);
        let mut unlocked_at: Option<u64> = None;
        let mut a = 0_u64;
        // Every value up to 2 500, then in strides.
        while a <= last {
            let now = unlock_rule(a, r);
            if let Some(first) = unlocked_at {
                assert!(now, "r={r}: unlocked at a={first} but locked at a={a}");
            } else if now {
                unlocked_at = Some(a);
            }
            a += if a < 2500 { 1 } else { 997 };
        }
        // Not a constant: locked with no accepts, unlocked with very many.
        assert!(!unlock_rule(0, r), "r={r}: no accepts must not unlock");
        assert!(unlock_rule(last, r), "r={r}: a={last} must unlock");
        assert!(
            unlocked_at.is_some(),
            "r={r}: never unlocked up to a={last}"
        );
    }
}

/// For a fixed `a`, once the rule fails it fails for every larger `r`.
#[test]
fn r8_monotone_the_other_way_in_edits_and_rejects() {
    let accepts = [0, 49, 57, 58, 90, 91, 200, 325, 349, 1000, 5000, 20_000];
    // With more edits and rejects than accepts it is locked for certain.
    for a in accepts {
        let far = a + 1200;
        assert_eq!(certain(a, far), Some(false), "oracle: a={a} r={far}");
    }
    for a in accepts {
        let far = a + 1200;
        let mut locked_at: Option<u64> = None;
        for r in 0..=1200 {
            let now = unlock_rule(a, r);
            if let Some(first) = locked_at {
                assert!(!now, "a={a}: locked at r={first} but unlocked at r={r}");
            } else if !now {
                locked_at = Some(r);
            }
        }
        assert!(!unlock_rule(a, far), "a={a} r={far} must not unlock");
    }
    // Not a constant: these unlock with no edits or rejects (R8 table, r = 0).
    for a in [58, 91, 325, 20_000] {
        assert!(unlock_rule(a, 0), "a={a} r=0 must unlock");
    }
}

/// Seeded pairs around the boundary: more accepts never lock, more rejects never unlock.
#[test]
fn r8_monotone_on_seeded_pairs() {
    for seed in seeds() {
        let mut rng = Mix(seed);
        for _ in 0..400 {
            let a = rng.below(3000);
            let r = rng.below(a / 12 + 3);
            let more_a = a + 1 + rng.below(500);
            let more_r = r + 1 + rng.below(40);
            let base = unlock_rule(a, r);
            if base {
                assert!(
                    unlock_rule(more_a, r),
                    "seed {seed}: ({a}, {r}) unlocks but ({more_a}, {r}) does not"
                );
            } else {
                assert!(
                    !unlock_rule(a, more_r),
                    "seed {seed}: ({a}, {r}) is locked but ({a}, {more_r}) unlocks"
                );
            }
        }
    }
}

/// The two examples in R8.
#[test]
fn r8_stays_correct_for_large_counts() {
    assert_eq!(certain(100_000, 0), Some(true), "oracle");
    assert_eq!(certain(100_000, 10_000), Some(false), "oracle");

    assert!(unlock_rule(100_000, 0), "a=100 000, r=0 must unlock");
    assert!(
        !unlock_rule(100_000, 10_000),
        "a=100 000, r=10 000 must not unlock"
    );
}

/// More large counts, where plain `f64` powers underflow and binomials overflow.
#[test]
fn r8_large_counts_far_from_the_boundary() {
    let cases = [
        (1_000_000, 0, true),
        (10_000_000, 0, true),
        (1_000_000, 40_000, true),
        (1_000_000, 60_000, false),
        (2_000_000, 90_000, true),
        (2_000_000, 120_000, false),
        (20_000, 500, true),
        (20_000, 1500, false),
    ];
    for (a, r, want) in cases {
        assert_eq!(certain(a, r), Some(want), "oracle: a={a} r={r}");
    }
    for (a, r, want) in cases {
        assert_eq!(unlock_rule(a, r), want, "a={a} r={r}");
    }
}

/// Seeded large pairs, asserted wherever Cantelli's inequality decides the rule.
#[test]
fn r8_large_counts_on_seeded_pairs() {
    for seed in seeds() {
        let mut rng = Mix(seed);
        let mut decided: Vec<(u64, u64, bool)> = Vec::new();
        for _ in 0..40 {
            let a = 1000 + rng.below(1_500_000);
            let r = rng.below(a / 10 + 1);
            if let Some(want) = certain(a, r) {
                decided.push((a, r, want));
            }
        }
        let unlocking = decided.iter().filter(|(_, _, want)| *want).count();
        assert!(
            unlocking >= 5 && decided.len() - unlocking >= 5,
            "seed {seed}: the sample must hold both outcomes, got {unlocking} of {}",
            decided.len()
        );
        for (a, r, want) in decided {
            assert_eq!(unlock_rule(a, r), want, "seed {seed}: a={a} r={r}");
        }
    }
}

/// R8: "Sums of counts saturate; no input overflows or panics."
///
/// Every pair here answers at once: there are next to no edits and rejects to sum
/// over, or far more of them than the mean of the binomial allows.
#[test]
fn r8_counts_saturate_and_no_input_overflows() {
    let cases = [
        (u64::MAX, 0, true),
        (u64::MAX, u64::MAX, false),
        (0, u64::MAX, false),
        // `a + r` alone is already past `u64::MAX`.
        (u64::MAX, 1, true),
        (u64::MAX, 10, true),
        (1 << 63, 1 << 63, false),
        (u64::MAX - 1, u64::MAX, false),
    ];
    for (a, r, want) in cases {
        assert_eq!(certain(a, r), Some(want), "oracle: a={a} r={r}");
    }
    for (a, r, want) in cases {
        assert_eq!(unlock_rule(a, r), want, "a={a} r={r}");
    }
}

// ---------------------------------------------------------------- R10 (audit rate)

/// `(N, smallest accepted A, largest accepted A)`, copied from the table in R10.
const AUDIT_TABLE: [(u64, u64, u64); 8] = [
    (5, 0, 4),
    (20, 0, 8),
    (100, 0, 19),
    (282, 0, 35),
    (283, 1, 35),
    (400, 3, 44),
    (1000, 20, 87),
    (1200, 27, 100),
];

#[test]
fn r10_accepted_audit_counts_match_the_table() {
    // The oracle of this file agrees with the spec's table for every A.
    for (n, lo, hi) in AUDIT_TABLE {
        for a in 0..=n {
            assert_eq!(
                audit_rate_ok(n, a),
                (lo..=hi).contains(&a),
                "oracle against the table: N={n} A={a}"
            );
        }
    }
    for (n, lo, hi) in AUDIT_TABLE {
        // Every A up to a little above the range, plus the middle and the end.
        let mut probes: Vec<u64> = (0..=(hi + 6).min(n)).collect();
        probes.extend([n / 2, n - 1, n]);
        for a in probes {
            assert_audit_rate(
                &format!("N={n} A={a}"),
                &audit_timeline(n, a),
                (lo..=hi).contains(&a),
            );
        }
    }
}

/// Every `N ≤ 64` with every `A ≤ N`, against the two-sided exact test.
#[test]
fn r10_matches_the_exact_two_sided_test_for_small_n() {
    let mut grid: Vec<(u64, u64, bool)> = Vec::new();
    for n in 0..=64 {
        for a in 0..=n {
            grid.push((n, a, audit_rate_ok(n, a)));
        }
    }
    for (n, a, want) in grid {
        assert_audit_rate(&format!("N={n} A={a}"), &audit_timeline(n, a), want);
    }
}

#[test]
fn r10_no_auto_confirms_and_no_audits_pass() {
    assert_audit_rate("empty timeline", &[], true);

    let plain = vec![
        Entry::Asked {
            week: 1,
            ask: "w1-s1-a1".to_string(),
            recalled: None,
            accepted: false,
        },
        Entry::Reviewed {
            week: 1,
            item: "w1-s1-i1".to_string(),
            action: Action::Accept,
            audit: false,
        },
        Entry::Engine(EngineEvent::LearningUpdated {
            loop_no: 3,
            inputs: vec!["w1-s1-i1".to_string()],
        }),
    ];
    assert_audit_rate("no auto-confirm, no audit", &plain, true);
}

/// The honest limit in R10: silence is caught only from 283 auto-confirmed items.
#[test]
fn r10_never_auditing_passes_up_to_282_auto_confirms() {
    let ns = [1, 20, 100, 282];
    for n in ns {
        assert!(audit_rate_ok(n, 0), "oracle: N={n} A=0");
    }
    for n in ns {
        assert_audit_rate(&format!("N={n} A=0"), &audit_timeline(n, 0), true);
    }
}

#[test]
fn r10_never_auditing_is_rejected_from_283_auto_confirms() {
    let ns = [283, 284, 400, 1000];
    for n in ns {
        assert!(!audit_rate_ok(n, 0), "oracle: N={n} A=0");
    }
    for n in ns {
        assert_audit_rate(&format!("N={n} A=0"), &audit_timeline(n, 0), false);
    }
}

#[test]
fn r10_auditing_everything_is_rejected() {
    let ns = [5, 6, 20, 100, 400];
    for n in ns {
        assert!(!audit_rate_ok(n, n), "oracle: N=A={n}");
    }
    for n in ns {
        assert_audit_rate(&format!("N=A={n}"), &audit_timeline(n, n), false);
    }
}

/// Four audits out of four have probability 6.25e-6, above the level: too few to tell.
#[test]
fn r10_auditing_everything_passes_while_there_is_too_little_to_tell() {
    let ns = [1, 2, 3, 4];
    for n in ns {
        assert!(audit_rate_ok(n, n), "oracle: N=A={n}");
    }
    for n in ns {
        assert_audit_rate(&format!("N=A={n}"), &audit_timeline(n, n), true);
    }
}

#[test]
fn r10_about_one_audit_in_twenty_passes() {
    let cases = [(20, 1), (100, 5), (283, 14), (400, 20), (1000, 50)];
    for (n, a) in cases {
        assert!(audit_rate_ok(n, a), "oracle: N={n} A={a}");
    }
    for (n, a) in cases {
        assert_audit_rate(&format!("N={n} A={a}"), &audit_timeline(n, a), true);
    }
}

/// `N = 0` passes only with `A = 0`.
#[test]
fn r10_an_audit_without_any_auto_confirm_is_rejected() {
    assert!(audit_rate_ok(0, 0), "oracle: N=0 A=0");
    assert!(!audit_rate_ok(0, 1), "oracle: N=0 A=1");

    assert_audit_rate("N=0 A=0", &audit_timeline(0, 0), true);
    assert_audit_rate("N=0 A=1", &audit_timeline(0, 1), false);

    // Reviews without the audit mark are not audits: N = 0 and A = 0 still.
    let plain = Entry::Reviewed {
        week: 1,
        item: "i0".to_string(),
        action: Action::Accept,
        audit: false,
    };
    assert_audit_rate(
        "N=0 A=0 and a plain review",
        std::slice::from_ref(&plain),
        true,
    );
    assert_audit_rate(
        "N=0 A=1 and a plain review",
        &[plain, audit_of(0, Action::Accept)],
        false,
    );
}

/// `A > N` is always an error: `P(Bin(N, 0.05) ≥ A) = 0`, below the level.
#[test]
fn r10_more_audits_than_auto_confirms_is_rejected() {
    let too_many = [(0, 1), (0, 3), (1, 2), (4, 5), (4, 40), (20, 21)];
    // The matching accepted inputs: every item audited, while that is too few to tell.
    let all_audited = [(0, 0), (1, 1), (4, 4)];
    for (n, a) in too_many {
        assert!(!audit_rate_ok(n, a), "oracle: N={n} A={a}");
    }
    for (n, a) in all_audited {
        assert!(audit_rate_ok(n, a), "oracle: N={n} A={a}");
    }

    for (n, a) in too_many {
        assert_audit_rate(&format!("N={n} A={a}"), &audit_timeline(n, a), false);
    }
    for (n, a) in all_audited {
        assert_audit_rate(&format!("N={n} A={a}"), &audit_timeline(n, a), true);
    }
}

/// `A` counts items with a `Reviewed` entry that has the audit mark, whatever its action.
#[test]
fn r10_only_reviews_with_the_audit_mark_count_as_audits() {
    let plain_reviews = |from: u64, count: u64| -> Vec<Entry> {
        (from..from + count)
            .map(|k| Entry::Reviewed {
                week: 1,
                item: format!("c{k}"),
                action: Action::Accept,
                audit: false,
            })
            .collect()
    };

    // N = 283 and one audit pass. 40 plain reviews must not turn A into 41.
    let mut t = audit_timeline(283, 1);
    t.extend(plain_reviews(0, 40));
    assert_audit_rate("283 auto-confirms, 1 audit, 40 plain reviews", &t, true);

    // N = 283 without audits fails. 5 plain reviews must not turn A into 5.
    let mut t = audit_timeline(283, 0);
    t.extend(plain_reviews(0, 5));
    assert_audit_rate("283 auto-confirms, 0 audits, 5 plain reviews", &t, false);

    // An audit counts whatever the owner answered.
    for action in [Action::Accept, Action::Edit, Action::Reject, Action::Skip] {
        let mut t = audit_timeline(283, 0);
        t.push(audit_of(0, action));
        assert_audit_rate(
            &format!("283 auto-confirms, 1 audit ({action:?})"),
            &t,
            true,
        );
    }
}

/// `A` is the number of distinct items with an audit entry, not the number of audit
/// entries: an audit that was skipped and shown again (R9 allows it) is still one item.
#[test]
fn r10_a_skipped_audit_shown_again_is_one_audited_item() {
    assert!(audit_rate_ok(283, 1), "oracle: N=283 A=1");
    assert!(!audit_rate_ok(283, 40), "oracle: N=283 A=40");

    // 283 auto-confirms. One item is skipped 39 times in its audit, then accepted.
    let mut t = audit_timeline(283, 0);
    t.extend((0..39).map(|_| audit_of(0, Action::Skip)));
    t.push(audit_of(0, Action::Accept));
    assert_audit_rate("283 auto-confirms, 40 audit entries for one item", &t, true);
}

/// The other way round: audit entries for one item do not add up to several items.
#[test]
fn r10_audit_entries_for_one_item_do_not_add_up() {
    assert!(!audit_rate_ok(400, 1), "oracle: N=400 A=1");
    assert!(audit_rate_ok(400, 3), "oracle: N=400 A=3");

    // 400 auto-confirms need 3 audited items. Three audit entries for one item are 1.
    let mut t = audit_timeline(400, 0);
    t.extend([
        audit_of(7, Action::Skip),
        audit_of(7, Action::Skip),
        audit_of(7, Action::Accept),
    ]);
    assert_audit_rate("400 auto-confirms, 3 audit entries for one item", &t, false);

    // The matching accepted input: three audit entries for three items.
    assert_audit_rate(
        "400 auto-confirms, 3 audited items",
        &audit_timeline(400, 3),
        true,
    );
}

/// 100 auto-confirms with 15 audited items, 5 of them skipped first and shown again:
/// 20 audit entries, and `A = 15`.
#[test]
fn r10_fifteen_audited_items_with_twenty_audit_entries_pass() {
    assert!(audit_rate_ok(100, 15), "oracle: N=100 A=15");
    assert!(!audit_rate_ok(100, 20), "oracle: N=100 A=20");

    let mut t: Vec<Entry> = (0..100).map(auto).collect();
    for k in 0..15 {
        if k < 5 {
            t.push(audit_of(k, Action::Skip));
        }
        t.push(audit_of(k, Action::Accept));
    }
    assert_eq!(t.len(), 120, "100 auto-confirms and 20 audit entries");
    assert_audit_rate("100 auto-confirms, 15 audited items", &t, true);

    // 20 audited items out of 100 are too many.
    assert_audit_rate(
        "100 auto-confirms, 20 audited items",
        &audit_timeline(100, 20),
        false,
    );
}

/// `N` counts `AutoConfirmed` entries only.
#[test]
fn r10_only_auto_confirms_count_as_n() {
    let noise = vec![
        Entry::Engine(EngineEvent::Earned {
            category: "process".to_string(),
        }),
        Entry::Engine(EngineEvent::Revoked {
            category: "process".to_string(),
        }),
        Entry::Engine(EngineEvent::LearningUpdated {
            loop_no: 1,
            inputs: vec!["i0".to_string()],
        }),
        Entry::Asked {
            week: 2,
            ask: "w2-s1-a1".to_string(),
            recalled: Some("i0".to_string()),
            accepted: true,
        },
    ];

    // 282 auto-confirms without audits pass. Other entries must not make it 283.
    let mut t = noise.clone();
    t.extend(audit_timeline(282, 0));
    t.extend(noise.clone());
    assert_audit_rate("282 auto-confirms and other entries", &t, true);

    // One more auto-confirm and it fails.
    t.push(auto(282));
    assert_audit_rate("283 auto-confirms and other entries", &t, false);
}

/// The check counts; the order of the entries does not change the verdict.
#[test]
fn r10_the_order_of_entries_does_not_matter() {
    let cases = [(400, 20, true), (400, 2, false), (400, 45, false)];
    for (n, a, want) in cases {
        assert_eq!(audit_rate_ok(n, a), want, "oracle: N={n} A={a}");
    }
    for (n, a, want) in cases {
        // Each audit right after its auto-confirm, instead of all audits at the end.
        let mut t = Vec::new();
        for k in 0..n {
            t.push(auto(k));
            if k < a {
                t.push(audit_of(k, Action::Accept));
            }
        }
        assert_audit_rate(&format!("interleaved N={n} A={a}"), &t, want);
    }
}
