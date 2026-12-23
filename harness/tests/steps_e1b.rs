//! specs/E1b R16, R17 (decision 071 §3, §7; threat model T8): S19 case 2
//! ("Given LLM mode is local / When a whole simulated week runs / Then
//! zero network calls are made") runs on the real daemon in process, in
//! mode local, against the harness's fake runtime on loopback, and passes.
//! The daemon connects only to that runtime's loopback address and port,
//! and at least one model call happens. The whole S19 file, read as
//! active, passes; its `Status:` line stays pending (protected path; it
//! changes only with the owner's unlock at merge).
//!
//! Written by the test author from the spec only, before the
//! implementation. The scenario file is protected, so its `Status:` line
//! is read as `active` here, as `steps_e1a.rs` does.
//!
//! Names the implementer must follow:
//! - `harness/src/fake_runtime.rs` (design), `pub mod fake_runtime` in the
//!   harness: a loopback HTTP server bound to the literal `127.0.0.1:0`
//!   (or `[::1]:0`; `loopback_only.rs` checks the literal) answering
//!   `POST /v1/chat/completions` with canned answers (R17). This file does
//!   not call it directly.
//! - The existing S19 step functions in `phrone_harness::extract_steps`
//!   (`llm_mode`, `simulated_week`, `zero_network_calls`) also take mode
//!   `local`: `llm_mode` accepts "LLM mode is local"; `simulated_week`, in
//!   mode local, starts the fake runtime, runs the week, and extracts with
//!   `{"mode": "local", "model": <name>, "port": <the runtime's port>}`.
//!   At least one session of the week must have ended (E1a R9, R10) so
//!   the model is called.
//! - Accessors on `phrone_harness::extract_steps::ExtractWorld`:
//!   - `fn runtime_addr(&self) -> Option<std::net::SocketAddr>`: the fake
//!     runtime's address in mode local (`None` in mode none);
//!   - `fn model_calls(&self) -> usize`: requests the fake runtime
//!     received (0 in mode none);
//!   - `fn answer(&self) -> Option<&serde_json::Value>`: the extract
//!     answer once the week has run.
//! - `phroned::local::connected() -> Vec<std::net::SocketAddr>` (testing
//!   feature, exists): the harness must build `phroned` with its
//!   `testing` feature for these tests (today `harness/Cargo.toml` does
//!   not enable it).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;

use phrone_harness::extract_steps::{llm_mode, simulated_week, zero_network_calls};
use phrone_harness::scenario::{Keyword, Outcome, Scenario, Status, World, parse};

/// The tests here start daemons; one at a time (as in `steps_e1a.rs`).
/// It also keeps `phroned::local::connected()` (process-wide) readable as
/// "what this test added".
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner())
}

const S19: &str = "S19-no-network-in-local-modes.scenario";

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

/// S19 case 2: the steps from the second case's `Given` on.
fn s19_case2() -> Scenario {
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
    let mut two = s.clone();
    two.steps.drain(..second_given);
    two
}

/// The addresses the daemon's local client connected to since `before`.
fn connected_since(before: usize) -> Vec<SocketAddr> {
    let all = phroned::local::connected();
    all.get(before..).map(<[_]>::to_vec).unwrap_or_default()
}

fn is_literal_loopback(ip: IpAddr) -> bool {
    ip == IpAddr::V4(Ipv4Addr::LOCALHOST) || ip == IpAddr::V6(Ipv6Addr::LOCALHOST)
}

/// R16: case 2's steps are exactly the scenario's, and they pass when run
/// alone through the registry.
#[test]
fn r16_s19_case2_passes() {
    let _serial = one_at_a_time();
    let two = s19_case2();
    let texts: Vec<&str> = two.steps.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(
        texts,
        vec![
            "LLM mode is local",
            "a whole simulated week runs",
            "zero network calls are made"
        ],
        "case 2's steps"
    );
    let before = phroned::local::connected().len();
    match phrone_harness::steps::registry().run(&two) {
        Outcome::Pass => {}
        other => panic!("S19 case 2: {other:?}"),
    }
    let seen = connected_since(before);
    assert!(
        !seen.is_empty(),
        "S19 case 2 made no model call: the local mode was not exercised"
    );
    for a in &seen {
        assert!(
            is_literal_loopback(a.ip()),
            "the daemon connected to {a}, not 127.0.0.1 or ::1 (R6, R16)"
        );
    }
}

