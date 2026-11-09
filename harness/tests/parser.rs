//! T3 parser and registry tests (specs/T3/requirements.md R2, R4–R8).
//!
//! API from specs/T3/design.md. Names the design leaves open, chosen here:
//! - `Registry::new()` builds an empty registry; `World` is the step context type.
//! - `Status: active` is the header value for a non-pending scenario.
//! - `check_ids(&[u8]) -> Result<(), String>` is the R7 id-set check
//!   (exactly 1..=22, no duplicates).
//! - Line numbers are 1-based. A missing header is reported at the line of
//!   the first step (the header ended without it).

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use phrone_harness::scenario::{
    Keyword, Outcome, ParseError, Registry, Status, World, check_ids, load_dir, parse,
};

const GOOD: &str = "\
Scenario: S6 Fact \"single user\" revised
Serves: decision 031, invariant I7
Status: pending(C4 propagator)

# a comment
Given fact \"single user\" is active
And decision D1 assumes fact \"single user\"

When fact \"single user\" is revised
Then decision D1 is flagged needs review
";

fn active(id: u8, steps: &str) -> String {
    format!("Scenario: S{id} Title\nServes: decision 030\nStatus: active\n{steps}")
}

fn err(file: &str, text: &str) -> ParseError {
    match parse(file, text) {
        Ok(s) => panic!("expected a parse error, got {s:?}"),
        Err(e) => e,
    }
}

// ---------- R2: header and steps ----------

#[test]
fn r2_parses_header_and_steps() {
    let s = parse("S06-fact-revised.scenario", GOOD).expect("valid file");
    assert_eq!(s.id, 6);
    assert_eq!(s.title, "Fact \"single user\" revised");
    assert_eq!(s.serves, "decision 031, invariant I7");
    assert!(matches!(&s.status, Status::Pending(r) if r == "C4 propagator"));
    assert_eq!(s.steps.len(), 4);

    assert!(matches!(s.steps[0].keyword, Keyword::Given));
    assert_eq!(s.steps[0].text, "fact \"single user\" is active");
    assert_eq!(s.steps[0].line, 6);

    assert!(matches!(s.steps[1].keyword, Keyword::And));
    assert_eq!(s.steps[1].line, 7);

    assert!(matches!(s.steps[2].keyword, Keyword::When));
    assert_eq!(s.steps[2].text, "fact \"single user\" is revised");
    assert_eq!(s.steps[2].line, 9);

    assert!(matches!(s.steps[3].keyword, Keyword::Then));
    assert_eq!(s.steps[3].line, 10);
}

#[test]
fn r2_active_status() {
    let s = parse("S01-x.scenario", &active(1, "When a\nThen b\n")).expect("valid");
    assert!(matches!(s.status, Status::Active));
}

#[test]
fn r2_blank_lines_and_comments_are_not_steps() {
    let s = parse(
        "S01-x.scenario",
        &active(1, "\n# c1\n\nWhen a\n   \n# Then not a step\nThen b\n"),
    )
    .expect("valid");
    assert_eq!(s.steps.len(), 2);
}

// ---------- R6: malformed files, each with its line number ----------

#[test]
fn r6_missing_scenario_header() {
    let e = err(
        "S01-x.scenario",
        "Serves: decision 030\nStatus: active\nWhen a\nThen b\n",
    );
    assert_eq!(e.line, 3, "{e:?}");
}

#[test]
fn r6_missing_serves_header() {
    let e = err(
        "S01-x.scenario",
        "Scenario: S1 Title\nStatus: active\nWhen a\nThen b\n",
    );
    assert_eq!(e.line, 3, "{e:?}");
}

#[test]
fn r6_missing_status_header() {
    let e = err(
        "S01-x.scenario",
        "Scenario: S1 Title\nServes: decision 030\nWhen a\nThen b\n",
    );
    assert_eq!(e.line, 3, "{e:?}");
}

#[test]
fn r6_step_before_header() {
    let e = err(
        "S01-x.scenario",
        "Given a\nScenario: S1 Title\nServes: decision 030\nStatus: active\nWhen b\nThen c\n",
    );
    assert_eq!(e.line, 1, "{e:?}");
}

#[test]
fn r6_unknown_keyword() {
    let e = err(
        "S01-x.scenario",
        &active(1, "Given a\nBut b\nWhen c\nThen d\n"),
    );
    assert_eq!(e.line, 5, "{e:?}");
}

