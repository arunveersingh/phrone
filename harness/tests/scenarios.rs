//! T3 scenario runner (specs/T3/requirements.md R3, R4, R6, R7).
//!
//! Loads every `tests/scenarios/*.scenario` in the workspace, prints one line
//! per scenario (`PASS S<n>`, `PENDING S<n> (<reason>)`, `FAIL S<n>: ...`)
//! and the summary `scenarios: P passed, N pending, F failed`, then fails if
//! any scenario failed or did not parse, or the ids are not exactly 1..=22.
//!
//! Step definitions come from `phrone_harness::steps::registry()` (C3 binds
//! the steps of S10); a scenario whose work package has not landed stays
//! `pending(...)`.

use std::path::Path;

use phrone_harness::scenario::{Outcome, check_ids, load_dir};

#[test]
fn scenarios() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/scenarios");
    assert!(dir.is_dir(), "scenario dir not readable: {}", dir.display());

    let registry = phrone_harness::steps::registry();
    let loaded = load_dir(&dir);

    let (mut passed, mut pending, mut failed) = (0usize, 0usize, 0usize);
    let mut ids: Vec<u8> = Vec::new();
    let mut failures: Vec<String> = Vec::new();

    for (file_name, parsed) in &loaded {
        match parsed {
            Err(e) => {
                failed += 1;
                let line = format!("FAIL {file_name}: line {}: {}", e.line, e.message);
                println!("{line}");
                failures.push(line);
            }
            Ok(scenario) => {
                ids.push(scenario.id);
                match registry.run(scenario) {
                    Outcome::Pass => {
                        passed += 1;
                        println!("PASS S{}", scenario.id);
                    }
                    Outcome::Pending(reason) => {
                        pending += 1;
                        println!("PENDING S{} ({reason})", scenario.id);
                    }
                    Outcome::Fail(why) => {
                        failed += 1;
                        let line = format!("FAIL S{}: {why}", scenario.id);
                        println!("{line}");
                        failures.push(line);
                    }
                }
            }
        }
    }

    println!("scenarios: {passed} passed, {pending} pending, {failed} failed");

    assert!(
        failures.is_empty(),
        "scenario failures:\n{}",
        failures.join("\n")
    );
    if let Err(e) = check_ids(&ids) {
        panic!("scenario ids must be exactly S1..S22: {e}");
    }
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, (1..=22).collect::<Vec<u8>>());
}
