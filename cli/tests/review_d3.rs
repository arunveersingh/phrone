//! specs/D3 review findings, regression tests written before the fixes:
//! M2 / decision 059 §1 (install edits the target of a symlinked settings
//! file, keeps the link), L7 / 059 §2 (a home from PHRONE_HOME goes into the
//! hook command as --home), L5 / R9b (a payload over 1 MiB whose text is
//! not is still a turn; over 2 MiB is too-large), L6 (the stale-hook line
//! says turns are captured twice).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_phrone");

fn tmp() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::Builder::new()
        .prefix("phd3v-")
        .tempdir()
        .expect("temp dir");
    let p = d.path().canonicalize().expect("canonical");
    (d, p)
}

fn run(args: &[String], stdin: &[u8], env: &[(&str, &str)], home_env: &Path) -> Output {
    let mut c = Command::new(EXE);
    c.args(args)
        .env_remove("PHRONE_HOME")
        .env_remove("CLAUDE_PROJECT_DIR")
        .env("HOME", home_env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env {
        c.env(k, v);
    }
    let mut child = c.spawn().expect("spawn");
    let mut sin = child.stdin.take().expect("stdin");
    let data = stdin.to_vec();
    let w = std::thread::spawn(move || {
        let _ = sin.write_all(&data);
    });
    let out = child.wait_with_output().expect("wait");
    let _ = w.join();
    out
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn json_of(p: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(p).expect("read")).expect("json")
}

fn commands(v: &Value, event: &str) -> Vec<String> {
    v["hooks"][event]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .flat_map(|g| g["hooks"].as_array().cloned().unwrap_or_default())
        .filter_map(|h| h["command"].as_str().map(str::to_string))
        .collect()
}

/// M2, decision 059 §1: a symlinked settings file: the target gets the
/// hooks, the link stays a link, the backup is next to the target.
#[test]
fn m2_install_edits_the_target_of_a_symlink() {
    let (_d, t) = tmp();
    let dot = t.join("dotfiles");
    std::fs::create_dir(&dot).expect("dotfiles");
    let target = dot.join("settings.json");
    std::fs::write(&target, b"{\"model\": \"opus\"}").expect("target");
    let claude = t.join("claude");
    std::fs::create_dir(&claude).expect("claude");
    let link = claude.join("settings.json");
    std::os::unix::fs::symlink(&target, &link).expect("symlink");
    let a: Vec<String> = vec![
        "hooks".into(),
        "install".into(),
        "--host".into(),
        "claude-code".into(),
        "--settings".into(),
        s(&link),
        "--home".into(),
        s(&t),
    ];
    let o = run(&a, b"", &[], &t);
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let meta = std::fs::symlink_metadata(&link).expect("link");
    assert!(meta.file_type().is_symlink(), "the link was replaced");
    let v = json_of(&target);
    assert_eq!(v["model"], json!("opus"));
    assert_eq!(commands(&v, "Stop").len(), 1, "{v}");
    assert_eq!(commands(&v, "UserPromptSubmit").len(), 1, "{v}");
    let backups: Vec<String> = std::fs::read_dir(&dot)
        .expect("ls")
        .map(|e| e.expect("e").file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("settings.json.phrone-backup-"))
        .collect();
    assert_eq!(backups.len(), 1, "backup next to the target: {backups:?}");
    let beside_link: Vec<String> = std::fs::read_dir(&claude)
        .expect("ls")
        .map(|e| e.expect("e").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(beside_link, vec!["settings.json"], "{beside_link:?}");
}

/// L7, decision 059 §2: home from PHRONE_HOME (no --home) → the hook
/// command carries `--home <that home>`.
#[test]
fn l7_phrone_home_goes_into_the_command() {
    let (_d, t) = tmp();
    let ph = t.join("ph");
    std::fs::create_dir(&ph).expect("ph");
    let settings = t.join("settings.json");
    let a: Vec<String> = vec![
        "hooks".into(),
        "install".into(),
        "--host".into(),
        "claude-code".into(),
        "--settings".into(),
        s(&settings),
    ];
    let o = run(&a, b"", &[("PHRONE_HOME", &s(&ph))], &t);
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let c = commands(&json_of(&settings), "Stop");
    assert_eq!(c.len(), 1);
    assert!(
        c[0].ends_with(&format!(" hook --host claude-code --home {}", s(&ph))),
        "{}",
        c[0]
    );
    assert!(ph.join("hooks.json").is_file(), "record under PHRONE_HOME");
}

/// L7: with neither --home nor PHRONE_HOME, the default home is left out.
#[test]
fn l7_default_home_is_left_out() {
    let (_d, t) = tmp();
    let settings = t.join("settings.json");
    let a: Vec<String> = vec![
        "hooks".into(),
        "install".into(),
        "--host".into(),
        "claude-code".into(),
        "--settings".into(),
        s(&settings),
    ];
    let o = run(&a, b"", &[], &t);
    assert_eq!(o.status.code(), Some(0));
    let c = commands(&json_of(&settings), "Stop");
    assert!(c[0].ends_with(" hook --host claude-code"), "{}", c[0]);
    assert!(t.join(".phrone").join("hooks.json").is_file());
}

fn hook_args(home: &Path) -> Vec<String> {
    vec![
        "hook".into(),
        "--host".into(),
        "claude-code".into(),
        "--home".into(),
        s(home),
    ]
}

fn spooled(home: &Path) -> usize {
    match std::fs::read_dir(home.join("spool")) {
        Ok(rd) => rd
            .filter_map(Result::ok)
            .filter(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                n.ends_with(".json") && !n.starts_with('.')
            })
            .count(),
        Err(_) => 0,
    }
}

/// L5, R9b: a payload over 1 MiB whose text is under it is still a turn.
#[test]
fn l5_payload_over_1_mib_with_small_text_is_a_turn() {
    let (_d, t) = tmp();
    let p = json!({
        "hook_event_name": "Stop", "session_id": "s", "cwd": "/c",
        "last_assistant_message": "a".repeat(700 * 1024),
        "background_tasks": "b".repeat(600 * 1024)
    })
    .to_string();
    assert!(p.len() > 1024 * 1024);
    let o = run(&hook_args(&t), p.as_bytes(), &[], &t);
    assert_eq!(o.status.code(), Some(0));
    assert!(
        o.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert_eq!(spooled(&t), 1);
}

/// L5, R9b: a payload over 2 MiB is too-large.
#[test]
fn l5_payload_over_2_mib_is_too_large() {
    let (_d, t) = tmp();
    let p = json!({
        "hook_event_name": "Stop", "session_id": "s", "cwd": "/c",
        "last_assistant_message": "a", "x": "b".repeat(2 * 1024 * 1024)
    })
    .to_string();
    let o = run(&hook_args(&t), p.as_bytes(), &[], &t);
    assert_eq!(o.status.code(), Some(0));
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(err.contains("too-large"), "{err}");
    assert_eq!(spooled(&t), 0);
}

/// L6: the stale-hook line says turns are captured twice until removed.
#[test]
fn l6_stale_hook_line_says_twice() {
    let (_d, t) = tmp();
    let settings = t.join("settings.json");
    let old = "/old/place/phrone hook --host claude-code";
    let g = json!({"hooks": [{"type": "command", "command": old, "timeout": 10}]});
    std::fs::write(
        &settings,
        json!({"hooks": {"Stop": [g.clone()], "UserPromptSubmit": [g]}}).to_string(),
    )
    .expect("write");
    let a: Vec<String> = vec![
        "hooks".into(),
        "install".into(),
        "--host".into(),
        "claude-code".into(),
        "--settings".into(),
        s(&settings),
        "--home".into(),
        s(&t),
    ];
    let o = run(&a, b"", &[], &t);
    assert_eq!(o.status.code(), Some(0));
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    let line = out
        .lines()
        .find(|l| l.contains(old))
        .unwrap_or_else(|| panic!("{out}"));
    assert!(line.contains("changed") && line.contains("twice"), "{line}");
}
