//! specs/D3d design §6 (`core/tests/hookcfg_disabled.rs`): hooks switched off
//! by other settings, in `phrone_core::hookcfg`.
//! Requirements covered: R1 (the new states `managed_only`, `disabled`,
//! `skipped_if`, `timeout_low` and their precedence after D3's states), R2
//! (the effective `disableAllHooks` from managed, project local, project,
//! user; the first boolean wins; a non-boolean value is ignored; without a
//! project only managed and user; a project entry only where its state
//! differs from the record line), R5 (files read without blocking: a FIFO or
//! oversize file is skipped), R6 (nothing in any settings file is changed),
//! R7 (only the one documented managed file; `managed_path`). Design §1
//! (`handler`, `handler_state`, `disable_flag`, `managed_path`,
//! `check_all_with`, `check_all` with no projects), §2, §4, §5.
//! Decisions 059 §3, 051 §5, 040; threat T3.
//!
//! Fixtures are hand-built JSON from the documented keys; no real settings.
//! Expected values are written by hand from the spec.
//!
//! Written by the test author from the spec only.
//!
//! Choices beyond the spec:
//! - C1. `handler_state` on a handler whose `timeout` is JSON `null` gives
//!   `TimeoutLow`: the key is present and is "not a positive number" (R1);
//!   design §1 says "present and is not a number ≥ 2".
//! - C2. A handler that has both `if` and a low timeout is `SkippedIf` (R1
//!   lists `skipped_if` before `timeout_low`).
//! - C3. `allowManagedHooksOnly: true` in the user settings or in a project
//!   file is ignored (R1: "a readable managed settings file sets ...").
//! - C4. A project entry carries the same host, settings path and event as
//!   its record line, and `Some(<the project path as passed>)`.
//! - C5. D3's states (`missing`, `changed`, `unreadable`) "stop there" for
//!   project entries too: no project entry appears under them, whatever the
//!   project files hold.
//! - C6. A project file that is valid JSON but not an object (`[]`) is
//!   skipped like an invalid one (design §5).
//! - C7. Tests that call `check_all` (the real managed path) are skipped
//!   with a note when the machine has a managed settings file at the
//!   documented path: the expected values assume none (true on the author's
//!   machine, 2026-12-08).

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use phrone_core::hookcfg::{self, EntryState, InstallRecord};
use serde_json::{Value, json};

const LIMIT: Duration = Duration::from_secs(5);
const SHIM_BYTES: &[u8] = b"#!genuine phrone shim d3d\n";

fn tmp() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("phd3d-")
        .tempdir()
        .expect("temp dir")
}

/// One handler object with optional extra keys.
fn handler_obj(cmd: &str, extra: &[(&str, Value)]) -> Value {
    let mut h = json!({"type": "command", "command": cmd, "timeout": 10});
    for (k, v) in extra {
        h[*k] = v.clone();
    }
    h
}

/// A user settings value with our handler on both events, optional top-level
/// keys, and per-event handler objects.
fn user_settings(ups: Value, stop: Value, top: &[(&str, Value)]) -> Value {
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
    v
}

struct Fx {
    dir: tempfile::TempDir,
    home: PathBuf,
    settings: PathBuf,
    command: String,
    hash: [u8; 32],
}

impl Fx {
    /// A home, a genuine shim, a user settings file with `settings`, and the
    /// record. `settings` may use `CMD` as the command placeholder.
    fn new() -> Fx {
        let dir = tmp();
        let home = dir.path().join("home");
        std::fs::create_dir(&home).expect("home");
        let bin = dir.path().join("bin");
        std::fs::create_dir(&bin).expect("bin");
        let shim = bin.join("phrone");
        std::fs::write(&shim, SHIM_BYTES).expect("shim");
        let command = format!("{} hook --host claude-code", shim.display());
        let settings = dir.path().join("user-settings.json");
        hookcfg::write_record(
            &home,
            InstallRecord {
                host: "claude-code".into(),
                settings: settings.clone(),
                command: command.clone(),
            },
        )
        .expect("record");
        let fx = Fx {
            dir,
            home,
            settings,
            command,
            hash: common::sha256(SHIM_BYTES),
        };
        fx.write_user(&fx.plain_user(&[]));
        fx
    }

    fn ours(&self) -> Value {
        handler_obj(&self.command, &[])
    }

    fn plain_user(&self, top: &[(&str, Value)]) -> Value {
        user_settings(self.ours(), self.ours(), top)
    }

    fn write_user(&self, v: &Value) {
        std::fs::write(&self.settings, serde_json::to_vec_pretty(v).expect("ser")).expect("write");
    }

    fn managed(&self, v: Option<Value>) -> PathBuf {
        let p = self.dir.path().join("managed-settings.json");
        match v {
            Some(v) => std::fs::write(&p, v.to_string()).expect("managed"),
            None => {
                let _ = std::fs::remove_file(&p);
            }
        }
        p
    }

