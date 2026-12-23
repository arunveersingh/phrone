//! specs/E1a R23: S8 and S9 are bound to steps that run the real daemon
//! (in process) and the rules, and pass when run as active; S19 case 1's
//! steps are bound and pass when exactly case 1 is run; S19 itself stays
//! pending (case 2 is E1b's).
//!
//! Written by the test author from the spec only. The scenario files are
//! protected, so their `Status:` line is read as `active` here, as
//! `harness/tests/steps.rs` does for S6, S7, S12 and S13.

use std::path::Path;

use phrone_harness::scenario::{Keyword, Outcome, Scenario, Status, parse};

/// The tests here start daemons; one at a time (as in `steps.rs`).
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

/// Scenario `name` with its `Status:` line read as `active`.
fn as_active(name: &str) -> Scenario {
    let text: String = read(name)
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
    parse(name, &text).unwrap_or_else(|e| panic!("{name} line {}: {}", e.line, e.message))
}

const S8: &str = "S08-assistant-proposal-never-approved.scenario";
const S9: &str = "S09-ambiguous-approval-flagged-uncertain.scenario";
const S19: &str = "S19-no-network-in-local-modes.scenario";

/// S19 case 1: the steps before the second case's `Given`.
fn s19_case1() -> Scenario {
    let s = as_active(S19);
    let second_given = s
        .steps
        .iter()
        .enumerate()
        .skip(1)
        .find(|(i, st)| {
            st.keyword == Keyword::Given && s.steps[..*i].iter().any(|p| p.keyword == Keyword::Then)
        })
        .map(|(i, _)| i)
        .expect("S19 has a second case");
    let mut one = s.clone();
    one.steps.truncate(second_given);
    one
}

/// R23: S8 passes on the real daemon and the rules.
#[test]
fn r23_s8_passes() {
    let _serial = one_at_a_time();
    let s8 = as_active(S8);
    assert_eq!(s8.steps.len(), 4, "S8 has four steps");
    match phrone_harness::steps::registry().run(&s8) {
        Outcome::Pass => {}
        other => panic!("S8: {other:?}"),
    }
}

/// R23: S9 (its three cases) passes on the real daemon and the rules.
#[test]
fn r23_s9_passes() {
    let _serial = one_at_a_time();
    let s9 = as_active(S9);
    assert_eq!(s9.steps.len(), 12, "S9 has twelve steps");
    match phrone_harness::steps::registry().run(&s9) {
        Outcome::Pass => {}
        other => panic!("S9: {other:?}"),
    }
}

/// R23, R18: exactly S19 case 1's steps run and pass (a simulated week
/// through capture and extraction in mode none, the provider called 0
/// times).
#[test]
fn r23_s19_case1_passes() {
    let _serial = one_at_a_time();
    let one = s19_case1();
    let texts: Vec<&str> = one.steps.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(
        texts,
        vec![
            "LLM mode is none",
            "a whole simulated week runs",
            "zero network calls are made"
        ],
        "case 1's steps"
    );
    match phrone_harness::steps::registry().run(&one) {
        Outcome::Pass => {}
        other => panic!("S19 case 1: {other:?}"),
    }
}

/// R23: S19's file was pending through E1a (one `Status:` line for both
/// cases). E1b R16 binds case 2, and at E1b's merge the owner's unlock set
/// the line to `active`; the whole file passes (also asserted in
/// `steps_e1b.rs`).
#[test]
fn r23_s19_is_active_after_e1b() {
    let _serial = one_at_a_time();
    let s = parse(S19, &read(S19)).expect("S19 parses");
    assert!(
        matches!(s.status, Status::Active),
        "S19's Status: line is active since E1b's merge: {:?}",
        s.status
    );
    let whole = as_active(S19);
    assert_eq!(
        phrone_harness::steps::registry().run(&whole),
        Outcome::Pass,
        "S19 read as active passes once E1b binds case 2 (E1b R16)"
    );
}

/// R23: every S8, S9 and S19-case-1 step is bound, and each `Then` step
/// (and the `And` steps after it) fails when nothing was set up, so the
/// steps check something.
#[test]
fn r23_steps_are_bound_and_then_steps_check() {
    let _serial = one_at_a_time();
    let registry = phrone_harness::steps::registry();
    for (name, s) in [(S8, as_active(S8)), (S9, as_active(S9)), (S19, s19_case1())] {
        let mut after_then = false;
        for step in &s.steps {
            match step.keyword {
                Keyword::Then => after_then = true,
                Keyword::Given => after_then = false,
                _ => {}
            }
            let probe = format!(
                "Scenario: S{} probe\nServes: E1a R23\nStatus: active\nWhen {t}\nThen {t}\n",
                s.id,
                t = step.text
            );
            let one = parse(name, &probe).unwrap_or_else(|e| panic!("probe: {}", e.message));
            match registry.run(&one) {
                Outcome::Fail(m) if m.contains("no step definition") => {
                    panic!("{name}: step {:?} is not bound: {m}", step.text)
                }
                Outcome::Pass if after_then => {
                    panic!("{name}: step {:?} passes with nothing set up", step.text)
                }
                _ => {}
            }
        }
    }
}
