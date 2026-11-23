//! specs/C3 R13 and S10: `phrone_harness::steps::registry()` binds every
//! step of S10. Each step text is run on its own; whatever else may happen,
//! the registry must not answer "no step definition" (the S10 run in
//! `scenarios.rs` checks what the Then steps assert).

use std::path::Path;

use phrone_harness::scenario::{Outcome, parse};

#[test]
fn s10_every_step_has_a_definition() {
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
