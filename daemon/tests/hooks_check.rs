//! specs/D3 design §4, §7 (`daemon/tests/hooks_check.rs`): the hook check at
//! daemon start and the capture mode, read from `GET /v0/health` (the field
//! names the spec gives: `hooks`, a list of `{host, settings, event, state}`,
//! and `capture`, host → `full` / `owner_only` / `unknown`).
//! Requirements covered: R15 (each state after start; a damaged `hooks.json`
//! is one `unreadable` entry with host `*`; no records → empty list; no
//! expected shim → `changed`; nothing blocked; the check runs at start only)
//! and R16 (capture mode per host with turns in `turns.db`). Decisions 051 §5
//! (T3: warn, never block), 049 (`owner_only` derived, not stored).
//!
//! `hooks.json` is written here in the format of design §5
//! (`{"v": 1, "records": [{host, settings, command}]}`), so these tests do
//! not depend on `phrone hooks install`.
//!
//! Written by the test author from the spec only.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::*;
use serde_json::{Value, json};

fn write_records(home: &Path, records: &[(&str, &Path, &str)]) {
    let rs: Vec<Value> = records
        .iter()
        .map(|(h, s, c)| json!({"host": h, "settings": s.to_string_lossy(), "command": c}))
        .collect();
    let p = home.join("hooks.json");
    std::fs::write(&p, json!({"v": 1, "records": rs}).to_string()).expect("hooks.json");
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).expect("chmod");
}

fn group(cmd: &str) -> Value {
    json!({"hooks": [{"type": "command", "command": cmd, "timeout": 10}]})
}

fn write_settings(p: &Path, ups: &[&str], stop: &[&str]) {
    let v = json!({
        "model": "x",
        "hooks": {
            "UserPromptSubmit": ups.iter().map(|c| group(c)).collect::<Vec<_>>(),
            "Stop": stop.iter().map(|c| group(c)).collect::<Vec<_>>()
        }
    });
    std::fs::write(p, serde_json::to_vec_pretty(&v).expect("ser")).expect("settings");
}

fn command_for(program: &Path) -> String {
    format!("{} hook --host claude-code", program.display())
}

fn health_json(fx: &Fx) -> Value {
    let mut c = fx.conn();
    let r = c.get("/v0/health");
    c.close();
    assert_eq!(r.status, 200);
    r.json()
}

/// `(host, settings, event) → state` from health `hooks`.
fn hooks_of(h: &Value) -> Vec<(String, String, String, String)> {
    let list = h["hooks"]
        .as_array()
        .unwrap_or_else(|| panic!("health has no `hooks` list: {h}"));
    let mut v: Vec<_> = list
        .iter()
        .map(|e| {
            let f = |k: &str| {
                e[k].as_str()
                    .unwrap_or_else(|| panic!("{k} in {e}"))
                    .to_string()
            };
            (f("host"), f("settings"), f("event"), f("state"))
        })
        .collect();
    v.sort();
    v
}

fn settings_path(fx: &Fx, name: &str) -> PathBuf {
    fx.dir.path().join(name)
}

fn entries(settings: &Path, ups: &str, stop: &str) -> Vec<(String, String, String, String)> {
    let s = settings.to_string_lossy().into_owned();
    vec![
        ("claude-code".into(), s.clone(), "Stop".into(), stop.into()),
        (
            "claude-code".into(),
            s,
            "UserPromptSubmit".into(),
            ups.into(),
        ),
    ]
}

/// R15: no `hooks.json` → `hooks` is an empty list; `capture` empty without turns.
#[test]
fn r15_r16_no_records_and_no_turns() {
    let fx = Fx::new();
    let h = health_json(&fx);
    assert_eq!(h["hooks"], json!([]), "{h}");
    assert_eq!(h["capture"], json!({}), "{h}");
}

/// R15: the recorded command is there and its program is the expected shim
/// → `ok` for both events.
#[test]
fn r15_ok() {
    let mut fx = Fx::bare();
    let st = settings_path(&fx, "settings.json");
    let c = command_for(&fx.shim);
    write_settings(&st, &[&c], &[&c]);
    write_records(&fx.home, &[("claude-code", &st, &c)]);
    fx.start();
    assert_eq!(hooks_of(&health_json(&fx)), entries(&st, "ok", "ok"));
}

/// R15: a removed hook → `missing`.
#[test]
fn r15_missing() {
    let mut fx = Fx::bare();
    let st = settings_path(&fx, "settings.json");
    let c = command_for(&fx.shim);
    write_settings(&st, &[&c], &[]);
    write_records(&fx.home, &[("claude-code", &st, &c)]);
    fx.start();
    assert_eq!(hooks_of(&health_json(&fx)), entries(&st, "ok", "missing"));
}

/// R15: the command's program is another binary, or gone → `changed`.
#[test]
fn r15_changed() {
    let mut fx = Fx::bare();
    let st = settings_path(&fx, "settings.json");
    let c = command_for(&fx.other);
    write_settings(&st, &[&c], &[&c]);
    let gone = fx.dir.path().join("bin").join("no-such-phrone");
    let st2 = settings_path(&fx, "settings2.json");
    let c2 = command_for(&gone);
    write_settings(&st2, &[&c2], &[&c2]);
    write_records(
        &fx.home,
        &[("claude-code", &st, &c), ("claude-code", &st2, &c2)],
    );
    fx.start();
    let mut want = entries(&st, "changed", "changed");
    want.extend(entries(&st2, "changed", "changed"));
    want.sort();
    assert_eq!(hooks_of(&health_json(&fx)), want);
}

