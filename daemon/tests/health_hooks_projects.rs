//! specs/D3d design §6 (`daemon/tests/health_hooks_projects.rs`): the hook
//! check at daemon start with the projects known from `turns.db`, read from
//! `GET /v0/health`.
//! Requirements covered: R1 (new states on the record line in health), R2
//! (per project: a `disabled` result, or an `ok` that a project file
//! restores over a user-level `true`), R4 (projects are the distinct
//! `project` values of the turns that are absolute paths to existing
//! directories, at most 200, the most recent first; nothing else scanned),
//! R5 (health `hooks` entries gain an optional `project` field; the check
//! runs at start only and never blocks: a FIFO project file does not hold
//! the start), R6 (nothing is changed; the daemon starts as before).
//! Decisions 059 §3, 051 §5, 040; threat T3.
//!
//! Turns are stored through the daemon (socket pairs, `start_unbound`, as in
//! `hooks_check.rs`); the check runs at the next start.
//!
//! Written by the test author from the spec only.
//!
//! Choices beyond the spec:
//! - C1. "Most recent first" is the order the turns were stored (the log
//!   order); no `occurred_at` is sent. A project's recency is its newest
//!   turn.
//! - C2. The cap of 200 applies after leaving out non-absolute and missing
//!   paths (R4: "the distinct values ... that are absolute paths to existing
//!   directories, at most 200"): newer turns with bad paths do not push a
//!   valid project out.
//! - C3. A record-line entry has no `project` key at all (R5: "an entry
//!   without it is the record line"); a project entry has `project` equal to
//!   the string stored in the turn.
//! - C4. These tests assume no managed settings file at the documented path
//!   on the machine (true on the author's machine, 2026-12-08); otherwise
//!   they are skipped with a note, since the daemon reads the real path.
//! - C5. A relative project path is made to exist relative to the test's
//!   working directory (the package root under `cargo test`), so leaving it
//!   out is observable; the test checks that it does exist from there.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use common::*;
use serde_json::{Value, json};

fn real_managed_present() -> bool {
    [
        "/Library/Application Support/ClaudeCode/managed-settings.json",
        "/etc/claude-code/managed-settings.json",
    ]
    .iter()
    .any(|p| Path::new(p).exists())
}

macro_rules! skip_if_managed {
    () => {
        if real_managed_present() {
            eprintln!("skipped: a managed settings file exists on this machine (C4)");
            return;
        }
    };
}

fn write_records(home: &Path, settings: &Path, command: &str) {
    let rs = json!([{"host": "claude-code", "settings": settings.to_string_lossy(), "command": command}]);
    let p = home.join("hooks.json");
    std::fs::write(&p, json!({"v": 1, "records": rs}).to_string()).expect("hooks.json");
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).expect("chmod");
}

fn ours(cmd: &str, extra: &[(&str, Value)]) -> Value {
    let mut h = json!({"type": "command", "command": cmd, "timeout": 10});
    for (k, v) in extra {
        h[*k] = v.clone();
    }
    h
}

