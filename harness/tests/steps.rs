//! specs/C3 R13 and S10: `phrone_harness::steps::registry()` binds every
//! step of S10. Each step text is run on its own; whatever else may happen,
//! the registry must not answer "no step definition" (the S10 run in
//! `scenarios.rs` checks what the Then steps assert).

use std::path::Path;

use phrone_harness::scenario::{Outcome, parse};

/// The tests of this file run one at a time (owner choice, 2026-12-06,
/// specs/D3/mutation.md "Load flakes"): S12 and S13 assert that a turn is
/// stored live within the shim's 35 ms deadline, and the other tests here
/// start daemons of their own; side by side, the deadline was missed in CI.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner())
}

#[test]
fn s10_every_step_has_a_definition() {
    let _serial = one_at_a_time();
    let name = "S10-rejected-candidate-never-evidence.scenario";
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/scenarios")
        .join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    let s10 = parse(name, &text).unwrap_or_else(|e| panic!("S10 line {}: {}", e.line, e.message));
    assert_eq!(s10.steps.len(), 4, "S10 has four steps");
    let registry = phrone_harness::steps::registry();
    for step in &s10.steps {
        let probe = format!(
            "Scenario: S10 probe\nServes: C3 R13\nStatus: active\nWhen {t}\nThen {t}\n",
            t = step.text
        );
        let one = parse(name, &probe).unwrap_or_else(|e| panic!("probe: {}", e.message));
        match registry.run(&one) {
            Outcome::Fail(m) if m.contains("no step definition") => {
                panic!(
                    "step {:?} (line {}) is not bound: {m}",
                    step.text, step.line
                )
            }
            Outcome::Pending(r) => panic!("probe for {:?} is pending: {r}", step.text),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------- C4 R21

/// Read and parse scenario `name`, with its `Status:` line read as
/// `active`: the scenario files are protected and their `Status:` line
/// changes only with the owner trailer (specs/C4 R21), so the steps are
/// checked here before that change lands.
fn as_active(name: &str) -> phrone_harness::scenario::Scenario {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/scenarios")
        .join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    let text: String = text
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

/// specs/C4 R21: S6 runs on the real core through `Ledger` writes and reads
/// and passes (fact revised: D1 and D2 flagged, D3 by `follows` only not).
#[test]
fn c4_r21_s6_passes_on_the_core() {
    let _serial = one_at_a_time();
    let s6 = as_active("S06-fact-revised-flags-dependents.scenario");
    assert_eq!(s6.steps.len(), 8, "S6 has eight steps");
    match phrone_harness::steps::registry().run(&s6) {
        Outcome::Pass => {}
        other => panic!("S6: {other:?}"),
    }
}

/// specs/C4 R21: S7 runs on the real core and passes (D1 superseded by D3:
/// D1 kept as history, D2 flagged, Q answered by D3).
#[test]
fn c4_r21_s7_passes_on_the_core() {
    let _serial = one_at_a_time();
    let s7 = as_active("S07-decision-superseded.scenario");
    assert_eq!(s7.steps.len(), 6, "S7 has six steps");
    match phrone_harness::steps::registry().run(&s7) {
        Outcome::Pass => {}
        other => panic!("S7: {other:?}"),
    }
}

/// specs/C4 R21: the S6 and S7 Then steps fail when what they check is
/// false (they are not bound to steps that always pass): each Then step and
/// the And steps after it, run on a world with nothing set up, fail without
/// "no step definition".
#[test]
fn c4_r21_s6_s7_then_steps_are_bound_and_check() {
    let _serial = one_at_a_time();
    for name in [
        "S06-fact-revised-flags-dependents.scenario",
        "S07-decision-superseded.scenario",
    ] {
        let s = as_active(name);
        let registry = phrone_harness::steps::registry();
        let first_then = s
            .steps
            .iter()
            .position(|st| st.keyword == phrone_harness::scenario::Keyword::Then)
            .unwrap_or_else(|| panic!("{name} has no Then"));
        // The Then step and the And steps after it.
        for step in &s.steps[first_then..] {
            let probe = format!(
                "Scenario: S{} probe\nServes: C4 R21\nStatus: active\nWhen {t}\nThen {t}\n",
                s.id,
                t = step.text
            );
            let one = parse(name, &probe).unwrap_or_else(|e| panic!("probe: {}", e.message));
            match registry.run(&one) {
                Outcome::Fail(m) if m.contains("no step definition") => {
                    panic!("{name}: step {:?} is not bound: {m}", step.text)
                }
                Outcome::Pass => panic!("{name}: step {:?} passes with nothing set up", step.text),
                _ => {}
            }
        }
    }
}

// ---------------------------------------------------------------- D2 R13, R14

/// specs/D2 R13: S12 runs on the real shim library and the real daemon
/// (`start_unbound`) and passes. Its `Status:` line stays pending until the
/// owner's unlock, so it is read as active here.
#[test]
fn d2_r13_s12_passes_on_the_shim_and_daemon() {
    let _serial = one_at_a_time();
    let s12 = as_active("S12-daemon-down-whole-session.scenario");
    assert_eq!(s12.steps.len(), 7, "S12 has seven steps");
    match phrone_harness::steps::registry().run(&s12) {
        Outcome::Pass => {}
        other => panic!("S12: {other:?}"),
    }
}

/// specs/D2 R14: S13 runs three host threads through the shim's delivery
/// code over socket pairs served by one in-process daemon, and passes.
#[test]
fn d2_r14_s13_passes_on_the_shim_and_daemon() {
    let _serial = one_at_a_time();
    let s13 = as_active("S13-three-hosts-busy.scenario");
    assert_eq!(s13.steps.len(), 4, "S13 has four steps");
    match phrone_harness::steps::registry().run(&s13) {
        Outcome::Pass => {}
        other => panic!("S13: {other:?}"),
    }
}

/// specs/D2 R13, R14: every S12 and S13 step is bound, and each Then step
/// (and the And steps after it) fails with nothing set up.
#[test]
fn d2_s12_s13_then_steps_are_bound_and_check() {
    let _serial = one_at_a_time();
    for name in [
        "S12-daemon-down-whole-session.scenario",
        "S13-three-hosts-busy.scenario",
    ] {
        let s = as_active(name);
        let registry = phrone_harness::steps::registry();
        let first_then = s
            .steps
            .iter()
            .position(|st| st.keyword == phrone_harness::scenario::Keyword::Then)
            .unwrap_or_else(|| panic!("{name} has no Then"));
        for (i, step) in s.steps.iter().enumerate() {
            let probe = format!(
                "Scenario: S{} probe\nServes: D2\nStatus: active\nWhen {t}\nThen {t}\n",
                s.id,
                t = step.text
            );
            let one = parse(name, &probe).unwrap_or_else(|e| panic!("probe: {}", e.message));
            match registry.run(&one) {
                Outcome::Fail(m) if m.contains("no step definition") => {
                    panic!("{name}: step {:?} is not bound: {m}", step.text)
                }
                Outcome::Pass if i >= first_then => {
                    panic!("{name}: step {:?} passes with nothing set up", step.text)
                }
                _ => {}
            }
        }
    }
}