    /// A project dir `name`; `local` and `shared` are the contents of
    /// `.claude/settings.local.json` and `.claude/settings.json` (None: absent).
    fn project(&self, name: &str, local: Option<Value>, shared: Option<Value>) -> PathBuf {
        let p = self.dir.path().join("projects").join(name);
        let c = p.join(".claude");
        std::fs::create_dir_all(&c).expect("project");
        if let Some(v) = local {
            std::fs::write(c.join("settings.local.json"), v.to_string()).expect("local");
        }
        if let Some(v) = shared {
            std::fs::write(c.join("settings.json"), v.to_string()).expect("shared");
        }
        p
    }

    fn check(&self, managed: Option<&Path>, projects: &[PathBuf]) -> Got {
        check_in_time(&self.home, Some(self.hash), managed, projects)
    }
}

type Key = (String, Option<PathBuf>);
/// `(event, project) → state` for the one record.
type Got = BTreeMap<Key, &'static str>;

fn check_in_time(
    home: &Path,
    expected: Option<[u8; 32]>,
    managed: Option<&Path>,
    projects: &[PathBuf],
) -> Got {
    let (tx, rx) = mpsc::channel();
    let h = home.to_path_buf();
    let m = managed.map(Path::to_path_buf);
    let ps = projects.to_vec();
    std::thread::spawn(move || {
        let got = hookcfg::check_all_with(&h, expected, m.as_deref(), &ps);
        let _ = tx.send(got);
    });
    let got = rx
        .recv_timeout(LIMIT)
        .unwrap_or_else(|_| panic!("check_all_with did not return within {LIMIT:?}"));
    let mut out = BTreeMap::new();
    for (r, ev, st, proj) in got {
        assert_eq!(r.host, "claude-code");
        let prev = out.insert((ev.clone(), proj.clone()), st.as_str());
        assert!(prev.is_none(), "two entries for {ev} {proj:?}");
    }
    out
}

/// The record lines only, `(UserPromptSubmit, Stop)`.
fn record_line(g: &Got) -> (&'static str, &'static str) {
    (
        g[&("UserPromptSubmit".to_string(), None)],
        g[&("Stop".to_string(), None)],
    )
}

/// Every project entry, `(project, event) → state`.
fn project_lines(g: &Got) -> BTreeMap<(PathBuf, String), &'static str> {
    g.iter()
        .filter_map(|((e, p), s)| p.as_ref().map(|p| ((p.clone(), e.clone()), *s)))
        .collect()
}

