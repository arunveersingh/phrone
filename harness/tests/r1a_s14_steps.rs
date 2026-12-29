//! specs/R1a R21 (scenario S14; decisions 034, 065 §5; invariant I4): the
//! S14 steps are bound, with a fake presence check, and the scenario
//! passes when run as active.
//!
//! Written by the test author from the spec only (tests first, tier 1).
//! The scenario file is protected and its `Status:` line changes only with
//! the owner's unlock at merge (R21), so the text is read here and its
//! `Status:` line is replaced in memory by `Status: active`, as
//! `harness/tests/steps.rs` and `steps_e1a.rs` do for other scenarios.
//! Nothing under `tests/scenarios/` is written.

use std::path::Path;

use phrone_harness::scenario::{Keyword, Outcome, Scenario, Status, parse};

const S14: &str = "S14-hosts-disagree-you-choose.scenario";

/// The tests here may start daemons; one at a time (as in `steps.rs`).
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner())
}

fn read(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/scenarios")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// The scenario text with its `Status:` line replaced by `Status: active`.
fn as_active(name: &str) -> Scenario {
    let text = read(name);
    assert!(
        text.lines().any(|l| l.starts_with("Status:")),
        "{name} has a Status line"
    );
    let active: String = text
        .lines()
        .map(|l| {
            if l.starts_with("Status:") {
                "Status: active"
            } else {
                l
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    parse(name, &active).unwrap_or_else(|e| panic!("{name} line {}: {}", e.line, e.message))
}

/// specs/R1a R21: the S14 text parses as the approved scenario: id 14,
/// four steps (Given, When, Then, And), active once its Status is.
#[test]
fn r21_s14_text_is_the_approved_one() {
    let s = as_active(S14);
    assert_eq!(s.id, 14);
    assert_eq!(s.status, Status::Active);
    let kws: Vec<Keyword> = s.steps.iter().map(|st| st.keyword).collect();
    assert_eq!(
        kws,
        vec![Keyword::Given, Keyword::When, Keyword::Then, Keyword::And]
    );
}

/// specs/R1a R21: S14 passes on the step registry with its Status read as
/// active: two hosts answer one question differently, the owner is asked
/// to choose, neither answer wins silently.
#[test]
fn r21_s14_passes_when_active() {
    let _serial = one_at_a_time();
    let s = as_active(S14);
    match phrone_harness::steps::registry().run(&s) {
        Outcome::Pass => {}
        other => panic!("S14: {other:?}"),
    }
}
