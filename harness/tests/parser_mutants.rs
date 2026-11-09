//! T3 tests added after mutation testing: behaviour of `parse` and `check_ids`
//! that the first test set did not pin down (R6 extensions, R7 message).

use phrone_harness::scenario::{check_ids, parse};

fn line_of(file: &str, text: &str) -> usize {
    match parse(file, text) {
        Ok(s) => panic!("expected a parse error, got {s:?}"),
        Err(e) => e.line,
    }
}

#[test]
fn duplicate_scenario_header_is_rejected() {
    let t = "Scenario: S1 A\nScenario: S1 B\nServes: d\nStatus: active\nWhen a\nThen b\n";
    assert_eq!(line_of("S01-x.scenario", t), 2);
}

#[test]
fn scenario_header_after_a_step_is_rejected() {
    let t = "Scenario: S1 A\nServes: d\nStatus: active\nWhen a\nScenario: S1 B\nThen b\n";
    assert_eq!(line_of("S01-x.scenario", t), 5);
}

#[test]
fn duplicate_serves_header_is_rejected() {
    let t = "Scenario: S1 A\nServes: d\nServes: e\nStatus: active\nWhen a\nThen b\n";
    assert_eq!(line_of("S01-x.scenario", t), 3);
}

#[test]
fn serves_header_after_a_step_is_rejected() {
    let t = "Scenario: S1 A\nServes: d\nStatus: active\nWhen a\nServes: e\nThen b\n";
    assert_eq!(line_of("S01-x.scenario", t), 5);
}

#[test]
fn duplicate_status_header_is_rejected() {
    let t = "Scenario: S1 A\nServes: d\nStatus: active\nStatus: pending(x)\nWhen a\nThen b\n";
    assert_eq!(line_of("S01-x.scenario", t), 4);
}

#[test]
fn status_header_after_a_step_is_rejected() {
    let t = "Scenario: S1 A\nServes: d\nStatus: active\nWhen a\nStatus: pending(x)\nThen b\n";
    assert_eq!(line_of("S01-x.scenario", t), 5);
}

#[test]
fn scenario_without_then_is_rejected() {
    let t = "Scenario: S1 A\nServes: d\nStatus: active\nGiven a\nWhen b\n";
    assert!(parse("S01-x.scenario", t).is_err());
}

#[test]
fn check_ids_names_missing_and_unexpected_ids() {
    let ids: Vec<u8> = (1..=23).filter(|&i| i != 11).collect();
    let e = check_ids(&ids).expect_err("must fail");
    assert!(e.contains("missing [S11]"), "{e}");
    assert!(e.contains("unexpected [S23]"), "{e}");
}
