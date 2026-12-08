//! specs/D3d design §6 (`cli/tests/hooks_check_disabled.rs`): `phrone hooks
//! check [--home <dir>] [--project <dir>]` through the binary.
//! Requirements covered: R1 (the new states on the record lines), R2 (the
//! project levels for `--project`; without it, managed and user only), R3
//! (one extra line `<host> <settings> <event> <state> project=<dir>` where a
//! project's state differs; exit 0 only when every line is `ok`), R6 (a
//! warning, nothing changed in any settings file; exit 1), R7 (one line
//! saying what is not checked).
//! Decisions 059 §3, 051 §5, 040; threat T3.
//!
//! Every run has HOME set to a temp folder and explicit temp files; the real
//! `~/.claude` is never touched. Settings are hand-built JSON from the
//! documented keys. The install record is written with `phrone hooks
//! install` (D3 R13), whose command is the running binary, so the record
//! lines are `ok` before the D3d keys are added.
//!
//! Written by the test author from the spec only.
//!
//! Choices beyond the spec:
//! - C1. A project line is recognised by a whitespace-separated word exactly
//!   `project=<dir>` (the dir as given on the command line, absolute, no
//!   spaces in these tests); a record line has no word starting `project=`.
//!   The order of the other words is not checked beyond holding the event
//!   and the state as words.
//! - C2. The R7 limits line may go to stdout or stderr (D3's
//!   `r14_check_ok` counts exactly two lines on stdout; stderr keeps that
//!   test whole). It is recognised as the one line mentioning both
//!   `--settings` and `managed-settings.d` and saying "not checked"
//!   (case-insensitive), and it names no event.
//! - C3. The limits line is required whenever there is at least one install
//!   record; with no record the spec does not say, so it is not tested.
//! - C4. Exit code with a project line: R3 "exit 0 only when every line is
//!   `ok`" — a `disabled` project line alone gives 1; a record line
//!   `disabled` with a project line `ok` still gives 1.
//! - C5. These tests assume no managed settings file at the documented path
//!   on the machine (true on the author's machine, 2026-12-08); otherwise
//!   they are skipped with a note, since the CLI has no managed-path flag.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_phrone");

fn tmp() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::Builder::new()
        .prefix("phd3dc-")
        .tempdir()
        .expect("temp dir");
    let p = d.path().canonicalize().expect("canonical");
    (d, p)
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn run(args: &[String], fake_home: &Path) -> Output {
    Command::new(EXE)
        .args(args)
        .env_remove("PHRONE_HOME")
        .env_remove("CLAUDE_PROJECT_DIR")
        .env("HOME", fake_home)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run phrone")
}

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
            eprintln!("skipped: a managed settings file exists on this machine (C5)");
            return;
        }
    };
}

struct Fx {
    _d: tempfile::TempDir,
    t: PathBuf,
    home: PathBuf,
    settings: PathBuf,
    user: PathBuf,
}

impl Fx {
    /// Install through the binary into a temp settings file (record lines ok).
    fn new() -> Fx {
        let (d, t) = tmp();
        let home = t.join("home");
        std::fs::create_dir(&home).expect("home");
        let user = t.join("user");
        std::fs::create_dir(&user).expect("user");
        let settings = t.join("settings.json");
        let o = run(
            &[
                "hooks".into(),
                "install".into(),
                "--host".into(),
                "claude-code".into(),
                "--settings".into(),
                s(&settings),
                "--home".into(),
                s(&home),
            ],
            &user,
        );
        assert_eq!(o.status.code(), Some(0), "install: {}", text(&o.stderr));
        Fx {
            _d: d,
            t,
            home,
            settings,
            user,
        }
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&std::fs::read(&self.settings).expect("read")).expect("json")
    }

    fn set_top(&self, k: &str, v: Value) {
        let mut j = self.json();
        j[k] = v;
        std::fs::write(&self.settings, serde_json::to_vec_pretty(&j).expect("s")).expect("w");
    }

    /// Set a key on our handler (the only handler) of `event`.
    fn set_handler(&self, event: &str, k: &str, v: Value) {
        let mut j = self.json();
        j["hooks"][event][0]["hooks"][0][k] = v;
        std::fs::write(&self.settings, serde_json::to_vec_pretty(&j).expect("s")).expect("w");
    }

    fn project(&self, name: &str, local: Option<Value>, shared: Option<Value>) -> PathBuf {
        let p = self.t.join("projects").join(name);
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

    fn check(&self, projects: &[&Path]) -> Output {
        let mut a: Vec<String> = vec![
            "hooks".into(),
            "check".into(),
            "--home".into(),
            s(&self.home),
        ];
        for p in projects {
            a.push("--project".into());
            a.push(s(p));
        }
        run(&a, &self.user)
    }
}

