//! T9 R16: what the L5 skeleton cannot check yet.
//!
//! Every test here but one (T9c) is `#[ignore = "pending(...)"]`, so it is listed by
//! `cargo test --test owner_pending -- --ignored --list` and never passes silently: run
//! with `--ignored`, each one panics until its blocker is resolved and the body is
//! replaced by the real check.
//!
//! Choices beyond the spec:
//! - One test per bullet of R16, in the order of the spec.
//! - The pending bodies only call `pending`, so a run with `--ignored` shows the
//!   pending reason and nothing else.
//! - T9c (decision 056): the review-minutes test is active and uses
//!   `phrone_harness::owner`; the G4 test now waits for T6d.

use phrone_harness::owner::{
    PlanConfig, RefTarget, ReviewTimes, plan, review_load, review_report, run,
};

/// Fails loudly: a pending test must never pass vacuously.
fn pending(blocker: &str, what: &str) -> ! {
    panic!("pending({blocker}): {what} — not implemented yet");
}

/// The real autonomy engine behind `OwnerTarget`, under `check_l5` and
/// `check_audit_rate`; scenario S18.
#[test]
#[ignore = "pending(X1 earned autonomy)"]
fn r16_real_engine_under_check_l5_and_check_audit_rate_s18() {
    pending(
        "X1 earned autonomy",
        "OwnerTarget for the real engine; run the 8-week plan, then check_l5 and check_audit_rate; scenario S18",
    )
}

/// I9 on real `learning.updated` events, and the review load trending down through L1–L3.
#[test]
#[ignore = "pending(L1 learning loops)"]
fn r16_i9_on_real_learning_updates_and_review_load_trending_down() {
    pending(
        "L1 learning loops",
        "check_i9 on the real learning.updated events; weekly review load falls through L1–L3",
    )
}

/// Repeat-catch rate and wrong "already decided" on the real recall.
#[test]
#[ignore = "pending(K1 recall)"]
fn r16_repeat_catch_rate_and_wrong_recalls_on_the_real_recall() {
    pending(
        "K1 recall",
        "catch_rate and wrong_recall_share from a run against the real recall",
    )
}

/// The decision 037 targets, met before dogfooding.
#[test]
#[ignore = "pending(X2 dogfood check)"]
fn r16_decision_037_targets_met_before_dogfooding() {
    pending(
        "X2 dogfood check",
        "assert the decision 037 pass bars on the repeat-catch rate and the wrong recalls",
    )
}

/// Review minutes per week (T9c R5; decision 056 §1, assumed times). Active since T9c.
/// One clean category on the reference target: weeks 1–3 are 20 accepts each
/// (300 s, 5.0 min); after autonomy is earned in week 3, every later week costs less.
/// The decision 037 bar (≤ 10 min, falling through L1–L3) belongs to X2 and L1.
#[test]
fn r16_review_minutes_per_week() {
    let cfg = PlanConfig {
        weeks: 8,
        sessions_per_week: 5,
        items_per_session: 4,
        asks_per_session: 0,
        categories: vec!["process".to_string()],
        correct_pct: 100,
        partly_pct: 0,
        low_value_pct: 0,
        repeat_pct: 0,
    };
    for seed in [0_u64, 1, 2, 42, 0xDEAD_BEEF, u64::MAX] {
        let p = plan(seed, &cfg);
        let mut target = RefTarget::new(seed);
        let timeline = match run(&mut target, &p) {
            Ok(t) => t,
            Err(e) => panic!("seed {seed}: run failed: {e}"),
        };
        let load = review_load(&p, &timeline, &ReviewTimes::ASSUMED);
        assert_eq!(load.len(), 8, "seed {seed}");
        for (i, w) in load.iter().enumerate() {
            assert_eq!(w.week, i + 1, "seed {seed}");
        }
        for w in &load[..3] {
            assert_eq!(w.seconds, 300, "seed {seed}: week {}", w.week);
            assert_eq!(w.minutes(), 5.0, "seed {seed}: week {}", w.week);
        }
        for w in &load[3..] {
            assert!(
                w.seconds < 300,
                "seed {seed}: week {} costs {} s",
                w.week,
                w.seconds
            );
        }
        let report = review_report(&load, &ReviewTimes::ASSUMED);
        eprintln!("seed {seed}:\n{report}");
        assert!(report.contains("assumed (decision 056"), "{report}");
    }
}

/// Sessions built from the golden sets G1–G3 instead of synthetic ones.
#[test]
#[ignore = "pending(T6c golden set G3)"]
fn r16_sessions_built_from_golden_sets_g1_to_g3() {
    pending(
        "T6c golden set G3",
        "build the plan's sessions and gold labels from G1–G3 instead of synthetic items",
    )
}

/// Re-asks in new wordings from G4 (item T6d, decision 056 §3).
#[test]
#[ignore = "pending(T6d golden set G4)"]
fn r16_re_asks_in_new_wordings_from_g4() {
    pending(
        "T6d golden set G4",
        "take the wordings of repeat asks from G4 (item T6d, decision 056 §3) once it exists",
    )
}