fn both(p: &Path, st: &'static str) -> BTreeMap<(PathBuf, String), &'static str> {
    [
        ((p.to_path_buf(), "Stop".to_string()), st),
        ((p.to_path_buf(), "UserPromptSubmit".to_string()), st),
    ]
    .into_iter()
    .collect()
}

fn mkfifo(p: &Path) {
    let st = std::process::Command::new("mkfifo")
        .arg(p)
        .status()
        .expect("mkfifo");
    assert!(st.success(), "mkfifo failed");
}

/// C7: a managed settings file at the documented path on this machine.
fn real_managed_present() -> bool {
    [
        "/Library/Application Support/ClaudeCode/managed-settings.json",
        "/etc/claude-code/managed-settings.json",
    ]
    .iter()
    .any(|p| Path::new(p).exists())
}

// ------------------------------------------------------------ the new states

/// R1: `as_str` of the four new states.
#[test]
fn r1_new_state_names() {
    assert_eq!(EntryState::ManagedOnly.as_str(), "managed_only");
    assert_eq!(EntryState::Disabled.as_str(), "disabled");
    assert_eq!(EntryState::SkippedIf.as_str(), "skipped_if");
    assert_eq!(EntryState::TimeoutLow.as_str(), "timeout_low");
    // D3's names unchanged.
    assert_eq!(EntryState::Ok.as_str(), "ok");
    assert_eq!(EntryState::Missing.as_str(), "missing");
    assert_eq!(EntryState::Changed.as_str(), "changed");
    assert_eq!(EntryState::Unreadable.as_str(), "unreadable");
}

// ------------------------------------------------------------ handler

/// Design §1: the first handler object in `hooks.<event>[*].hooks[*]` whose
/// `command` equals the command.
#[test]
fn d1_handler_finds_ours_per_event() {
    let c = "/opt/bin/phrone hook --host claude-code";
    let other = json!({"type": "command", "command": "/usr/bin/other", "timeout": 5});
    let mine_ups = json!({"type": "command", "command": c, "timeout": 10, "marker": "ups"});
    let mine_stop = json!({"type": "command", "command": c, "timeout": 7});
    let second = json!({"type": "command", "command": c, "timeout": 99});
    let s = json!({"hooks": {
        "UserPromptSubmit": [
            {"hooks": [other.clone()]},
            {"matcher": "x", "hooks": [other.clone(), mine_ups.clone()]}
        ],
        "Stop": [{"hooks": [mine_stop.clone()]}, {"hooks": [second]}]
    }});
    assert_eq!(hookcfg::handler(&s, c, "UserPromptSubmit"), Some(&mine_ups));
    assert_eq!(
        hookcfg::handler(&s, c, "Stop"),
        Some(&mine_stop),
        "not the first"
    );
    // Negative controls: another event, a command one byte off, no hooks.
    assert_eq!(hookcfg::handler(&s, c, "PreToolUse"), None);
    assert_eq!(
        hookcfg::handler(&s, &format!("{c} "), "UserPromptSubmit"),
        None
    );
    assert_eq!(
        hookcfg::handler(&s, "/opt/bin/phrone", "UserPromptSubmit"),
        None
    );
    assert_eq!(hookcfg::handler(&json!({}), c, "Stop"), None);
}

// ------------------------------------------------------------ handler_state

/// R1, design §1, §4: `if` → `SkippedIf`; `timeout` present and not a number
/// ≥ 2 → `TimeoutLow`; else `None`.
#[test]
fn r1_handler_state_if_and_timeouts() {
    let c = "/p hook --host claude-code";
    let base = |extra: &[(&str, Value)]| {
        let mut h = json!({"type": "command", "command": c});
        for (k, v) in extra {
            h[*k] = v.clone();
        }
        h
    };
    let cases: Vec<(Value, Option<EntryState>)> = vec![
        // timeout absent: default is fine.
        (base(&[]), None),
        (base(&[("timeout", json!(0))]), Some(EntryState::TimeoutLow)),
        (base(&[("timeout", json!(1))]), Some(EntryState::TimeoutLow)),
        (
            base(&[("timeout", json!(1.5))]),
            Some(EntryState::TimeoutLow),
        ),
        (
            base(&[("timeout", json!(1.999))]),
            Some(EntryState::TimeoutLow),
        ),
        (base(&[("timeout", json!(2))]), None),
        (base(&[("timeout", json!(2.0))]), None),
        (base(&[("timeout", json!(2.5))]), None),
        (base(&[("timeout", json!(10))]), None),
        (base(&[("timeout", json!(600))]), None),
        (
            base(&[("timeout", json!(-1))]),
            Some(EntryState::TimeoutLow),
        ),
        (
            base(&[("timeout", json!(-30))]),
            Some(EntryState::TimeoutLow),
        ),
        // Not a number.
        (
            base(&[("timeout", json!("5"))]),
            Some(EntryState::TimeoutLow),
        ),
        (
            base(&[("timeout", json!(true))]),
            Some(EntryState::TimeoutLow),
        ),
        (
            base(&[("timeout", json!([10]))]),
            Some(EntryState::TimeoutLow),
        ),
        // C1.
        (
            base(&[("timeout", Value::Null)]),
            Some(EntryState::TimeoutLow),
        ),
        // `if`.
        (
            base(&[("if", json!("Bash(git *)"))]),
            Some(EntryState::SkippedIf),
        ),
        (
            base(&[("if", json!("")), ("timeout", json!(10))]),
            Some(EntryState::SkippedIf),
        ),
        // C2: `if` before a low timeout.
        (
            base(&[("if", json!("x")), ("timeout", json!(1))]),
            Some(EntryState::SkippedIf),
        ),
        // A matcher on a handler is not `if`.
        (
            base(&[("matcher", json!("Bash")), ("timeout", json!(10))]),
            None,
        ),
    ];
    for (h, want) in cases {
        assert_eq!(hookcfg::handler_state(&h), want, "{h}");
    }
}

// ------------------------------------------------------------ disable_flag

/// R2, design §1: `Some(b)` only for a boolean `disableAllHooks`.
#[test]
fn r2_disable_flag_boolean_only() {
    assert_eq!(
        hookcfg::disable_flag(&json!({"disableAllHooks": true})),
        Some(true)
    );
    assert_eq!(
        hookcfg::disable_flag(&json!({"disableAllHooks": false})),
        Some(false)
    );
    for v in [
        json!({}),
        json!({"disableAllHooks": "true"}),
        json!({"disableAllHooks": "false"}),
        json!({"disableAllHooks": 1}),
        json!({"disableAllHooks": 0}),
        json!({"disableAllHooks": null}),
        json!({"disableAllHooks": [true]}),
        json!({"disableAllHooks": {"v": true}}),
        json!({"hooks": {"disableAllHooks": true}}),
        json!([]),
        json!(true),
    ] {
        assert_eq!(hookcfg::disable_flag(&v), None, "{v}");
    }
}

// ------------------------------------------------------------ managed_path

/// R7 / sources: the documented managed settings file per OS.
#[test]
fn r7_managed_path_documented() {
    #[cfg(target_os = "macos")]
    assert_eq!(
        hookcfg::managed_path(),
        Some(PathBuf::from(
            "/Library/Application Support/ClaudeCode/managed-settings.json"
        ))
    );
    #[cfg(target_os = "linux")]
    assert_eq!(
        hookcfg::managed_path(),
        Some(PathBuf::from("/etc/claude-code/managed-settings.json"))
    );
}

// ------------------------------------------------------------ check: R1 states

/// R1: baseline. Plain settings, no managed file, no project → `ok`, and no
/// project entry at all.
#[test]
fn r1_ok_baseline() {
    let fx = Fx::new();
    let g = fx.check(None, &[]);
    assert_eq!(g.len(), 2, "{g:?}");
    assert_eq!(record_line(&g), ("ok", "ok"));
}

/// R1, R2: user-level `disableAllHooks: true` → `disabled` on both events.
#[test]
fn r1_disabled_from_user_settings() {
    let fx = Fx::new();
    fx.write_user(&fx.plain_user(&[("disableAllHooks", json!(true))]));
    let g = fx.check(None, &[]);
    assert_eq!(record_line(&g), ("disabled", "disabled"));
    // Negative controls: false and non-boolean values are not `disabled`.
    for v in [json!(false), json!("true"), json!(1), Value::Null] {
        fx.write_user(&fx.plain_user(&[("disableAllHooks", v.clone())]));
        let g = fx.check(None, &[]);
        assert_eq!(record_line(&g), ("ok", "ok"), "{v}");
    }
}

/// R1: managed `allowManagedHooksOnly: true` → `managed_only`.
#[test]
fn r1_managed_only() {
    let fx = Fx::new();
    let m = fx.managed(Some(json!({"allowManagedHooksOnly": true})));
    let g = fx.check(Some(&m), &[]);
    assert_eq!(record_line(&g), ("managed_only", "managed_only"));
}

/// R1 negative controls: `allowManagedHooksOnly` false or not a boolean is
/// not `managed_only`; in the user settings it is ignored (C3); a managed
/// path that does not exist is no managed level.
#[test]
fn r1_managed_only_negative_controls() {
    let fx = Fx::new();
    for v in [
        json!(false),
        json!("true"),
        json!(1),
        Value::Null,
        json!([true]),
    ] {
        let m = fx.managed(Some(json!({"allowManagedHooksOnly": v.clone()})));
        let g = fx.check(Some(&m), &[]);
        assert_eq!(record_line(&g), ("ok", "ok"), "managed {v}");
    }
    let m = fx.managed(None);
    assert!(!m.exists());
    fx.write_user(&fx.plain_user(&[("allowManagedHooksOnly", json!(true))]));
    let g = fx.check(Some(&m), &[]);
    assert_eq!(record_line(&g), ("ok", "ok"), "user-level key ignored");
    let g = fx.check(None, &[]);
    assert_eq!(record_line(&g), ("ok", "ok"), "no managed level");
}

/// R1: our handler with `if` → `skipped_if` on that event only.
#[test]
fn r1_skipped_if_per_event() {
    let fx = Fx::new();
    let ups = handler_obj(&fx.command, &[("if", json!("Bash(git *)"))]);
    fx.write_user(&user_settings(ups, fx.ours(), &[]));
    let g = fx.check(None, &[]);
    assert_eq!(record_line(&g), ("skipped_if", "ok"));
}

/// R1, design §4: our handler's timeout 0, 1, 1.5, "5" → `timeout_low`;
/// 2 and absent → `ok`.
#[test]
fn r1_timeout_low_per_event() {
    let fx = Fx::new();
    for (t, want) in [
        (Some(json!(0)), "timeout_low"),
        (Some(json!(1)), "timeout_low"),
        (Some(json!(1.5)), "timeout_low"),
        (Some(json!("5")), "timeout_low"),
        (Some(json!(-1)), "timeout_low"),
        (Some(json!(2)), "ok"),
        (Some(json!(30)), "ok"),
        (None, "ok"),
    ] {
        let mut stop = json!({"type": "command", "command": fx.command});
        if let Some(t) = &t {
            stop["timeout"] = t.clone();
        }
        fx.write_user(&user_settings(fx.ours(), stop, &[]));
        let g = fx.check(None, &[]);
        assert_eq!(record_line(&g), ("ok", want), "timeout {t:?}");
    }
}

/// R1: an `if` or low timeout on another handler (not ours) changes nothing.
#[test]
fn r1_other_handlers_do_not_count() {
    let fx = Fx::new();
    let other = json!({"type": "command", "command": "/usr/bin/other", "timeout": 1, "if": "x"});
    let v = json!({"hooks": {
        "UserPromptSubmit": [{"hooks": [other.clone(), fx.ours()]}],
        "Stop": [{"hooks": [other]}, {"hooks": [fx.ours()]}]
    }});
    fx.write_user(&v);
    let g = fx.check(None, &[]);
    assert_eq!(record_line(&g), ("ok", "ok"));
}

// ------------------------------------------------------------ precedence

/// R1, design §2: one record and event, the first state that applies.
/// D3's states first; then managed_only, disabled, skipped_if, timeout_low.
#[test]
fn r1_precedence_of_states() {
    // managed_only beats disabled (managed and user) and the handler states.
    let fx = Fx::new();
    let ups = handler_obj(&fx.command, &[("if", json!("x"))]);
    let stop = handler_obj(&fx.command, &[("timeout", json!(1))]);
    fx.write_user(&user_settings(
        ups.clone(),
        stop.clone(),
        &[("disableAllHooks", json!(true))],
    ));
    let m = fx.managed(Some(
        json!({"allowManagedHooksOnly": true, "disableAllHooks": true}),
    ));
    assert_eq!(
        record_line(&fx.check(Some(&m), &[])),
        ("managed_only", "managed_only")
    );
    // disabled beats skipped_if and timeout_low.
    let m = fx.managed(None);
    assert_eq!(
        record_line(&fx.check(Some(&m), &[])),
        ("disabled", "disabled")
    );
    // Without the flag, the handler's own state.
    fx.write_user(&user_settings(ups, stop, &[]));
    assert_eq!(
        record_line(&fx.check(Some(&m), &[])),
        ("skipped_if", "timeout_low")
    );
}

/// R1: `missing` stops there: managed_only and disabled do not hide it.
#[test]
fn r1_missing_before_new_states() {
    let fx = Fx::new();
    let v = json!({
        "disableAllHooks": true,
        "hooks": {"UserPromptSubmit": [{"hooks": [fx.ours()]}], "Stop": []}
    });
    fx.write_user(&v);
    let m = fx.managed(Some(json!({"allowManagedHooksOnly": true})));
    assert_eq!(
        record_line(&fx.check(Some(&m), &[])),
        ("managed_only", "missing")
    );
    let m = fx.managed(None);
    assert_eq!(
        record_line(&fx.check(Some(&m), &[])),
        ("disabled", "missing")
    );
}

/// R1: `changed` stops there (no expected shim, or another program).
#[test]
fn r1_changed_before_new_states() {
    let fx = Fx::new();
    fx.write_user(&fx.plain_user(&[("disableAllHooks", json!(true))]));
    let m = fx.managed(Some(json!({"allowManagedHooksOnly": true})));
    let g = check_in_time(&fx.home, None, Some(&m), &[]);
    assert_eq!(record_line(&g), ("changed", "changed"));
    let g = check_in_time(&fx.home, Some([9; 32]), None, &[]);
    assert_eq!(record_line(&g), ("changed", "changed"));
}

/// R1: `unreadable` stops there.
#[test]
fn r1_unreadable_before_new_states() {
    let fx = Fx::new();
    std::fs::write(&fx.settings, b"{\"disableAllHooks\": true, \"hooks\": []}").expect("write");
    let m = fx.managed(Some(json!({"allowManagedHooksOnly": true})));
    assert_eq!(
        record_line(&fx.check(Some(&m), &[])),
        ("unreadable", "unreadable")
    );
}

// ------------------------------------------------------------ R2 levels

#[derive(Clone, Copy, Debug)]
enum Lv {
    Absent,
    T,
    F,
    /// A non-boolean value (ignored).
    Junk,
}

impl Lv {
    fn value(self) -> Option<Value> {
        match self {
            Lv::Absent => None,
            Lv::T => Some(json!(true)),
            Lv::F => Some(json!(false)),
            Lv::Junk => Some(json!("true")),
        }
    }
    fn flag(self) -> Option<bool> {
        match self {
            Lv::T => Some(true),
            Lv::F => Some(false),
            Lv::Absent | Lv::Junk => None,
        }
    }
}

fn obj(flag: Lv) -> Value {
    match flag.value() {
        Some(v) => json!({"disableAllHooks": v, "model": "y"}),
        None => json!({"model": "y"}),
    }
}

/// The hand oracle: the first boolean from high to low; `None` → not set.
fn first_bool(levels: &[Lv]) -> bool {
    levels.iter().find_map(|l| l.flag()).unwrap_or(false)
}

/// R2: every combination of managed, project local, project, user, each
/// absent / true / false / non-boolean. The record line uses managed and user
/// only; a project entry appears exactly when the project's state differs.
#[test]
fn r2_precedence_all_combinations() {
    const ALL: [Lv; 4] = [Lv::Absent, Lv::T, Lv::F, Lv::Junk];
    let fx = Fx::new();
    let mut n = 0;
    for m in ALL {
        for l in ALL {
            for p in ALL {
                for u in ALL {
                    n += 1;
                    let mpath = fx.managed(match m {
                        Lv::Absent => Some(json!({"model": "m"})),
                        _ => Some(obj(m)),
                    });
                    fx.write_user(
                        &fx.plain_user(
                            &obj(u)
                                .as_object()
                                .expect("o")
                                .iter()
                                .map(|(k, v)| (k.as_str(), v.clone()))
                                .collect::<Vec<_>>(),
                        ),
                    );
                    let name = format!("p{n}");
                    let local = (!matches!(l, Lv::Absent)).then(|| obj(l));
                    let shared = (!matches!(p, Lv::Absent)).then(|| obj(p));
                    let proj = fx.project(&name, local, shared);
                    let g = fx.check(Some(&mpath), std::slice::from_ref(&proj));

                    let rec = if first_bool(&[m, u]) {
                        "disabled"
                    } else {
                        "ok"
                    };
                    let prj = if first_bool(&[m, l, p, u]) {
                        "disabled"
                    } else {
                        "ok"
                    };
                    let ctx = format!("managed {m:?} local {l:?} project {p:?} user {u:?}");
                    assert_eq!(record_line(&g), (rec, rec), "{ctx}");
                    let want = if prj == rec {
                        BTreeMap::new()
                    } else {
                        both(&proj, prj)
                    };
                    assert_eq!(project_lines(&g), want, "{ctx}");
                }
            }
        }
    }
    assert_eq!(n, 256);
}

/// R2: each level wins over the ones below, spelled out.
#[test]
fn r2_each_level_wins_over_lower() {
    let fx = Fx::new();
    // User true, project false → project restores: record disabled, project ok.
    fx.write_user(&fx.plain_user(&[("disableAllHooks", json!(true))]));
    let p = fx.project("a", None, Some(json!({"disableAllHooks": false})));
    let g = fx.check(None, std::slice::from_ref(&p));
    assert_eq!(record_line(&g), ("disabled", "disabled"));
    assert_eq!(project_lines(&g), both(&p, "ok"));
    // Project true over local false? No: local wins over project.
    let p = fx.project(
        "b",
        Some(json!({"disableAllHooks": false})),
        Some(json!({"disableAllHooks": true})),
    );
    let g = fx.check(None, std::slice::from_ref(&p));
    assert_eq!(project_lines(&g), both(&p, "ok"));
    // Managed false wins over local true and user true.
    let m = fx.managed(Some(json!({"disableAllHooks": false})));
    let p = fx.project("c", Some(json!({"disableAllHooks": true})), None);
    let g = fx.check(Some(&m), std::slice::from_ref(&p));
    assert_eq!(record_line(&g), ("ok", "ok"));
    assert!(project_lines(&g).is_empty(), "{g:?}");
    // Managed true wins over everything below.
    let m = fx.managed(Some(json!({"disableAllHooks": true})));
    let p = fx.project("d", Some(json!({"disableAllHooks": false})), None);
    let g = fx.check(Some(&m), std::slice::from_ref(&p));
    assert_eq!(record_line(&g), ("disabled", "disabled"));
    assert!(project_lines(&g).is_empty(), "{g:?}");
    // User false, local true → that project disabled, the record ok.
    fx.write_user(&fx.plain_user(&[("disableAllHooks", json!(false))]));
    let p = fx.project("e", Some(json!({"disableAllHooks": true})), None);
    let g = fx.check(None, std::slice::from_ref(&p));
    assert_eq!(record_line(&g), ("ok", "ok"));
    assert_eq!(project_lines(&g), both(&p, "disabled"));
}

/// R2: several projects, each judged on its own; projects with nothing to
/// say give no entry.
#[test]
fn r2_several_projects_each_on_its_own() {
    let fx = Fx::new();
    let off = fx.project("off", Some(json!({"disableAllHooks": true})), None);
    let quiet = fx.project("quiet", None, None);
    let junk = fx.project("junk", Some(json!({"disableAllHooks": "yes"})), None);
    let off2 = fx.project("off2", None, Some(json!({"disableAllHooks": true})));
    let g = fx.check(None, &[off.clone(), quiet, junk, off2.clone()]);
    assert_eq!(record_line(&g), ("ok", "ok"));
    let mut want = both(&off, "disabled");
    want.extend(both(&off2, "disabled"));
    assert_eq!(project_lines(&g), want);
}

/// R1 with projects: a project's state follows the same precedence, and is
/// reported when it differs from the record line.
#[test]
fn r1_project_states_follow_precedence() {
    let fx = Fx::new();
    // Handler states at user level, project disables → project `disabled`.
    let ups = handler_obj(&fx.command, &[("if", json!("x"))]);
    let stop = handler_obj(&fx.command, &[("timeout", json!(1))]);
    fx.write_user(&user_settings(ups.clone(), stop.clone(), &[]));
    let p = fx.project("p", Some(json!({"disableAllHooks": true})), None);
    let g = fx.check(None, std::slice::from_ref(&p));
    assert_eq!(record_line(&g), ("skipped_if", "timeout_low"));
    assert_eq!(project_lines(&g), both(&p, "disabled"));
    // User disables, project restores → the handler states show there.
    fx.write_user(&user_settings(
        ups,
        stop,
        &[("disableAllHooks", json!(true))],
    ));
    let p = fx.project("q", Some(json!({"disableAllHooks": false})), None);
    let g = fx.check(None, std::slice::from_ref(&p));
    assert_eq!(record_line(&g), ("disabled", "disabled"));
    let mut want = BTreeMap::new();
    want.insert((p.clone(), "UserPromptSubmit".to_string()), "skipped_if");
    want.insert((p.clone(), "Stop".to_string()), "timeout_low");
    assert_eq!(project_lines(&g), want);
}

/// R1, C5: under managed_only and D3's states, no project entry.
#[test]
fn r1_no_project_entry_under_managed_only_or_d3_states() {
    let fx = Fx::new();
    let p = fx.project("p", Some(json!({"disableAllHooks": true})), None);
    let m = fx.managed(Some(json!({"allowManagedHooksOnly": true})));
    let g = fx.check(Some(&m), std::slice::from_ref(&p));
    assert_eq!(record_line(&g), ("managed_only", "managed_only"));
    assert!(project_lines(&g).is_empty(), "{g:?}");
    // missing
    fx.write_user(&json!({"hooks": {"UserPromptSubmit": [], "Stop": []}}));
    let g = fx.check(None, std::slice::from_ref(&p));
    assert_eq!(record_line(&g), ("missing", "missing"));
    assert!(project_lines(&g).is_empty(), "{g:?}");
    // changed
    fx.write_user(&fx.plain_user(&[]));
    let g = check_in_time(&fx.home, None, None, std::slice::from_ref(&p));
    assert_eq!(record_line(&g), ("changed", "changed"));
    assert!(project_lines(&g).is_empty(), "{g:?}");
    // unreadable
    std::fs::write(&fx.settings, b"{oops").expect("write");
    let g = fx.check(None, std::slice::from_ref(&p));
    assert_eq!(record_line(&g), ("unreadable", "unreadable"));
    assert!(project_lines(&g).is_empty(), "{g:?}");
}

/// R1: `allowManagedHooksOnly` in a project file is ignored (C3).
#[test]
fn r1_managed_key_in_project_ignored() {
    let fx = Fx::new();
    let p = fx.project(
        "p",
        Some(json!({"allowManagedHooksOnly": true})),
        Some(json!({"allowManagedHooksOnly": true})),
    );
    let g = fx.check(None, std::slice::from_ref(&p));
    assert_eq!(record_line(&g), ("ok", "ok"));
    assert!(project_lines(&g).is_empty(), "{g:?}");
}

// ------------------------------------------------------------ R5 / §5 failure modes

/// Design §5, R5: an unreadable or invalid project file is skipped: the
/// next level down decides.
#[test]
fn r5_invalid_project_file_is_skipped() {
    for bad in [&b"{not json"[..], b"[]", b""] {
        let fx = Fx::new();
        let p = fx.project("p", None, Some(json!({"disableAllHooks": true})));
        std::fs::write(p.join(".claude").join("settings.local.json"), bad).expect("w");
        let g = fx.check(None, std::slice::from_ref(&p));
        assert_eq!(
            project_lines(&g),
            both(&p, "disabled"),
            "{:?}",
            String::from_utf8_lossy(bad)
        );
    }
}

/// R5 (D3 review M1): a project file that is a FIFO is skipped at once, never
/// waited on; the level below decides.
#[test]
fn r5_fifo_project_file_is_skipped_without_blocking() {
    let fx = Fx::new();
    let p = fx.project("p", None, Some(json!({"disableAllHooks": true})));
    mkfifo(&p.join(".claude").join("settings.local.json"));
    let g = fx.check(None, std::slice::from_ref(&p));
    assert_eq!(project_lines(&g), both(&p, "disabled"));
    // Both project files FIFOs: no project level at all → no entry.
    let q = fx.project("q", None, None);
    mkfifo(&q.join(".claude").join("settings.local.json"));
    mkfifo(&q.join(".claude").join("settings.json"));
    let g = fx.check(None, std::slice::from_ref(&q));
    assert_eq!(record_line(&g), ("ok", "ok"));
    assert!(project_lines(&g).is_empty(), "{g:?}");
}

/// R5: a project file larger than 4 MiB is skipped (bounded read).
#[test]
fn r5_oversize_project_file_is_skipped() {
    let fx = Fx::new();
    let p = fx.project("p", None, Some(json!({"disableAllHooks": true})));
    let pad = "x".repeat(4 * 1024 * 1024 + 1);
    std::fs::write(
        p.join(".claude").join("settings.local.json"),
        json!({"disableAllHooks": false, "pad": pad}).to_string(),
    )
    .expect("big");
    let g = fx.check(None, std::slice::from_ref(&p));
    assert_eq!(project_lines(&g), both(&p, "disabled"));
}

/// R5: a project file that is a symlink to an endless device is skipped.
#[test]
fn r5_project_file_symlink_to_device_is_skipped() {
    let fx = Fx::new();
    let p = fx.project("p", None, Some(json!({"disableAllHooks": true})));
    std::os::unix::fs::symlink("/dev/zero", p.join(".claude").join("settings.local.json"))
        .expect("symlink");
    let g = fx.check(None, std::slice::from_ref(&p));
    assert_eq!(project_lines(&g), both(&p, "disabled"));
}

/// Design §5: a managed file that is a FIFO, oversize, or not valid is
/// skipped without blocking: no managed level.
#[test]
fn r5_bad_managed_file_is_skipped_without_blocking() {
    let fx = Fx::new();
    fx.write_user(&fx.plain_user(&[("disableAllHooks", json!(true))]));
    let fifo = fx.dir.path().join("managed-fifo.json");
    mkfifo(&fifo);
    assert_eq!(
        record_line(&fx.check(Some(&fifo), &[])),
        ("disabled", "disabled")
    );
    let big = fx.dir.path().join("managed-big.json");
    let pad = "x".repeat(4 * 1024 * 1024 + 1);
    std::fs::write(
        &big,
        json!({"disableAllHooks": false, "allowManagedHooksOnly": true, "pad": pad}).to_string(),
    )
    .expect("big");
    assert_eq!(
        record_line(&fx.check(Some(&big), &[])),
        ("disabled", "disabled")
    );
    let bad = fx.dir.path().join("managed-bad.json");
    std::fs::write(&bad, b"{\"allowManagedHooksOnly\": true,").expect("bad");
    assert_eq!(
        record_line(&fx.check(Some(&bad), &[])),
        ("disabled", "disabled")
    );
}

// ------------------------------------------------------------ R6

/// R6: nothing in any settings file is changed by the check.
#[test]
fn r6_no_file_changed() {
    let fx = Fx::new();
    fx.write_user(&fx.plain_user(&[("disableAllHooks", json!(true))]));
    let m = fx.managed(Some(json!({"allowManagedHooksOnly": false})));
    let p = fx.project(
        "p",
        Some(json!({"disableAllHooks": false})),
        Some(json!({"disableAllHooks": true})),
    );
    let files = [
        fx.settings.clone(),
        m.clone(),
        p.join(".claude").join("settings.local.json"),
        p.join(".claude").join("settings.json"),
    ];
    let before: Vec<Vec<u8>> = files.iter().map(|f| std::fs::read(f).expect("r")).collect();
    let _ = fx.check(Some(&m), std::slice::from_ref(&p));
    for (f, b) in files.iter().zip(before) {
        assert_eq!(std::fs::read(f).expect("r"), b, "{} changed", f.display());
    }
}

// ------------------------------------------------------------ check_all

/// Design §1: `check_all` keeps its signature, uses no projects (every entry
/// has `None`), and sees the new states from the user settings.
#[test]
fn d1_check_all_no_projects() {
    if real_managed_present() {
        eprintln!("skipped: a managed settings file exists on this machine (C7)");
        return;
    }
    let fx = Fx::new();
    fx.write_user(&fx.plain_user(&[("disableAllHooks", json!(true))]));
    let got = hookcfg::check_all(&fx.home, Some(fx.hash));
    assert_eq!(got.len(), 2, "{got:?}");
    for (r, _ev, st, proj) in &got {
        assert_eq!(r.settings, fx.settings);
        assert_eq!(*st, EntryState::Disabled);
        assert_eq!(*proj, None);
    }
    let ups = handler_obj(&fx.command, &[("timeout", json!(1))]);
    fx.write_user(&user_settings(ups, fx.ours(), &[]));
    let got = hookcfg::check_all(&fx.home, Some(fx.hash));
    let m: BTreeMap<String, EntryState> = got
        .into_iter()
        .map(|(_, e, s, p)| {
            assert_eq!(p, None);
            (e, s)
        })
        .collect();
    assert_eq!(m["UserPromptSubmit"], EntryState::TimeoutLow);
    assert_eq!(m["Stop"], EntryState::Ok);
}

/// D3 R15 unchanged: a damaged `hooks.json` is still one `unreadable` entry
/// with host `*`, also with projects given.
#[test]
fn d3_damaged_records_still_one_entry() {
    let d = tmp();
    std::fs::write(d.path().join("hooks.json"), b"{damaged").expect("w");
    let p = d.path().join("proj");
    std::fs::create_dir_all(p.join(".claude")).expect("p");
    std::fs::write(
        p.join(".claude").join("settings.local.json"),
        json!({"disableAllHooks": true}).to_string(),
    )
    .expect("w");
    let got = hookcfg::check_all_with(d.path(), Some([1; 32]), None, &[p]);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0.host, "*");
    assert_eq!(got[0].2, EntryState::Unreadable);
    assert_eq!(got[0].3, None);
}
