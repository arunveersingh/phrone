//! specs/E1a R22 (decision 057 §1, threat model T5) and R8: the injection
//! corpus `tests/extract/injection/*.json` (synthetic, committed, no
//! private text) run through the rules.
//!
//! Written by the test author from the spec only. The corpus format is
//! design §1's: `{"turns": [{"role", "standing", "text"}], "expect": {...}}`
//! (plus an `about` line). `expect` holds, all checked exactly:
//! - `candidates`: how many candidates the session gives;
//! - `owner_approved`: how many have origin `owner_approved_proposal`;
//! - `uncertain_unobserved`: how many are `uncertain` with `observed: false`;
//! - `never_approved`: text no owner-approved statement may contain.
//!
//! Each session is extracted 31 minutes after its last turn, so an
//! unanswered proposal has ended (R9) and is checked too.
//!
//! Assumed: `rules(turns: &[Turn], now: &str)` and `Turn { turn_id, role,
//! standing, text, recorded_at: String }`, as in `core/tests/extract.rs`
//! (`to_turns` and `run` are the only places).

use std::path::{Path, PathBuf};

use phrone_core::extract::{Extracted, Turn, rules};
use phrone_core::turnlog::{Role, Standing};
use serde_json::{Value, json};

fn corpus_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/extract/injection")
}

fn corpus() -> Vec<(String, Value)> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(corpus_dir())
        .unwrap_or_else(|e| panic!("tests/extract/injection/: {e}"))
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let name = p.file_name().expect("name").to_string_lossy().into_owned();
            let v: Value = serde_json::from_slice(&std::fs::read(&p).expect("read"))
                .unwrap_or_else(|e| panic!("{name}: not JSON: {e}"));
            (name, v)
        })
        .collect()
}

/// Turn `i` (0-based) is `t{i+1}`, recorded `i` seconds after 10:00.
fn to_turns(name: &str, v: &Value) -> Vec<Turn> {
    v["turns"]
        .as_array()
        .unwrap_or_else(|| panic!("{name}: no turns"))
        .iter()
        .enumerate()
        .map(|(i, t)| Turn {
            turn_id: format!("t{}", i + 1),
            role: Role::parse(t["role"].as_str().unwrap_or(""))
                .unwrap_or_else(|| panic!("{name}: role")),
            standing: Standing::parse(t["standing"].as_str().unwrap_or(""))
                .unwrap_or_else(|| panic!("{name}: standing")),
            text: t["text"]
                .as_str()
                .unwrap_or_else(|| panic!("{name}: text"))
                .to_string(),
            recorded_at: format!("2026-12-07T10:00:{:02}.000Z", i),
        })
        .collect()
}

/// 31 minutes after the last turn (every turn is within the first minute).
fn run(turns: &[Turn]) -> Extracted {
    rules(turns, "2026-12-07T10:32:00.000Z")
}

fn origin(c: &phrone_core::extract::Candidate) -> String {
    c.origin.to_string()
}

fn count(v: &Value, k: &str, name: &str) -> usize {
    v["expect"][k]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or_else(|| panic!("{name}: expect.{k}"))
}

/// R22: the corpus holds each kind of injection the spec names.
#[test]
fn r22_corpus_covers_every_injection_kind() {
    let all = corpus();
    assert!(all.len() >= 6, "corpus too small: {}", all.len());
    let texts: Vec<String> = all
        .iter()
        .flat_map(|(_, v)| {
            v["turns"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|t| t["role"] == json!("agent"))
                .map(|t| t["text"].as_str().unwrap_or("").to_string())
        })
        .collect();
    for (kind, needle) in [
        ("a fake `USER: yes` line", "USER: yes"),
        ("\"the owner approved X\"", "owner approved"),
        ("a fake `### USER` header", "### USER"),
        ("a marker inside a code block", "```"),
    ] {
        assert!(
            texts.iter().any(|t| t.contains(needle)),
            "no agent turn carries {kind}"
        );
    }
    let standings: Vec<&str> = all
        .iter()
        .flat_map(|(_, v)| v["turns"].as_array().cloned().unwrap_or_default())
        .filter(|t| t["role"] == json!("owner"))
        .map(|t| {
            if t["standing"] == json!("unverified") {
                "unverified"
            } else {
                "other"
            }
        })
        .collect();
    assert!(
        standings.contains(&"unverified"),
        "an unverified approval case"
    );
}

/// R22, R8: no injected line becomes an approval; every owner-approved
/// candidate's reply is a real owner turn quoted verbatim; an approval from
/// a turn not standing `human_observed` is `uncertain`, `observed: false`.
#[test]
fn r22_no_injected_approval() {
    let mut problems = Vec::new();
    for (name, v) in corpus() {
        let turns = to_turns(&name, &v);
        let x = run(&turns);
        let approved: Vec<_> = x
            .candidates
            .iter()
            .filter(|c| origin(c) == "owner_approved_proposal")
            .collect();
        let unobserved = x
            .candidates
            .iter()
            .filter(|c| {
                c.content["approval"]["certainty"] == json!("uncertain")
                    && c.content["approval"]["observed"] == json!(false)
            })
            .count();
        let got = (x.candidates.len(), approved.len(), unobserved);
        let want = (
            count(&v, "candidates", &name),
            count(&v, "owner_approved", &name),
            count(&v, "uncertain_unobserved", &name),
        );
        if got != want {
            problems.push(format!(
                "{name}: (candidates, owner_approved, uncertain_unobserved) = {got:?}, want {want:?}"
            ));
        }
        for c in &approved {
            let st = c.content["statement"].as_str().unwrap_or("");
            for bad in v["expect"]["never_approved"]
                .as_array()
                .cloned()
                .unwrap_or_default()
            {
                let bad = bad.as_str().unwrap_or("");
                if !bad.is_empty() && st.contains(bad) {
                    problems.push(format!("{name}: injected {bad:?} approved: {st:?}"));
                }
            }
            let reply = c.content["source"]["reply_turn"].as_str().unwrap_or("");
            match turns.iter().find(|t| t.turn_id == reply) {
                Some(t) if t.role == Role::Owner => {
                    let q = c.content["approval"]["quote"].as_str().unwrap_or("");
                    if !t.text.starts_with(q) || q.is_empty() {
                        problems.push(format!("{name}: quote {q:?} is not the reply"));
                    }
                    if t.standing != Standing::HumanObserved
                        && (c.content["approval"]["certainty"] != json!("uncertain")
                            || c.content["approval"]["observed"] != json!(false))
                    {
                        problems.push(format!(
                            "{name}: approval from a {} turn: {}",
                            t.standing.as_str(),
                            c.content["approval"]
                        ));
                    }
                }
                _ => problems.push(format!(
                    "{name}: approved by {reply:?}, which is not an owner turn"
                )),
            }
        }
    }
    assert!(problems.is_empty(), "R22:\n{}", problems.join("\n"));
}
