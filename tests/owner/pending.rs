//! T9 R16: what the L5 skeleton cannot check yet.
//!
//! Every test here is `#[ignore = "pending(...)"]`, so it is listed by
//! `cargo test --test owner_pending -- --ignored --list` and never passes silently: run
//! with `--ignored`, each one panics until its blocker is resolved and the body is
//! replaced by the real check.
//!
//! Choices beyond the spec:
//! - One test per bullet of R16, in the order of the spec. The two bullets blocked by
//!   `owner Y19` are two tests with the same `pending(owner Y19)` reason.
//! - The bodies only call `pending`. They do not touch `phrone_harness::owner`, so a
//!   run with `--ignored` shows the pending reason and nothing else.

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

/// Review minutes per week. The seconds per action are not decided.
#[test]
#[ignore = "pending(owner Y19)"]
fn r16_review_minutes_per_week() {
    pending(
        "owner Y19",
        "decide the seconds per accept, edit, reject and skip, then report review minutes per week",
    )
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

/// Re-asks in new wordings from G4. G4 has no backlog item.
#[test]
#[ignore = "pending(owner Y19)"]
fn r16_re_asks_in_new_wordings_from_g4() {
    pending(
        "owner Y19",
        "G4 has no backlog item; take the wordings of repeat asks from G4 once it exists",
    )
}
