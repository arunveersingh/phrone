//! T3 regression tests for the independent review's findings (A1, A2, A4, A5, B3).

use phrone_harness::scenario::{Outcome, Registry, World, parse};

fn active(steps: &str) -> String {
    format!("Scenario: S1 Title\nServes: d\nStatus: active\n{steps}")
}
fn ok(_w: &mut World, _t: &str) -> Result<(), String> {
    Ok(())
}
fn bad(_w: &mut World, _t: &str) -> Result<(), String> {
    Err("bad".into())
}

// A1: empty prefix would bind every step.
#[test]
#[should_panic(expected = "empty step prefix")]
fn a1_empty_prefix_is_rejected() {
    Registry::new().register("", ok);
}

// A1: a duplicate prefix would silently shadow the first binding.
#[test]
#[should_panic(expected = "duplicate step prefix")]
fn a1_duplicate_prefix_is_rejected() {
    let mut r = Registry::new();
    r.register("decision", bad);
    r.register("decision", ok);
}

// A1: a prefix binds only at a word boundary.
#[test]
fn a1_prefix_binds_only_at_word_boundary() {
    let mut r = Registry::new();
    r.register("the store", ok);
    let s = parse(
        "S01-x.scenario",
        &active("When the stores are empty\nThen the store is empty\n"),
    )
    .unwrap();
    match r.run(&s) {
        Outcome::Fail(m) => assert!(
            m.contains("no step definition for: the stores are empty"),
            "{m}"
        ),
        o => panic!("expected Fail, got {o:?}"),
    }
}

// A2: a lone carriage return must not hide a step inside another one.
#[test]
fn a2_control_characters_are_rejected() {
    let e = parse("S01-x.scenario", &active("When b\nThen c\rAnd d\n")).expect_err("must reject");
    assert_eq!(e.line, 5, "{e:?}");
}

// A4: file names must be S<two digits>-<slug>.scenario.
#[test]
fn a4_file_name_format_is_enforced() {
    let t = active("When a\nThen b\n");
    for bad_name in [
        "S001-a.scenario",
        "S1-a.scenario",
        "S01.scenario",
        "S01x.scenario",
        "S01-.scenario",
        "S01-A B.scenario",
    ] {
        assert!(parse(bad_name, &t).is_err(), "{bad_name} must be rejected");
    }
    assert!(parse("S01-a-b-2.scenario", &t).is_ok());
}

// A4: the id must be followed by whitespace and a title.
#[test]
fn a4_title_needs_separator() {
    let t = "Scenario: S1abc\nServes: d\nStatus: active\nWhen a\nThen b\n";
    assert_eq!(parse("S01-x.scenario", t).expect_err("must reject").line, 1);
}

// A4: pending reason may not contain parentheses.
#[test]
fn a4_pending_reason_without_parentheses() {
    for st in ["pending(a)(b)", "pending())", "pending(()"] {
        let t = format!("Scenario: S1 T\nServes: d\nStatus: {st}\nWhen a\nThen b\n");
        assert_eq!(parse("S01-x.scenario", &t).expect_err(st).line, 3, "{st}");
    }
}

// A5: every When needs a Then after it.
#[test]
fn a5_trailing_when_without_then_is_rejected() {
    assert!(parse("S01-x.scenario", &active("When b\nThen c\nWhen d\n")).is_err());
    assert!(parse("S01-x.scenario", &active("When b\nThen c\nWhen d\nAnd e\n")).is_err());
}

// B3: a Given after a Then starts a new case with fresh World state.
fn remember(w: &mut World, t: &str) -> Result<(), String> {
    w.log.push(t.to_string());
    Ok(())
}
fn log_has_one(w: &mut World, _t: &str) -> Result<(), String> {
    if w.log.len() == 1 {
        Ok(())
    } else {
        Err(format!("log = {:?}", w.log))
    }
}
#[test]
fn b3_given_after_then_resets_world() {
    let mut r = Registry::new();
    r.register("a plan", remember);
    r.register("you reply", ok);
    r.register("one thing is remembered", log_has_one);
    let s = parse(
        "S01-x.scenario",
        &active("Given a plan\nWhen you reply\nThen one thing is remembered\n\nGiven a plan\nWhen you reply\nThen one thing is remembered\n"),
    )
    .unwrap();
    assert_eq!(r.run(&s), Outcome::Pass);
}

// Mutation-testing follow-ups for the case rules.
fn line_err(steps: &str) -> usize {
    parse("S01-x.scenario", &active(steps))
        .expect_err("must reject")
        .line
}

#[test]
fn given_after_open_when_is_rejected() {
    assert_eq!(line_err("When a\nGiven b\nThen c\n"), 5);
}

#[test]
fn new_case_needs_its_own_when() {
    assert_eq!(line_err("Given a\nWhen b\nThen c\nGiven d\nThen e\n"), 8);
}

#[test]
fn and_after_then_still_starts_new_case_on_given() {
    assert_eq!(line_err("When a\nThen b\nAnd c\nGiven d\nThen e\n"), 8);
}

#[test]
fn scenario_with_only_given_steps_is_rejected() {
    assert!(parse("S01-x.scenario", &active("Given a\nGiven b\n")).is_err());
}

fn log_has_two(w: &mut World, _t: &str) -> Result<(), String> {
    if w.log.len() == 2 {
        Ok(())
    } else {
        Err(format!("log = {:?}", w.log))
    }
}
#[test]
fn givens_before_the_first_then_share_state() {
    let mut r = Registry::new();
    r.register("x", remember);
    r.register("y", remember);
    r.register("act", ok);
    r.register("two things are remembered", log_has_two);
    let s = parse(
        "S01-x.scenario",
        &active("Given x\nGiven y\nWhen act\nThen two things are remembered\n"),
    )
    .unwrap();
    assert_eq!(r.run(&s), Outcome::Pass);
}