fn words(l: &str) -> Vec<String> {
    l.split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric() && c != '_')
                .to_string()
        })
        .collect()
}

fn is_project_line(l: &str) -> bool {
    l.split_whitespace().any(|w| w.starts_with("project="))
}

fn names_event(l: &str) -> bool {
    words(l)
        .iter()
        .any(|w| w == "UserPromptSubmit" || w == "Stop")
}

/// The record line's state for `event` (C1).
fn record_state(out: &str, event: &str) -> String {
    let ls: Vec<&str> = out
        .lines()
        .filter(|l| !is_project_line(l) && words(l).iter().any(|w| w == event))
        .collect();
    assert_eq!(ls.len(), 1, "one record line for {event}: {out:?}");
    state_of(ls[0])
}

const STATES: [&str; 8] = [
    "ok",
    "missing",
    "changed",
    "unreadable",
    "managed_only",
    "disabled",
    "skipped_if",
    "timeout_low",
];

fn state_of(l: &str) -> String {
    let st: Vec<String> = words(l)
        .into_iter()
        .filter(|w| STATES.contains(&w.as_str()))
        .collect();
    assert_eq!(st.len(), 1, "one state word in {l:?}");
    st[0].clone()
}

/// Project lines: `(dir, event, state)`, sorted.
fn project_lines(out: &str) -> Vec<(String, String, String)> {
    let mut v: Vec<(String, String, String)> = out
        .lines()
        .filter(|l| is_project_line(l))
        .map(|l| {
            let dir = l
                .split_whitespace()
                .find_map(|w| w.strip_prefix("project="))
                .expect("project=")
                .to_string();
            let ev = ["UserPromptSubmit", "Stop"]
                .into_iter()
                .find(|e| words(l).iter().any(|w| w == e))
                .unwrap_or_else(|| panic!("no event in {l:?}"))
                .to_string();
            (dir, ev, state_of(l))
        })
        .collect();
    v.sort();
    v
}

fn both(p: &Path, st: &str) -> Vec<(String, String, String)> {
    vec![
        (s(p), "Stop".into(), st.into()),
        (s(p), "UserPromptSubmit".into(), st.into()),
    ]
}

/// R3: a project line also names the record's host and settings path.
fn assert_project_line_shape(out: &str, settings: &Path) {
    for l in out.lines().filter(|l| is_project_line(l)) {
        let ws: Vec<&str> = l.split_whitespace().collect();
        assert!(ws.contains(&"claude-code"), "host in {l:?}");
        assert!(l.contains(&s(settings)), "settings path in {l:?}");
    }
}

// ------------------------------------------------------------ R1 on record lines