/// R16, R17: driving case 2's steps by hand, the daemon connected only to
/// the fake runtime's loopback address and port, once per model call, and
/// at least one model call happened; the answer is a local run's (R12).
#[test]
fn r16_s19_case2_connects_only_to_the_fake_runtime() {
    let _serial = one_at_a_time();
    let before = phroned::local::connected().len();
    let mut w = World::default();
    llm_mode(&mut w, "LLM mode is local").expect("Given LLM mode is local");
    simulated_week(&mut w, "a whole simulated week runs")
        .expect("When a whole simulated week runs");
    zero_network_calls(&mut w, "zero network calls are made")
        .expect("Then zero network calls are made");

    let x = w.extract.as_ref().expect("the steps set up an extraction");
    let runtime = x
        .runtime_addr()
        .expect("mode local runs against a fake runtime");
    assert!(
        is_literal_loopback(runtime.ip()),
        "the fake runtime is on {runtime}, not 127.0.0.1 or ::1 (R17)"
    );
    assert_ne!(runtime.port(), 0, "the fake runtime's real port");

    let seen = connected_since(before);
    assert!(
        !seen.is_empty(),
        "no model call was made in mode local (R16 needs at least one)"
    );
    for a in &seen {
        assert_eq!(
            *a, runtime,
            "the daemon connected to {a}, not the fake runtime {runtime} (R16)"
        );
    }
    let calls = x.model_calls();
    assert!(calls >= 1, "the fake runtime received {calls} requests");
    assert_eq!(
        seen.len(),
        calls,
        "one connection per model call (R7: Connection: close): {seen:?}"
    );

    let answer = x.answer().expect("the week ran and was extracted");
    for k in [
        "model_candidates",
        "model_dropped",
        "left_to_rules",
        "model_failed",
        "not_reached",
    ] {
        assert!(
            answer.get(k).is_some_and(serde_json::Value::is_u64),
            "the local run's answer lacks {k} (R12): {answer}"
        );
    }
    assert_eq!(
        answer["model_failed"],
        serde_json::json!(0),
        "every model call against the fake runtime succeeded: {answer}"
    );
}

/// R16: mode none (case 1) connects to nothing and calls no model.
#[test]
fn r16_s19_case1_connects_to_nothing() {
    let _serial = one_at_a_time();
    let before = phroned::local::connected().len();
    let mut w = World::default();
    llm_mode(&mut w, "LLM mode is none").expect("Given LLM mode is none");
    simulated_week(&mut w, "a whole simulated week runs")
        .expect("When a whole simulated week runs");
    zero_network_calls(&mut w, "zero network calls are made")
        .expect("Then zero network calls are made");
    let x = w.extract.as_ref().expect("the steps set up an extraction");
    assert_eq!(x.runtime_addr(), None, "mode none starts no runtime");
    assert_eq!(x.model_calls(), 0, "mode none calls no model");
    assert_eq!(
        connected_since(before),
        Vec::<SocketAddr>::new(),
        "mode none connected somewhere"
    );
}

/// R16: the whole S19 file passes (both cases); its `Status:` line was set
/// to `active` with the owner's unlock at E1b's merge.
#[test]
fn r16_whole_s19_passes_and_status_is_active() {
    let _serial = one_at_a_time();
    let s = parse(S19, &read(S19)).expect("S19 parses");
    assert!(
        matches!(s.status, Status::Active),
        "S19's Status: line is active since the owner's unlock at merge: {:?}",
        s.status
    );
    let whole = as_active(S19);
    assert_eq!(whole.steps.len(), 6, "S19 has six steps");
    match phrone_harness::steps::registry().run(&whole) {
        Outcome::Pass => {}
        other => panic!("S19 read as active: {other:?}"),
    }
}

/// R16: every S19 step is bound, and each `Then` step fails when nothing
/// was set up (as `steps_e1a.rs` checks for case 1).
#[test]
fn r16_steps_are_bound_and_then_steps_check() {
    let _serial = one_at_a_time();
    let registry = phrone_harness::steps::registry();
    let s = as_active(S19);
    let mut after_then = false;
    for step in &s.steps {
        match step.keyword {
            Keyword::Then => after_then = true,
            Keyword::Given => after_then = false,
            _ => {}
        }
        let probe = format!(
            "Scenario: S{} probe\nServes: E1b R16\nStatus: active\nWhen {t}\nThen {t}\n",
            s.id,
            t = step.text
        );
        let one = parse(S19, &probe).unwrap_or_else(|e| panic!("probe: {}", e.message));
        match registry.run(&one) {
            Outcome::Fail(m) if m.contains("no step definition") => {
                panic!("S19: step {:?} is not bound: {m}", step.text)
            }
            Outcome::Pass if after_then => {
                panic!("S19: step {:?} passes with nothing set up", step.text)
            }
            _ => {}
        }
    }
}

/// R16: in mode local, the Then step fails when the week did not run (no
/// extraction, no model call): it checks something. (The parser needs a
/// `When` before a `Then`; steps are bound by text, so the mode step is
/// given as the `When`, as `r16_steps_are_bound_and_then_steps_check`
/// builds its probes; the week still does not run.)
#[test]
fn r16_then_fails_in_mode_local_without_the_week() {
    let _serial = one_at_a_time();
    let probe = "Scenario: S19 probe\nServes: E1b R16\nStatus: active\n\
                 When LLM mode is local\nThen zero network calls are made\n";
    let one = parse(S19, probe).unwrap_or_else(|e| panic!("probe: {}", e.message));
    match phrone_harness::steps::registry().run(&one) {
        Outcome::Fail(m) => assert!(
            !m.contains("no step definition"),
            "the steps must be bound: {m}"
        ),
        other => panic!("mode local without the week must fail: {other:?}"),
    }
}