/// R15: settings not readable or not valid → `unreadable`.
#[test]
fn r15_unreadable() {
    let mut fx = Fx::bare();
    let st = settings_path(&fx, "settings.json");
    std::fs::write(&st, b"{not json").expect("write");
    let c = command_for(&fx.shim);
    write_records(&fx.home, &[("claude-code", &st, &c)]);
    fx.start();
    assert_eq!(
        hooks_of(&health_json(&fx)),
        entries(&st, "unreadable", "unreadable")
    );
}

/// R15: a damaged `hooks.json` gives one entry, host `*`, `unreadable`;
/// the daemon starts and stores turns as before.
#[test]
fn r15_damaged_hooks_json() {
    let mut fx = Fx::bare();
    std::fs::write(fx.home.join("hooks.json"), b"{damaged").expect("write");
    fx.start();
    let h = health_json(&fx);
    let list = h["hooks"]
        .as_array()
        .unwrap_or_else(|| panic!("no hooks list: {h}"));
    assert_eq!(list.len(), 1, "{h}");
    assert_eq!(list[0]["host"], json!("*"));
    assert_eq!(list[0]["state"], json!("unreadable"));
    let mut c = fx.conn();
    c.stored(&turn_body(
        "t1",
        "claude-code",
        "s1",
        "owner",
        "still works",
    ));
    c.close();
    assert_eq!(
        std::fs::read(fx.home.join("hooks.json")).expect("read"),
        b"{damaged",
        "the daemon changed hooks.json"
    );
}

/// R15 (decision 052 Q2): no expected shim known → every present command
/// is `changed`; the daemon still starts.
#[test]
fn r15_no_expected_shim_is_changed() {
    let mut fx = Fx::bare();
    let st = settings_path(&fx, "settings.json");
    let c = command_for(&fx.shim);
    write_settings(&st, &[&c], &[&c]);
    write_records(&fx.home, &[("claude-code", &st, &c)]);
    let mut cfg = fx.config();
    cfg.expected_shim = None;
    let r = phroned::Daemon::start_unbound(cfg).unwrap_or_else(|e| panic!("start: {e}"));
    fx.running = Some(Arc::new(r));
    assert_eq!(
        hooks_of(&health_json(&fx)),
        entries(&st, "changed", "changed")
    );
}

/// R15: the check runs at start only: a change after start is not seen
/// until the next start; nothing is blocked or changed.
#[test]
fn r15_check_runs_at_start_only() {
    let mut fx = Fx::bare();
    let st = settings_path(&fx, "settings.json");
    let c = command_for(&fx.shim);
    write_settings(&st, &[&c], &[&c]);
    write_records(&fx.home, &[("claude-code", &st, &c)]);
    let before = std::fs::read(&st).expect("read");
    fx.start();
    assert_eq!(hooks_of(&health_json(&fx)), entries(&st, "ok", "ok"));
    assert_eq!(
        std::fs::read(&st).expect("read"),
        before,
        "settings changed by the daemon"
    );
    write_settings(&st, &[], &[]);
    assert_eq!(
        hooks_of(&health_json(&fx)),
        entries(&st, "ok", "ok"),
        "re-checked while running"
    );
    fx.restart();
    assert_eq!(
        hooks_of(&health_json(&fx)),
        entries(&st, "missing", "missing")
    );
}

/// R16: `capture` maps each host with turns in `turns.db` to its mode:
/// a host with a built-in mapping and an agent event `full`, the test-only
/// owner-only host `owner_only` (phrone-core `testing`, on in these tests),
/// any other host `unknown`; it survives a restart (computed from the log).
#[test]
fn r16_capture_mode_per_host() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    c.stored(&turn_body("t1", "claude-code", "s1", "owner", "hello"));
    c.stored(&turn_body("t2", "claude-code", "s1", "agent", "hi"));
    c.stored(&turn_body("t3", "cc", "s2", "owner", "x"));
    c.stored(&turn_body(
        "t4",
        "test-owner-only",
        "s3",
        "owner",
        "approve",
    ));
    c.close();
    let want = json!({"claude-code": "full", "cc": "unknown", "test-owner-only": "owner_only"});
    assert_eq!(health_json(&fx)["capture"], want);
    fx.restart();
    assert_eq!(health_json(&fx)["capture"], want, "after restart");
}

/// R16, decision 049: the capture mode is computed, never written as an
/// event: the number of events in `turns.db` equals the number of turns.
#[test]
fn r16_capture_mode_is_not_stored() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    c.stored(&turn_body("t1", "test-owner-only", "s1", "owner", "a"));
    c.stored(&turn_body("t2", "test-owner-only", "s1", "owner", "b"));
    c.close();
    assert_eq!(
        health_json(&fx)["capture"],
        json!({"test-owner-only": "owner_only"})
    );
    let n = fx.turn_statements().len();
    assert_eq!(n, 2, "an event other than the two turns was written");
}