/// R1, R6: `disableAllHooks: true` in the user settings → `disabled` on both
/// record lines, exit 1, and the settings file is not changed.
#[test]
fn r1_r6_disabled_record_lines_exit_1() {
    skip_if_managed!();
    let fx = Fx::new();
    fx.set_top("disableAllHooks", json!(true));
    let before = std::fs::read(&fx.settings).expect("r");
    let o = fx.check(&[]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{out}");
    assert_eq!(record_state(&out, "UserPromptSubmit"), "disabled", "{out}");
    assert_eq!(record_state(&out, "Stop"), "disabled", "{out}");
    assert!(project_lines(&out).is_empty(), "{out}");
    assert_eq!(std::fs::read(&fx.settings).expect("r"), before, "R6");
}

/// R1 negative control: false or a non-boolean flag → `ok`, exit 0.
#[test]
fn r1_flag_false_or_not_boolean_is_ok() {
    skip_if_managed!();
    let fx = Fx::new();
    for v in [json!(false), json!("true"), json!(1)] {
        fx.set_top("disableAllHooks", v.clone());
        let o = fx.check(&[]);
        let out = text(&o.stdout);
        assert_eq!(o.status.code(), Some(0), "{v}: {out}");
        assert_eq!(record_state(&out, "UserPromptSubmit"), "ok", "{v}");
        assert_eq!(record_state(&out, "Stop"), "ok", "{v}");
    }
}

/// R1: `if` on our handler → `skipped_if`; a low timeout → `timeout_low`;
/// exit 1.
#[test]
fn r1_skipped_if_and_timeout_low_exit_1() {
    skip_if_managed!();
    let fx = Fx::new();
    fx.set_handler("UserPromptSubmit", "if", json!("Bash(git *)"));
    fx.set_handler("Stop", "timeout", json!(1));
    let o = fx.check(&[]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{out}");
    assert_eq!(
        record_state(&out, "UserPromptSubmit"),
        "skipped_if",
        "{out}"
    );
    assert_eq!(record_state(&out, "Stop"), "timeout_low", "{out}");
    // Negative control: timeout 2 is fine.
    let fx = Fx::new();
    fx.set_handler("Stop", "timeout", json!(2));
    let o = fx.check(&[]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stdout));
}

/// R1, C3 of the core tests: `allowManagedHooksOnly` in user settings is
/// not the managed file: still `ok`.
#[test]
fn r1_managed_key_in_user_settings_is_ignored() {
    skip_if_managed!();
    let fx = Fx::new();
    fx.set_top("allowManagedHooksOnly", json!(true));
    let o = fx.check(&[]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{out}");
    assert_eq!(record_state(&out, "Stop"), "ok");
}

// ------------------------------------------------------------ R2, R3 --project

/// R2: without `--project`, a project's files are never read: the record
/// lines alone, `ok`.
#[test]
fn r2_without_project_only_managed_and_user() {
    skip_if_managed!();
    let fx = Fx::new();
    let _p = fx.project("p", Some(json!({"disableAllHooks": true})), None);
    let o = fx.check(&[]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{out}");
    assert!(project_lines(&out).is_empty(), "{out}");
}

/// R3: a project whose local settings disable all hooks → one line per
/// event with `project=<dir>`, state `disabled`; the record lines stay `ok`;
/// exit 1 (C4).
#[test]
fn r3_project_disabled_lines_and_exit_1() {
    skip_if_managed!();
    let fx = Fx::new();
    let p = fx.project("p", Some(json!({"disableAllHooks": true})), None);
    let o = fx.check(&[&p]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{out}");
    assert_eq!(record_state(&out, "UserPromptSubmit"), "ok", "{out}");
    assert_eq!(record_state(&out, "Stop"), "ok", "{out}");
    assert_eq!(project_lines(&out), both(&p, "disabled"), "{out}");
    assert_project_line_shape(&out, &fx.settings);
}

/// R3 negative control: a project with the same state as the record line
/// (nothing set, or local false over project true) gives no line; exit 0.
#[test]
fn r3_no_line_when_state_is_the_same() {
    skip_if_managed!();
    let fx = Fx::new();
    let quiet = fx.project("quiet", None, None);
    let restored = fx.project(
        "restored",
        Some(json!({"disableAllHooks": false})),
        Some(json!({"disableAllHooks": true})),
    );
    let junk = fx.project("junk", Some(json!({"disableAllHooks": "true"})), None);
    let o = fx.check(&[&quiet, &restored, &junk]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{out}");
    assert!(project_lines(&out).is_empty(), "{out}");
}

/// R2, R3: user-level `true`, a project file restores `false` → record lines
/// `disabled`, project lines `ok`; exit 1 (C4: a record line is not ok).
#[test]
fn r2_project_restores_over_user_true() {
    skip_if_managed!();
    let fx = Fx::new();
    fx.set_top("disableAllHooks", json!(true));
    let p = fx.project("p", None, Some(json!({"disableAllHooks": false})));
    let other = fx.project("other", None, None);
    let o = fx.check(&[&p, &other]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{out}");
    assert_eq!(record_state(&out, "Stop"), "disabled", "{out}");
    assert_eq!(project_lines(&out), both(&p, "ok"), "{out}");
    assert_project_line_shape(&out, &fx.settings);
}

/// R3: several `--project` flags, each on its own; local wins over project.
#[test]
fn r3_several_projects() {
    skip_if_managed!();
    let fx = Fx::new();
    let a = fx.project("a", None, Some(json!({"disableAllHooks": true})));
    let b = fx.project(
        "b",
        Some(json!({"disableAllHooks": true})),
        Some(json!({"disableAllHooks": false})),
    );
    let c = fx.project("c", None, None);
    let o = fx.check(&[&a, &b, &c]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{out}");
    let mut want = both(&a, "disabled");
    want.extend(both(&b, "disabled"));
    want.sort();
    assert_eq!(project_lines(&out), want, "{out}");
}

/// R5 / design §5: a project file that is a FIFO is skipped, not waited on
/// (the run is bounded by a timeout); the level below decides.
#[test]
fn r5_fifo_project_file_does_not_block() {
    skip_if_managed!();
    let fx = Fx::new();
    let p = fx.project("p", None, Some(json!({"disableAllHooks": true})));
    let st = Command::new("mkfifo")
        .arg(p.join(".claude").join("settings.local.json"))
        .status()
        .expect("mkfifo");
    assert!(st.success());
    let args: Vec<String> = vec![
        "hooks".into(),
        "check".into(),
        "--home".into(),
        s(&fx.home),
        "--project".into(),
        s(&p),
    ];
    let user = fx.user.clone();
    let mut child = Command::new(EXE)
        .args(&args)
        .env_remove("PHRONE_HOME")
        .env_remove("CLAUDE_PROJECT_DIR")
        .env("HOME", &user)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    let pid = child.id();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(_st) = child.try_wait().expect("wait") {
            break;
        }
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            panic!("phrone hooks check (pid {pid}) blocked on a FIFO project file");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let o = child.wait_with_output().expect("output");
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{out}");
    assert_eq!(project_lines(&out), both(&p, "disabled"), "{out}");
}

// ------------------------------------------------------------ R7

/// R7: one line saying what is not checked (C2, C3); with all `ok`, the exit
/// is still 0.
#[test]
fn r7_limits_line() {
    skip_if_managed!();
    let fx = Fx::new();
    let o = fx.check(&[]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stdout));
    let all = format!("{}\n{}", text(&o.stdout), text(&o.stderr));
    let ls: Vec<&str> = all
        .lines()
        .filter(|l| l.contains("--settings") && l.contains("managed-settings.d"))
        .collect();
    assert_eq!(ls.len(), 1, "one limits line: {all:?}");
    assert!(ls[0].to_lowercase().contains("not checked"), "{:?}", ls[0]);
    assert!(!names_event(ls[0]), "{:?}", ls[0]);
    assert!(!is_project_line(ls[0]), "{:?}", ls[0]);
}

// ------------------------------------------------------- review (2026-12-08)

/// Review L2: a `--project` that is not a directory is a usage error (exit 2,
/// named on stderr), never a silent "checked".
#[test]
fn l2_project_that_is_not_a_directory_is_refused() {
    let fx = Fx::new();
    let missing = fx.t.join("no-such-project");
    let o = fx.check(&[&missing]);
    assert_eq!(o.status.code(), Some(2), "stdout: {}", text(&o.stdout));
    assert!(
        text(&o.stderr).contains("no-such-project"),
        "{}",
        text(&o.stderr)
    );
    let file = fx.t.join("a-file");
    std::fs::write(&file, b"x").expect("w");
    let o = fx.check(&[&file]);
    assert_eq!(o.status.code(), Some(2));
}

/// Review L6: the limits line is on stderr only (design §7).
#[test]
fn l6_limits_line_on_stderr_only() {
    let fx = Fx::new();
    let o = fx.check(&[]);
    assert!(
        text(&o.stderr).contains("managed-settings.d"),
        "{}",
        text(&o.stderr)
    );
    assert!(
        !text(&o.stdout).contains("managed-settings.d"),
        "{}",
        text(&o.stdout)
    );
}