#[test]
fn r6_keywords_are_case_sensitive() {
    let e = err("S01-x.scenario", &active(1, "given a\nWhen c\nThen d\n"));
    assert_eq!(e.line, 4, "{e:?}");
}

#[test]
fn r6_then_before_any_when() {
    let e = err("S01-x.scenario", &active(1, "Given a\nThen b\nWhen c\n"));
    assert_eq!(e.line, 5, "{e:?}");
}

#[test]
fn r6_id_not_matching_file_name() {
    let e = err("S02-x.scenario", &active(3, "When a\nThen b\n"));
    assert_eq!(e.line, 1, "{e:?}");
}

#[test]
fn r6_duplicate_id_is_rejected() {
    let mut ids: Vec<u8> = (1..=22).collect();
    ids.push(5);
    let e = check_ids(&ids).expect_err("duplicate id must fail");
    assert!(!e.is_empty());
}

// ---------- R7: exactly the 22 approved ids ----------

#[test]
fn r7_check_ids_accepts_exactly_1_to_22_in_any_order() {
    let mut ids: Vec<u8> = (1..=22).collect();
    ids.reverse();
    assert_eq!(check_ids(&ids), Ok(()));
}

#[test]
fn r7_check_ids_rejects_fewer_or_more() {
    let fewer: Vec<u8> = (1..=21).collect();
    assert!(check_ids(&fewer).is_err());
    let more: Vec<u8> = (1..=23).collect();
    assert!(check_ids(&more).is_err());
    let missing_one: Vec<u8> = (1..=22).filter(|&i| i != 11).collect();
    assert!(check_ids(&missing_one).is_err());
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "phrone-harness-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn r7_directory_with_21_valid_files_is_rejected() {
    let dir = temp_dir("r7");
    for id in 1..=21u8 {
        fs::write(
            dir.join(format!("S{id:02}-s.scenario")),
            format!("Scenario: S{id} T\nServes: d\nStatus: pending(later)\nWhen a\nThen b\n"),
        )
        .expect("write");
    }
    let loaded = load_dir(&dir);
    assert_eq!(loaded.len(), 21);
    let ids: Vec<u8> = loaded
        .iter()
        .map(|(name, r)| r.as_ref().unwrap_or_else(|e| panic!("{name}: {e:?}")).id)
        .collect();
    assert!(check_ids(&ids).is_err(), "21 scenarios must be rejected");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn load_dir_sorts_by_name_and_reads_only_scenario_files() {
    let dir = temp_dir("load");
    let body =
        |id: u8| format!("Scenario: S{id} T\nServes: d\nStatus: pending(x)\nWhen a\nThen b\n");
    fs::write(dir.join("S02-b.scenario"), body(2)).unwrap();
    fs::write(dir.join("S01-a.scenario"), body(1)).unwrap();
    fs::write(dir.join("README.md"), "not a scenario").unwrap();
    fs::write(dir.join("S03-c.scenario.bak"), body(3)).unwrap();
    fs::create_dir_all(dir.join("S04-dir.scenario")).unwrap();
    let loaded = load_dir(&dir);
    let names: Vec<&str> = loaded.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, vec!["S01-a.scenario", "S02-b.scenario"]);
    let _ = fs::remove_dir_all(&dir);
}

// ---------- R4: pending is not executed ----------