/// User settings with our handler on both events and optional top keys.
fn write_user(p: &Path, ups: Value, stop: Value, top: &[(&str, Value)]) {
    let mut v = json!({
        "model": "x",
        "hooks": {
            "UserPromptSubmit": [{"hooks": [ups]}],
            "Stop": [{"hooks": [stop]}]
        }
    });
    for (k, val) in top {
        v[*k] = val.clone();
    }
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

/// `(project or "", event, state)` from health `hooks`, sorted; checks host
/// and settings of every entry and C3.
fn entries(h: &Value, settings: &Path) -> Vec<(String, String, String)> {
    let list = h["hooks"]
        .as_array()
        .unwrap_or_else(|| panic!("health has no `hooks` list: {h}"));
    let mut v: Vec<(String, String, String)> = list
        .iter()
        .map(|e| {
            assert_eq!(e["host"], json!("claude-code"), "{e}");
            assert_eq!(e["settings"], json!(settings.to_string_lossy()), "{e}");
            let proj = match e.get("project") {
                None => String::new(),
                Some(Value::String(p)) => {
                    assert!(!p.is_empty(), "{e}");
                    p.clone()
                }
                Some(other) => panic!("`project` is not a string: {other} in {e}"),
            };
            (
                proj,
                e["event"].as_str().expect("event").to_string(),
                e["state"].as_str().expect("state").to_string(),
            )
        })
        .collect();
    v.sort();
    v
}

fn record(st: &str) -> Vec<(String, String, String)> {
    vec![
        (String::new(), "Stop".into(), st.into()),
        (String::new(), "UserPromptSubmit".into(), st.into()),
    ]
}

fn proj(p: &str, st: &str) -> Vec<(String, String, String)> {
    vec![
        (p.into(), "Stop".into(), st.into()),
        (p.into(), "UserPromptSubmit".into(), st.into()),
    ]
}

fn sorted(mut v: Vec<(String, String, String)>) -> Vec<(String, String, String)> {
    v.sort();
    v
}

/// A project dir with optional `.claude/settings.local.json` and
/// `.claude/settings.json`.
fn make_project(dir: &Path, local: Option<Value>, shared: Option<Value>) -> PathBuf {
    let c = dir.join(".claude");
    std::fs::create_dir_all(&c).expect("project");
    if let Some(v) = local {
        std::fs::write(c.join("settings.local.json"), v.to_string()).expect("local");
    }
    if let Some(v) = shared {
        std::fs::write(c.join("settings.json"), v.to_string()).expect("shared");
    }
    dir.to_path_buf()
}

fn turn(n: usize, project: &str) -> Value {
    json!({
        "turn_id": format!("t{n}"),
        "host": "claude-code",
        "session_id": format!("s{n}"),
        "project": project,
        "role": "owner",
        "text": format!("turn {n}"),
    })
}

/// Store one turn per project string, in order (oldest first).
fn store_turns(fx: &Fx, projects: &[String]) {
    let mut c = fx.conn();
    for (i, p) in projects.iter().enumerate() {
        c.stored(&turn(i, p));
    }
    c.close();
}

struct Setup {
    fx: Fx,
    settings: PathBuf,
    command: String,
}

/// A daemon with a record whose settings hold our genuine command.
fn setup(top: &[(&str, Value)]) -> Setup {
    let mut fx = Fx::bare();
    let settings = fx.dir.path().join("settings.json");
    let command = command_for(&fx.shim);
    write_user(&settings, ours(&command, &[]), ours(&command, &[]), top);
    write_records(&fx.home, &settings, &command);
    fx.start();
    Setup {
        fx,
        settings,
        command,
    }
}

fn pdir(fx: &Fx, name: &str) -> PathBuf {
    fx.dir.path().join("projects").join(name)
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

// ------------------------------------------------------------ R1 record line

/// R1, R5: user-level `disableAllHooks: true` → the record line entries are
/// `disabled`, without `project`; the daemon still starts and stores turns.
#[test]
fn r1_record_line_disabled_in_health() {
    skip_if_managed!();
    let su = setup(&[("disableAllHooks", json!(true))]);
    let h = health_json(&su.fx);
    assert_eq!(entries(&h, &su.settings), record("disabled"));
    let mut c = su.fx.conn();
    c.stored(&turn(1, "/work/p1"));
    c.close();
}

/// R1 in health: `skipped_if` and `timeout_low` per event.
#[test]
fn r1_handler_states_in_health() {
    skip_if_managed!();
    let mut fx = Fx::bare();
    let settings = fx.dir.path().join("settings.json");
    let c = command_for(&fx.shim);
    write_user(
        &settings,
        ours(&c, &[("if", json!("Bash(git *)"))]),
        ours(&c, &[("timeout", json!(1))]),
        &[],
    );
    write_records(&fx.home, &settings, &c);
    fx.start();
    let h = health_json(&fx);
    assert_eq!(
        entries(&h, &settings),
        sorted(vec![
            (String::new(), "Stop".into(), "timeout_low".into()),
            (
                String::new(),
                "UserPromptSubmit".into(),
                "skipped_if".into()
            ),
        ])
    );
}

// ------------------------------------------------------------ R2, R4, R5 projects

/// R2, R4, R5: after restart, projects from the turns are checked: one that
/// disables all hooks gets entries with `project`; one with nothing set gets
/// none; a project repeated in many turns appears once per event.
#[test]
fn r2_r4_project_from_turns_disabled() {
    skip_if_managed!();
    let mut su = setup(&[]);
    let off = make_project(
        &pdir(&su.fx, "off"),
        Some(json!({"disableAllHooks": true})),
        None,
    );
    let quiet = make_project(&pdir(&su.fx, "quiet"), None, None);
    let shared_off = make_project(
        &pdir(&su.fx, "shared-off"),
        None,
        Some(json!({"disableAllHooks": true})),
    );
    let local_wins = make_project(
        &pdir(&su.fx, "local-wins"),
        Some(json!({"disableAllHooks": false})),
        Some(json!({"disableAllHooks": true})),
    );
    store_turns(
        &su.fx,
        &[
            s(&off),
            s(&quiet),
            s(&off),
            s(&shared_off),
            s(&local_wins),
            s(&off),
        ],
    );
    // Before a restart: the check ran at start only, with no turns.
    let h = health_json(&su.fx);
    assert_eq!(entries(&h, &su.settings), record("ok"), "re-checked");
    su.fx.restart();
    let h = health_json(&su.fx);
    let mut want = record("ok");
    want.extend(proj(&s(&off), "disabled"));
    want.extend(proj(&s(&shared_off), "disabled"));
    assert_eq!(entries(&h, &su.settings), sorted(want));
}

/// R2: user-level `true`, a project file restores `false` → the record line
/// `disabled`, that project `ok`; a project that also says `true` gets no
/// entry (same state).
#[test]
fn r2_project_restores_over_user_true() {
    skip_if_managed!();
    let mut su = setup(&[("disableAllHooks", json!(true))]);
    let back = make_project(
        &pdir(&su.fx, "back"),
        None,
        Some(json!({"disableAllHooks": false})),
    );
    let same = make_project(
        &pdir(&su.fx, "same"),
        Some(json!({"disableAllHooks": true})),
        None,
    );
    let junk = make_project(
        &pdir(&su.fx, "junk"),
        Some(json!({"disableAllHooks": "false"})),
        None,
    );
    store_turns(&su.fx, &[s(&back), s(&same), s(&junk)]);
    su.fx.restart();
    let h = health_json(&su.fx);
    let mut want = record("disabled");
    want.extend(proj(&s(&back), "ok"));
    assert_eq!(entries(&h, &su.settings), sorted(want));
}

/// R2, R1: user disables and has handler states; a project that restores
/// shows the handler states there.
#[test]
fn r2_project_restore_shows_handler_states() {
    skip_if_managed!();
    let mut fx = Fx::bare();
    let settings = fx.dir.path().join("settings.json");
    let c = command_for(&fx.shim);
    write_user(
        &settings,
        ours(&c, &[("if", json!("x"))]),
        ours(&c, &[("timeout", json!(0))]),
        &[("disableAllHooks", json!(true))],
    );
    write_records(&fx.home, &settings, &c);
    fx.start();
    let p = make_project(
        &pdir(&fx, "p"),
        Some(json!({"disableAllHooks": false})),
        None,
    );
    store_turns(&fx, &[s(&p)]);
    fx.restart();
    let h = health_json(&fx);
    let mut want = record("disabled");
    want.push((s(&p), "Stop".into(), "timeout_low".into()));
    want.push((s(&p), "UserPromptSubmit".into(), "skipped_if".into()));
    assert_eq!(entries(&h, &settings), sorted(want));
}

/// R4: non-absolute and missing paths are left out (C5): a relative path
/// that exists from the working directory and holds a disabling file, an
/// absolute path that does not exist, and a regular file give no entry;
/// a valid project in the same turns does (so the check did run).
#[test]
fn r4_relative_and_missing_left_out() {
    skip_if_managed!();
    let mut su = setup(&[]);
    // C5: a relative path that exists from the working directory.
    let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let ws = manifest.parent().expect("workspace");
    let uniq = format!(
        "d3d-rel-{}-{}",
        std::process::id(),
        su.fx.dir.path().file_name().expect("n").to_string_lossy()
    );
    let abs_rel = base.join(&uniq);
    make_project(&abs_rel, Some(json!({"disableAllHooks": true})), None);
    // CI's nested run puts the target dir outside the workspace, so the
    // relative path is built from the working directory: one ".." per
    // component of the cwd, then the absolute path without its root.
    let _ = ws;
    let cwd = std::env::current_dir().expect("cwd");
    let mut rel = PathBuf::new();
    for c in cwd.components() {
        if matches!(c, std::path::Component::Normal(_)) {
            rel.push("..");
        }
    }
    rel.push(abs_rel.strip_prefix("/").expect("absolute target dir"));
    assert!(
        std::env::current_dir().expect("cwd").join(&rel).is_dir(),
        "C5 precondition: {} from {:?}",
        rel.display(),
        std::env::current_dir()
    );
    let gone = pdir(&su.fx, "gone");
    make_project(&gone, Some(json!({"disableAllHooks": true})), None);
    let gone_s = s(&gone);
    std::fs::remove_dir_all(&gone).expect("rm");
    let file = su.fx.dir.path().join("a-file");
    std::fs::write(&file, b"x").expect("file");
    let valid = make_project(
        &pdir(&su.fx, "valid"),
        Some(json!({"disableAllHooks": true})),
        None,
    );
    store_turns(&su.fx, &[s(&valid), s(&rel), gone_s, s(&file)]);
    su.fx.restart();
    let h = health_json(&su.fx);
    let _ = std::fs::remove_dir_all(&abs_rel);
    let mut want = record("ok");
    want.extend(proj(&s(&valid), "disabled"));
    assert_eq!(entries(&h, &su.settings), sorted(want));
}

/// R4: at most 200 projects, the most recent first: of 201 projects (each
/// restoring `false` over a user-level `true`, so each is visible), the
/// oldest is left out.
#[test]
fn r4_cap_200_most_recent_first() {
    skip_if_managed!();
    let mut su = setup(&[("disableAllHooks", json!(true))]);
    let ps: Vec<String> = (0..201)
        .map(|i| {
            s(&make_project(
                &pdir(&su.fx, &format!("p{i:03}")),
                Some(json!({"disableAllHooks": false})),
                None,
            ))
        })
        .collect();
    store_turns(&su.fx, &ps);
    su.fx.restart();
    let h = health_json(&su.fx);
    let mut want = record("disabled");
    for p in &ps[1..] {
        want.extend(proj(p, "ok"));
    }
    let got = entries(&h, &su.settings);
    assert_eq!(got.len(), 2 + 400, "entries: {}", got.len());
    assert!(
        !got.iter().any(|(p, _, _)| p == &ps[0]),
        "the oldest project was kept"
    );
    assert_eq!(got, sorted(want));
}

/// R4, C1: recency is a project's newest turn: the oldest project seen
/// again last is kept, and the next oldest goes.
#[test]
fn r4_cap_counts_a_project_once_by_its_newest_turn() {
    skip_if_managed!();
    let mut su = setup(&[("disableAllHooks", json!(true))]);
    let ps: Vec<String> = (0..201)
        .map(|i| {
            s(&make_project(
                &pdir(&su.fx, &format!("p{i:03}")),
                Some(json!({"disableAllHooks": false})),
                None,
            ))
        })
        .collect();
    let mut order = ps.clone();
    order.push(ps[0].clone());
    store_turns(&su.fx, &order);
    su.fx.restart();
    let got = entries(&health_json(&su.fx), &su.settings);
    let mut want = record("disabled");
    for (i, p) in ps.iter().enumerate() {
        if i != 1 {
            want.extend(proj(p, "ok"));
        }
    }
    assert_eq!(got, sorted(want));
}

/// R4, C2: newer turns with bad paths do not use up the cap: 200 valid
/// projects, then relative, missing and file paths → all 200 kept.
#[test]
fn r4_cap_after_leaving_out_bad_paths() {
    skip_if_managed!();
    let mut su = setup(&[("disableAllHooks", json!(true))]);
    let ps: Vec<String> = (0..200)
        .map(|i| {
            s(&make_project(
                &pdir(&su.fx, &format!("p{i:03}")),
                Some(json!({"disableAllHooks": false})),
                None,
            ))
        })
        .collect();
    let file = su.fx.dir.path().join("a-file");
    std::fs::write(&file, b"x").expect("file");
    let mut order = ps.clone();
    order.push("relative/project".into());
    order.push(s(&su.fx.dir.path().join("no-such-dir")));
    order.push(s(&file));
    store_turns(&su.fx, &order);
    su.fx.restart();
    let got = entries(&health_json(&su.fx), &su.settings);
    let mut want = record("disabled");
    for p in &ps {
        want.extend(proj(p, "ok"));
    }
    assert_eq!(got, sorted(want));
}

/// R5: a project file that is a FIFO does not hold the start (bounded by a
/// timeout); it is skipped and the level below decides; nothing is changed.
#[test]
fn r5_fifo_project_file_does_not_block_start() {
    skip_if_managed!();
    let mut su = setup(&[]);
    let p = make_project(
        &pdir(&su.fx, "p"),
        None,
        Some(json!({"disableAllHooks": true})),
    );
    store_turns(&su.fx, &[s(&p)]);
    su.fx.stop();
    let st = std::process::Command::new("mkfifo")
        .arg(p.join(".claude").join("settings.local.json"))
        .status()
        .expect("mkfifo");
    assert!(st.success());
    let before = std::fs::read(&su.settings).expect("r");
    let cfg = su.fx.config();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _g = spawn_guard();
        let _ = tx.send(phroned::Daemon::start_unbound(cfg));
    });
    let r = rx
        .recv_timeout(Duration::from_secs(10))
        .expect("the daemon start blocked on a FIFO project file")
        .unwrap_or_else(|e| panic!("start: {e:?}"));
    su.fx.running = Some(Arc::new(r));
    let h = health_json(&su.fx);
    let mut want = record("ok");
    want.extend(proj(&s(&p), "disabled"));
    assert_eq!(entries(&h, &su.settings), sorted(want));
    assert_eq!(std::fs::read(&su.settings).expect("r"), before, "R6");
    let _ = &su.command;
}

/// R5, D3 R15: no projects and nothing set → the record line only, no
/// `project` key (C3).
#[test]
fn r5_no_project_entries_without_turns() {
    skip_if_managed!();
    let mut su = setup(&[]);
    su.fx.restart();
    let h = health_json(&su.fx);
    for e in h["hooks"].as_array().expect("hooks") {
        assert!(e.get("project").is_none(), "{e}");
    }
    assert_eq!(entries(&h, &su.settings), record("ok"));
}
