//! T3 scenario runner (specs/T3/requirements.md R3, R4, R6, R7).
//!
//! Loads every `tests/scenarios/*.scenario` in the workspace, prints one line
//! per scenario (`PASS S<n>`, `PENDING S<n> (<reason>)`, `FAIL S<n>: ...`)
//! and the summary `scenarios: P passed, N pending, K skipped, F failed`
//! (`SKIP S<n>` and K: specs/T9d, decision 072), then fails if
//! any scenario failed or did not parse, or the ids are not exactly 1..=22.
//!
//! Step definitions come from `phrone_harness::steps::registry()` (C3 binds
//! the steps of S10); a scenario whose work package has not landed stays
//! `pending(...)`.

use std::path::Path;

use phrone_harness::scenario::{Outcome, check_ids, load_dir, skipped_in};

#[test]
fn scenarios() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/scenarios");
    assert!(dir.is_dir(), "scenario dir not readable: {}", dir.display());

    let registry = phrone_harness::steps::registry();
    let loaded = load_dir(&dir);

    // specs/T9d R3, R4 (decision 072): load-sensitive scenarios named by a
    // nested CI run; each is reported, never dropped silently.
    let var = |k: &str| std::env::var(k).ok();
    let skip = skipped_in(
        var("PHRONE_SKIP_SCENARIOS").as_deref(),
        var("PHRONE_CI_NESTED").as_deref(),
        var("PHRONE_SKIP_LOAD_SENSITIVE").as_deref(),
    );
    let (mut passed, mut pending, mut failed, mut skipped) = (0usize, 0usize, 0usize, 0usize);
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
                if skip.contains(&scenario.id) {
                    skipped += 1;
                    println!("SKIP S{} (load-sensitive, decision 072)", scenario.id);
                    continue;
                }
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

    println!("scenarios: {passed} passed, {pending} pending, {skipped} skipped, {failed} failed");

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