static PENDING_CALLS: AtomicUsize = AtomicUsize::new(0);
fn count_pending(_w: &mut World, _t: &str) -> Result<(), String> {
    PENDING_CALLS.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

#[test]
fn r4_pending_scenario_is_not_executed() {
    let s = parse(
        "S01-x.scenario",
        "Scenario: S1 T\nServes: d\nStatus: pending(C4 propagator)\nWhen a\nThen b\n",
    )
    .unwrap();
    let mut reg = Registry::new();
    reg.register("a", count_pending);
    reg.register("b", count_pending);
    let out = reg.run(&s);
    assert!(
        matches!(&out, Outcome::Pending(r) if r == "C4 propagator"),
        "{out:?}"
    );
    assert_eq!(PENDING_CALLS.load(Ordering::SeqCst), 0);
}

#[test]
fn r4_pending_with_unbound_steps_is_still_pending() {
    let s = parse(
        "S01-x.scenario",
        "Scenario: S1 T\nServes: d\nStatus: pending(later)\nWhen nothing binds this\nThen nor this\n",
    )
    .unwrap();
    let out = Registry::new().run(&s);
    assert!(matches!(out, Outcome::Pending(_)), "{out:?}");
}

// ---------- R5: unbound step fails ----------

#[test]
fn r5_unbound_step_fails_with_its_text() {
    let s = parse(
        "S01-x.scenario",
        &active(1, "When the store is empty\nThen b\n"),
    )
    .unwrap();
    let out = Registry::new().run(&s);
    match out {
        Outcome::Fail(msg) => assert!(
            msg.contains("no step definition for: the store is empty"),
            "{msg}"
        ),
        other => panic!("expected Fail, got {other:?}"),
    }
}

// ---------- R8: exact-prefix registry ----------

static BOUND_CALLS: AtomicUsize = AtomicUsize::new(0);
fn ok_step(_w: &mut World, _t: &str) -> Result<(), String> {
    BOUND_CALLS.fetch_add(1, Ordering::SeqCst);
    Ok(())
}
fn failing_step(_w: &mut World, _t: &str) -> Result<(), String> {
    Err("decision D1 was not flagged".to_string())
}

#[test]
fn r8_registered_prefix_binds_and_passes() {
    let s = parse(
        "S01-x.scenario",
        &active(
            1,
            "Given the store holds 3 decisions\nWhen you ask \"gRPC or HTTP?\"\nThen a recall appears\n",
        ),
    )
    .unwrap();
    let mut reg = Registry::new();
    reg.register("the store holds", ok_step);
    reg.register("you ask", ok_step);
    reg.register("a recall appears", ok_step);
    let before = BOUND_CALLS.load(Ordering::SeqCst);
    let out = reg.run(&s);
    assert!(matches!(out, Outcome::Pass), "{out:?}");
    assert!(BOUND_CALLS.load(Ordering::SeqCst) >= before + 3);
}

#[test]
fn r8_prefix_is_exact_not_regex_or_case_insensitive() {
    let mut reg = Registry::new();
    reg.register("the store .*", ok_step);
    reg.register("A recall", ok_step);
    let s = parse(
        "S01-x.scenario",
        &active(1, "When the store holds 3\nThen a recall appears\n"),
    )
    .unwrap();
    match reg.run(&s) {
        Outcome::Fail(msg) => assert!(
            msg.contains("no step definition for: the store holds 3"),
            "{msg}"
        ),
        other => panic!("expected Fail, got {other:?}"),
    }
}

#[test]
fn r8_longer_step_text_than_prefix_is_needed() {
    let mut reg = Registry::new();
    reg.register("the store holds decisions", ok_step);
    let s = parse(
        "S01-x.scenario",
        &active(1, "When the store holds\nThen x\n"),
    )
    .unwrap();
    match reg.run(&s) {
        Outcome::Fail(msg) => assert!(
            msg.contains("no step definition for: the store holds"),
            "{msg}"
        ),
        other => panic!("expected Fail, got {other:?}"),
    }
}

#[test]
fn r8_failing_step_reports_the_step_and_why() {
    let mut reg = Registry::new();
    reg.register("fact is revised", ok_step);
    reg.register("D1 is flagged", failing_step);
    let s = parse(
        "S01-x.scenario",
        &active(1, "When fact is revised\nThen D1 is flagged needs review\n"),
    )
    .unwrap();
    match reg.run(&s) {
        Outcome::Fail(msg) => {
            assert!(msg.contains("D1 is flagged needs review"), "{msg}");
            assert!(msg.contains("decision D1 was not flagged"), "{msg}");
        }
        other => panic!("expected Fail, got {other:?}"),
    }
}

#[test]
fn r8_steps_after_a_failure_are_not_run() {
    static AFTER: AtomicUsize = AtomicUsize::new(0);
    fn after(_w: &mut World, _t: &str) -> Result<(), String> {
        AFTER.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    let mut reg = Registry::new();
    reg.register("first", failing_step);
    reg.register("second", after);
    let s = parse("S01-x.scenario", &active(1, "When first\nThen second\n")).unwrap();
    assert!(matches!(reg.run(&s), Outcome::Fail(_)));
    assert_eq!(AFTER.load(Ordering::SeqCst), 0);
}
