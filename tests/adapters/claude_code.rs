//! specs/D3 R17, design §7 (`tests/adapters/claude_code.rs`): L2 adapter
//! contracts for Claude Code (harness spec §3). Every fixture in
//! `tests/adapters/fixtures/claude-code/` (R11's format, redacted per R12)
//! is run through the built-in mapping and checked against its
//! `<name>.expect.json`: `{"role", "text", "session_id", "project"}` or
//! `{"lost": "<reason>"}`. Also R3 (the mapping used is the built-in one), R9
//! (the fixture with extra fields), R12 (fixtures hold no unredacted string).
//! The run through the `phrone` binary (R17, "at least one per host") is in
//! `cli/tests/hook.rs`: only the `phrone` package's tests can spawn its binary.
//!
//! Written by the test author from the spec only.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use phrone_core::adapter;
use serde_json::Value;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("tests")
        .join("adapters")
        .join("fixtures")
        .join("claude-code")
}

/// Every fixture file (not a sidecar), sorted.
fn fixtures() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir())
        .unwrap_or_else(|e| panic!("read {}: {e}", dir().display()))
        .map(|e| e.expect("entry").path())
        .filter(|p| {
            let n = p.file_name().expect("name").to_string_lossy().into_owned();
            n.ends_with(".json") && !n.ends_with(".expect.json")
        })
        .collect();
    v.sort();
    v
}

fn sidecar(p: &Path) -> PathBuf {
    let stem = p
        .file_name()
        .expect("name")
        .to_string_lossy()
        .trim_end_matches(".json")
        .to_string();
    p.with_file_name(format!("{stem}.expect.json"))
}

fn load(p: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display())))
        .unwrap_or_else(|e| panic!("{} is not JSON: {e}", p.display()))
}

/// The eight synthetic cases R17 lists, by file name.
const SYNTHETIC: [&str; 8] = [
    "synthetic-prompt.json",
    "synthetic-reply.json",
    "synthetic-prompt-extra-fields.json",
    "synthetic-no-project-dir.json",
    "synthetic-stop-no-reply.json",
    "synthetic-unknown-event.json",
    "synthetic-not-json.json",
    "synthetic-empty-prompt.json",
];

/// R17: the eight synthetic fixtures are there, each with a sidecar, and
/// every sidecar has its fixture.
#[test]
fn r17_synthetic_fixtures_and_sidecars_are_present() {
    let names: Vec<String> = fixtures()
        .iter()
        .map(|p| p.file_name().expect("n").to_string_lossy().into_owned())
        .collect();
    for s in SYNTHETIC {
        assert!(names.iter().any(|n| n == s), "{s} missing: {names:?}");
    }
    for p in fixtures() {
        assert!(sidecar(&p).is_file(), "{} has no sidecar", p.display());
    }
    for e in std::fs::read_dir(dir()).expect("ls") {
        let p = e.expect("e").path();
        let n = p.file_name().expect("n").to_string_lossy().into_owned();
        if let Some(stem) = n.strip_suffix(".expect.json") {
            assert!(
                p.with_file_name(format!("{stem}.json")).is_file(),
                "{n} has no fixture"
            );
        }
    }
}

/// R11 format: `{"v": 1, "host", "recorded_at", "stdin", "env"}` plus the
/// optional `stdin_utf8: false` / `stdin_json: false` flags; host matches the
/// folder.
#[test]
fn r11_fixtures_are_in_the_recorded_format() {
    for p in fixtures() {
        let v = load(&p);
        let o = v
            .as_object()
            .unwrap_or_else(|| panic!("{}: not an object", p.display()));
        for k in o.keys() {
            assert!(
                [
                    "v",
                    "host",
                    "recorded_at",
                    "stdin",
                    "env",
                    "stdin_utf8",
                    "stdin_json"
                ]
                .contains(&k.as_str()),
                "{}: unknown key {k}",
                p.display()
            );
        }
        assert_eq!(v["v"], serde_json::json!(1), "{}", p.display());
        assert_eq!(
            v["host"],
            serde_json::json!("claude-code"),
            "{}",
            p.display()
        );
        assert!(v["recorded_at"].is_string(), "{}", p.display());
        assert!(v["stdin"].is_string(), "{}", p.display());
        let env = v["env"]
            .as_object()
            .unwrap_or_else(|| panic!("{}: env", p.display()));
        let named = adapter::builtin("claude-code")
            .expect("built in")
            .env_names();
        for (k, val) in env {
            assert!(
                named.contains(&k.as_str()),
                "{}: env {k} not named by the mapping",
                p.display()
            );
            assert!(val.is_string(), "{}", p.display());
        }
    }
}

fn is_marker(s: &str) -> bool {
    s.strip_prefix("redacted-")
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

fn strings_outside_event(v: &Value, path: &str, out: &mut Vec<(String, String)>) {
    match v {
        Value::String(s) if path != "/hook_event_name" => out.push((path.to_string(), s.clone())),
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                strings_outside_event(x, &format!("{path}/{i}"), out);
            }
        }
        Value::Object(m) => {
            for (k, x) in m {
                strings_outside_event(x, &format!("{path}/{k}"), out);
            }
        }
        _ => {}
    }
}

/// R12 / R17: committed fixtures are redacted: every string of the payload
/// other than the event name, and every env value, is `redacted-<n>`.
// R12 keeps empty strings as `""` (they hold no words).
#[test]
fn r12_committed_fixtures_are_redacted() {
    for p in fixtures() {
        let v = load(&p);
        let stdin = v["stdin"].as_str().expect("stdin");
        match serde_json::from_str::<Value>(stdin) {
            Ok(payload) => {
                let mut strings = Vec::new();
                strings_outside_event(&payload, "", &mut strings);
                for (at, s) in strings {
                    assert!(
                        is_marker(&s) || s.is_empty(),
                        "{}: {at} = {s:?} is not redacted",
                        p.display()
                    );
                }
            }
            Err(_) => {
                assert_eq!(stdin, "redacted-0", "{}: non-JSON payload", p.display());
                assert_eq!(v["stdin_json"], serde_json::json!(false), "{}", p.display());
            }
        }
        for (k, val) in v["env"].as_object().expect("env") {
            assert!(
                is_marker(val.as_str().unwrap_or("")),
                "{}: env {k} is not redacted",
                p.display()
            );
        }
    }
}

/// R17: each fixture through the built-in mapping gives its `.expect.json`.
#[test]
fn r17_each_fixture_maps_as_expected() {
    let m = adapter::builtin("claude-code").expect("claude-code is built in");
    let all = fixtures();
    assert!(all.len() >= SYNTHETIC.len(), "{all:?}");
    for p in all {
        let v = load(&p);
        let want = load(&sidecar(&p));
        let env: BTreeMap<String, String> = v["env"]
            .as_object()
            .expect("env")
            .iter()
            .map(|(k, x)| (k.clone(), x.as_str().expect("env string").to_string()))
            .collect();
        let get = |n: &str| env.get(n).cloned();
        let stdin = v["stdin"].as_str().expect("stdin");
        let got = match adapter::read(m, stdin.as_bytes(), &get) {
            Ok(t) => serde_json::json!({
                "role": t.role.as_str(),
                "text": t.text,
                "session_id": t.session_id,
                "project": t.project,
            }),
            Err((u, _)) => serde_json::json!({"lost": u.reason()}),
        };
        assert_eq!(got, want, "{}", p.display());
    }
}
