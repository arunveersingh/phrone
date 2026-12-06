//! specs/D3 design §6 "Limits set by the implementer" (stated after the
//! mutation run): behaviours of the `phrone` binary that no test held.
//! - Usage lines name the reason (`--host is required`).
//! - No settings path without a home (`no --settings and no HOME`).
//! - What `redact` reads; a fixture folder that cannot be listed.
//! - `redact` write errors (`exists, left as it is` vs other errors).
//! - R9b's bound is inclusive (2 × `MAX_BODY`).
//! - Install never overwrites a settings file it cannot read (mode 0000,
//!   FIFO, larger than 4 MiB).
//! - The 4 MiB bound is inclusive (`phrone hooks check`).
//! - Install's refusal names its reason (R13 wrong types).
//! - R13 last point with a quoted older program (`changed`).
//!
//! Every run has HOME set to a temp folder (or empty where the test says
//! so), no PHRONE_HOME unless set by the test: the real `~/.claude` and the
//! real home are never touched.
//!
//! Written by the test author from the spec only.

use std::io::Write;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_phrone");

/// One spawn of `phrone` at a time in this file (as in `cli/tests/hook.rs`):
/// on macOS a pipe becomes close-on-exec only after it is created, so a
/// child spawned at that moment can inherit another test's stdin pipe.
static SPAWN: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// No run in this file may take longer than this (a FIFO must not hang it).
const LIMIT: Duration = Duration::from_secs(30);

/// A canonical temp folder (macOS temp paths go through a symlink).
fn tmp() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::Builder::new()
        .prefix("phd3g-")
        .tempdir()
        .expect("temp dir");
    let p = d.path().canonicalize().expect("canonical");
    (d, p)
}

#[derive(Default)]
struct Run<'a> {
    args: Vec<String>,
    stdin: Option<&'a [u8]>,
    /// `Some("")` sets HOME to the empty string; `None` a throwaway folder.
    home_env: Option<&'a str>,
    phrone_home: Option<&'a Path>,
    cwd: Option<&'a Path>,
}

/// Run the binary with a time limit: past `LIMIT` the child is killed and
/// the test fails.
fn go(r: Run) -> Output {
    let _one = SPAWN.lock().unwrap_or_else(|e| e.into_inner());
    let (_scratch, sp) = tmp();
    let mut c = Command::new(EXE);
    c.args(&r.args)
        .env_remove("PHRONE_HOME")
        .env_remove("CLAUDE_PROJECT_DIR")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match r.home_env {
        Some(h) => c.env("HOME", h),
        None => c.env("HOME", &sp),
    };
    if let Some(p) = r.phrone_home {
        c.env("PHRONE_HOME", p);
    }
    if let Some(d) = r.cwd {
        c.current_dir(d);
    }
    c.stdin(if r.stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let mut child = c.spawn().expect("spawn phrone");
    let pid = child.id();
    let writer = r.stdin.map(|data| {
        let mut sin = child.stdin.take().expect("stdin");
        let data = data.to_vec();
        std::thread::spawn(move || {
            let _ = sin.write_all(&data);
        })
    });
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });
    let out = match rx.recv_timeout(LIMIT) {
        Ok(o) => o.expect("wait"),
        Err(_) => {
            let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
            panic!("phrone {:?} did not exit within {LIMIT:?}", r.args);
        }
    };
    if let Some(w) = writer {
        let _ = w.join();
    }
    out
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd.map(|e| e.expect("entry").path()).collect(),
        Err(_) => Vec::new(),
    };
    v.sort();
    v
}

fn json_of(p: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(p).expect("read")).expect("json")
}

fn mode(p: &Path) -> u32 {
    std::fs::symlink_metadata(p)
        .expect("stat")
        .permissions()
        .mode()
        & 0o7777
}

fn backups(settings: &Path) -> Vec<PathBuf> {
    let name = s(Path::new(settings.file_name().expect("n")));
    let prefix = format!("{name}.phrone-backup-");
    files(settings.parent().expect("parent"))
        .into_iter()
        .filter(|p| s(Path::new(p.file_name().expect("n"))).starts_with(&prefix))
        .collect()
}

fn install_args(settings: &Path, home: &Path) -> Vec<String> {
    let mut a = strs(&["hooks", "install", "--host", "claude-code", "--settings"]);
    a.push(s(settings));
    a.push("--home".into());
    a.push(s(home));
    a
}

fn install(settings: &Path, home: &Path) -> Output {
    go(Run {
        args: install_args(settings, home),
        ..Run::default()
    })
}

/// Every hook command under `hooks.<event>`.
fn commands(settings: &Value, event: &str) -> Vec<String> {
    settings["hooks"][event]
        .as_array()
        .unwrap_or_else(|| panic!("hooks.{event} is not a list: {settings}"))
        .iter()
        .flat_map(|g| g["hooks"].as_array().cloned().unwrap_or_default())
        .filter(|h| h["type"] == json!("command"))
        .filter_map(|h| h["command"].as_str().map(str::to_string))
        .collect()
}

/// The words of a line, punctuation trimmed.
fn words(l: &str) -> Vec<String> {
    l.split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric() && c != '_')
                .to_string()
        })
        .collect()
}

/// R14: the one line printed for `event`.
fn state_line(out: &str, event: &str) -> String {
    let ls: Vec<&str> = out
        .lines()
        .filter(|l| words(l).iter().any(|w| w == event))
        .collect();
    assert_eq!(ls.len(), 1, "one line for {event}: {out:?}");
    ls[0].to_string()
}

fn has_state(line: &str, state: &str) -> bool {
    words(line).iter().any(|w| w == state)
}

const EVENTS: [&str; 2] = ["UserPromptSubmit", "Stop"];

// ------------------------------------------------- 1. usage lines name the reason

/// Design §6: `phrone hook` without `--host`: exit 0, stdout empty, one
/// stderr line `phrone: usage: <reason>; ...` naming `--host is required`.
#[test]
fn usage_hook_without_host_names_the_reason() {
    let (_d, t) = tmp();
    let mut args = strs(&["hook", "--home"]);
    args.push(s(&t));
    let o = go(Run {
        args,
        stdin: Some(b"{}"),
        ..Run::default()
    });
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert!(o.stdout.is_empty(), "stdout {:?}", text(&o.stdout));
    let err = text(&o.stderr);
    assert_eq!(err.lines().count(), 1, "{err:?}");
    assert!(err.starts_with("phrone:"), "{err:?}");
    assert!(err.contains("--host is required"), "{err:?}");
}

/// Design §6: `phrone hooks install` without `--host`: exit 2 and stderr
/// naming `--host is required`; nothing written.
#[test]
fn usage_install_without_host_names_the_reason() {
    let (_d, t) = tmp();
    let settings = t.join("settings.json");
    let mut args = strs(&["hooks", "install", "--settings"]);
    args.push(s(&settings));
    args.push("--home".into());
    args.push(s(&t));
    let o = go(Run {
        args,
        ..Run::default()
    });
    assert_eq!(o.status.code(), Some(2), "{}", text(&o.stderr));
    assert!(
        text(&o.stderr).contains("--host is required"),
        "{}",
        text(&o.stderr)
    );
    assert!(!settings.exists(), "settings written");
    assert!(!t.join("hooks.json").exists(), "record written");
}

// ------------------------------------------- 2. no settings path without a home

/// Design §6: install without `--settings` and with `HOME` empty is a usage
/// error (exit 2, `no --settings and no HOME`); nothing is written anywhere,
/// in particular no `.claude` in the current folder and nothing in the home.
#[test]
fn install_without_settings_and_empty_home_writes_nothing() {
    let (_d, t) = tmp();
    let home = t.join("ph");
    std::fs::create_dir(&home).expect("home");
    let cwd = t.join("cwd");
    std::fs::create_dir(&cwd).expect("cwd");
    let o = go(Run {
        args: strs(&["hooks", "install", "--host", "claude-code"]),
        home_env: Some(""),
        phrone_home: Some(&home),
        cwd: Some(&cwd),
        ..Run::default()
    });
    assert_eq!(o.status.code(), Some(2), "{}", text(&o.stderr));
    assert!(
        text(&o.stderr).contains("no --settings and no HOME"),
        "{}",
        text(&o.stderr)
    );
    assert!(
        !cwd.join(".claude").exists(),
        "a .claude folder was made in the cwd"
    );
    assert!(files(&cwd).is_empty(), "cwd: {:?}", files(&cwd));
    assert!(files(&home).is_empty(), "home: {:?}", files(&home));
}

// ------------------------------------------------------------- 3–5. redact

fn redact_args(home: &Path, to: &Path) -> Vec<String> {
    let mut a = strs(&["fixtures", "redact", "--host", "claude-code", "--to"]);
    a.push(s(to));
    a.push("--home".into());
    a.push(s(home));
    a
}

fn redact(home: &Path, to: &Path) -> Output {
    go(Run {
        args: redact_args(home, to),
        ..Run::default()
    })
}

fn fx_dir(home: &Path) -> PathBuf {
    home.join("fixtures").join("claude-code")
}

fn fixture_doc() -> Value {
    json!({"v": 1, "host": "claude-code", "recorded_at": "t",
           "stdin": "{\"prompt\": \"SECRET\"}", "env": {}})
}

/// Write a file into the fixture folder (made 0700, as R11 makes it).
fn put(home: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let d = fx_dir(home);
    std::fs::create_dir_all(&d).expect("mkdir");
    std::fs::set_permissions(
        home.join("fixtures"),
        std::fs::Permissions::from_mode(0o700),
    )
    .expect("chmod");
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    let p = d.join(name);
    std::fs::write(&p, bytes).expect("write");
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    p
}

fn put_fixture(home: &Path, name: &str) -> PathBuf {
    put(
        home,
        name,
        &serde_json::to_vec(&fixture_doc()).expect("ser"),
    )
}

const N1: &str = "00000000000000000001.json";

/// Design §6: only `*.json` files not starting with `.` are fixtures; any
/// other file is ignored: not named, not counted, no exit 1.
#[test]
fn redact_ignores_non_json_and_hidden_files() {
    let (_d, h) = tmp();
    let (_e, to) = tmp();
    put_fixture(&h, N1);
    put(&h, "notes.txt", b"not a fixture at all");
    put(
        &h,
        ".hidden.json",
        &serde_json::to_vec(&fixture_doc()).expect("ser"),
    );
    let o = redact(&h, &to);
    let err = text(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "{err}");
    assert_eq!(
        files(&to),
        vec![to.join(N1)],
        "only the real fixture's copy"
    );
    assert!(!err.contains("notes"), "notes.txt named: {err:?}");
    assert!(!err.contains("hidden"), ".hidden.json named: {err:?}");
    let out = text(&o.stdout);
    assert_eq!(out.lines().count(), 1, "one line per file written: {out:?}");
    assert!(!out.contains("notes") && !out.contains("hidden"), "{out:?}");
}

/// Design §6: a fixture folder that exists but cannot be listed (here a
/// regular file) is exit 1 with `cannot list fixtures`.
#[test]
fn redact_unlistable_fixture_folder_is_exit_1() {
    let (_d, h) = tmp();
    let (_e, to) = tmp();
    std::fs::create_dir(h.join("fixtures")).expect("mkdir");
    std::fs::set_permissions(h.join("fixtures"), std::fs::Permissions::from_mode(0o700))
        .expect("chmod");
    std::fs::write(fx_dir(&h), b"a file, not a folder").expect("write");
    let o = redact(&h, &to);
    let err = text(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "{err}");
    assert!(err.contains("cannot list fixtures"), "{err:?}");
    assert!(files(&to).is_empty());
}

/// Design §6 (contrast): a missing fixture folder means no fixtures, exit 0.
#[test]
fn redact_missing_fixture_folder_is_exit_0() {
    let (_d, h) = tmp();
    let (_e, to) = tmp();
    let o = redact(&h, &to);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert!(
        !text(&o.stderr).contains("cannot list"),
        "{}",
        text(&o.stderr)
    );
    assert!(files(&to).is_empty());
}

/// Design §6: an existing copy gives `<path> exists, left as it is`, exit 1.
#[test]
fn redact_existing_copy_says_exists_left_as_it_is() {
    let (_d, h) = tmp();
    let (_e, to) = tmp();
    put_fixture(&h, N1);
    std::fs::write(to.join(N1), b"already here").expect("existing");
    let o = redact(&h, &to);
    let err = text(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "{err}");
    assert!(err.contains("exists, left as it is"), "{err:?}");
    assert!(err.contains(N1), "{err:?}");
    assert_eq!(std::fs::read(to.join(N1)).expect("read"), b"already here");
}

/// Design §6: any other write error (`--to` does not exist) names the path
/// and never says "exists"; exit 1.
#[test]
fn redact_other_write_error_never_says_exists() {
    let (_d, h) = tmp();
    let (_e, t) = tmp();
    put_fixture(&h, N1);
    let to = t.join("no-such-folder");
    let o = redact(&h, &to);
    let err = text(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "{err}");
    assert!(err.contains(&s(&to)), "path not named: {err:?}");
    assert!(!err.contains("exists"), "says exists: {err:?}");
    assert!(!to.exists(), "--to was created");
}

// ------------------------------------------------------ 6. R9b inclusive bound

fn hook_args(home: &Path) -> Vec<String> {
    let mut a = strs(&["hook", "--host", "claude-code", "--home"]);
    a.push(s(home));
    a
}

/// A UserPromptSubmit payload of exactly `len` bytes: a short prompt, padded
/// with an extra unknown field (R9).
fn payload_of_len(len: usize) -> Vec<u8> {
    let make = |pad: usize| {
        json!({
            "session_id": "sess-1", "cwd": "/work/cwd",
            "hook_event_name": "UserPromptSubmit", "prompt": "short prompt",
            "zz_pad": "p".repeat(pad)
        })
        .to_string()
        .into_bytes()
    };
    let base = make(0).len();
    let b = make(len - base);
    assert_eq!(b.len(), len);
    b
}

fn spool_entries(home: &Path) -> Vec<PathBuf> {
    files(&home.join("spool"))
        .into_iter()
        .filter(|p| {
            let n = s(Path::new(p.file_name().expect("n")));
            n.ends_with(".json") && !n.starts_with('.') && p.is_file()
        })
        .collect()
}

fn marks(home: &Path) -> Vec<PathBuf> {
    files(&home.join("spool").join("lost"))
}

/// R9b + design §6: a payload of exactly 2 × `MAX_BODY` bytes is read and
/// mapped: with the daemon down the turn is spooled, no loss mark.
#[test]
fn r9b_payload_of_exactly_max_is_a_normal_turn() {
    assert_eq!(
        phrone_cli::hook::MAX_PAYLOAD,
        2 * phrone_core::spool::MAX_BODY
    );
    let (_d, h) = tmp();
    let p = payload_of_len(phrone_cli::hook::MAX_PAYLOAD);
    let o = go(Run {
        args: hook_args(&h),
        stdin: Some(&p),
        ..Run::default()
    });
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stdout.is_empty());
    assert!(
        !text(&o.stderr).contains("too-large"),
        "{}",
        text(&o.stderr)
    );
    assert!(marks(&h).is_empty(), "lost: {:?}", marks(&h));
    let e = spool_entries(&h);
    assert_eq!(e.len(), 1, "{e:?}; stderr {}", text(&o.stderr));
    let v = json_of(&e[0]);
    assert_eq!(v["text"], json!("short prompt"));
    assert_eq!(v["role"], json!("owner"));
}

/// R9b + design §6: one byte more is lost as `too-large`.
#[test]
fn r9b_payload_one_byte_over_max_is_too_large() {
    let (_d, h) = tmp();
    let p = payload_of_len(phrone_cli::hook::MAX_PAYLOAD + 1);
    let o = go(Run {
        args: hook_args(&h),
        stdin: Some(&p),
        ..Run::default()
    });
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stdout.is_empty());
    let err = text(&o.stderr);
    assert_eq!(err.lines().count(), 1, "{err:?}");
    assert!(err.contains("too-large"), "{err:?}");
    assert!(spool_entries(&h).is_empty());
    let m = marks(&h);
    assert_eq!(m.len(), 1, "{m:?}");
    assert_eq!(json_of(&m[0])["reason"], json!("too-large"));
}

// --------------------------------- 7. install refuses a file it cannot read

/// Nothing written: exit 1, no backup, no install record.
fn assert_refused_nothing_written(o: &Output, settings: &Path, home: &Path, what: &str) {
    assert_eq!(o.status.code(), Some(1), "{what}: {}", text(&o.stderr));
    assert!(!o.stderr.is_empty(), "{what}: no reason on stderr");
    assert!(backups(settings).is_empty(), "{what}: backup written");
    assert!(!home.join("hooks.json").exists(), "{what}: record written");
}

/// Design §6: a settings file with mode 0000 is refused, unchanged.
#[test]
fn install_refuses_unreadable_settings_mode_0000() {
    if nix::unistd::geteuid().is_root() {
        eprintln!("skipped: root can read a 0000 file");
        return;
    }
    let (_d, t) = tmp();
    let home = t.join("ph");
    std::fs::create_dir(&home).expect("home");
    let settings = t.join("settings.json");
    let original = b"{\"model\": \"x\"}";
    std::fs::write(&settings, original).expect("write");
    std::fs::set_permissions(&settings, std::fs::Permissions::from_mode(0o000)).expect("chmod");
    let o = install(&settings, &home);
    let m = mode(&settings);
    std::fs::set_permissions(&settings, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    assert_refused_nothing_written(&o, &settings, &home, "mode 0000");
    assert_eq!(m, 0o000, "mode changed");
    assert_eq!(
        std::fs::read(&settings).expect("read"),
        original,
        "bytes changed"
    );
}

/// Design §6: a settings file that is a FIFO is refused, never blocks, and
/// stays a FIFO.
#[test]
fn install_refuses_fifo_settings() {
    let (_d, t) = tmp();
    let home = t.join("ph");
    std::fs::create_dir(&home).expect("home");
    let settings = t.join("settings.json");
    let st = Command::new("mkfifo")
        .arg(&settings)
        .status()
        .expect("mkfifo");
    assert!(st.success(), "mkfifo failed");
    let o = install(&settings, &home);
    assert_refused_nothing_written(&o, &settings, &home, "fifo");
    let ft = std::fs::symlink_metadata(&settings)
        .expect("stat")
        .file_type();
    assert!(ft.is_fifo(), "no longer a FIFO");
}

/// Design §6: a settings file larger than 4 MiB is refused, unchanged.
#[test]
fn install_refuses_settings_over_4_mib() {
    let (_d, t) = tmp();
    let home = t.join("ph");
    std::fs::create_dir(&home).expect("home");
    let settings = t.join("settings.json");
    let n = 4 * 1024 * 1024 + 1;
    let mut bytes = vec![b' '; n];
    bytes[0] = b'{';
    bytes[n - 1] = b'}';
    std::fs::write(&settings, &bytes).expect("write");
    std::fs::set_permissions(&settings, std::fs::Permissions::from_mode(0o640)).expect("chmod");
    let o = install(&settings, &home);
    assert_refused_nothing_written(&o, &settings, &home, "over 4 MiB");
    assert_eq!(mode(&settings), 0o640, "mode changed");
    assert!(
        std::fs::read(&settings).expect("read") == bytes,
        "bytes changed"
    );
}

// ------------------------------------- 8. 4 MiB inclusive through `hooks check`

/// Install, then pad the settings file with trailing whitespace to `len`.
fn installed_and_padded(len: usize) -> (tempfile::TempDir, PathBuf) {
    let (d, t) = tmp();
    let settings = t.join("settings.json");
    let o = install(&settings, &t);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let mut bytes = std::fs::read(&settings).expect("read");
    assert!(bytes.len() < len);
    bytes.resize(len, b' ');
    std::fs::write(&settings, &bytes).expect("pad");
    assert_eq!(
        std::fs::metadata(&settings).expect("stat").len() as usize,
        len
    );
    (d, t)
}

fn check(home: &Path) -> Output {
    let mut args = strs(&["hooks", "check", "--home"]);
    args.push(s(home));
    go(Run {
        args,
        ..Run::default()
    })
}

/// Design §6: a valid settings file of exactly 4 MiB holding our hooks is
/// `ok`; exit 0.
#[test]
fn check_settings_of_exactly_4_mib_is_ok() {
    let (_d, t) = installed_and_padded(4 * 1024 * 1024);
    let o = check(&t);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{out} {}", text(&o.stderr));
    for ev in EVENTS {
        assert!(has_state(&state_line(&out, ev), "ok"), "{ev}: {out:?}");
    }
}

/// Design §6: one byte more is `unreadable`; exit 1.
#[test]
fn check_settings_one_byte_over_4_mib_is_unreadable() {
    let (_d, t) = installed_and_padded(4 * 1024 * 1024 + 1);
    let o = check(&t);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{out}");
    for ev in EVENTS {
        assert!(
            has_state(&state_line(&out, ev), "unreadable"),
            "{ev}: {out:?}"
        );
    }
}

// ------------------------------------------- 10. install's refusal names its reason

/// R13 + design §6: each wrong type is refused with its reason on stderr;
/// exit 1, nothing written.
#[test]
fn install_refusal_names_its_reason() {
    for (bad, reason) in [
        (&b"{\"hooks\": []}"[..], "\"hooks\" is not an object"),
        (b"[]", "not a JSON object"),
        (b"{\"hooks\":{\"Stop\":{}}}", "\"hooks.Stop\" is not a list"),
    ] {
        let (_d, t) = tmp();
        let home = t.join("ph");
        std::fs::create_dir(&home).expect("home");
        let settings = t.join("settings.json");
        std::fs::write(&settings, bad).expect("write");
        let o = install(&settings, &home);
        let what = text(bad);
        assert_refused_nothing_written(&o, &settings, &home, &what);
        let err = text(&o.stderr);
        assert!(
            err.contains(reason),
            "{what}: {err:?} does not name {reason:?}"
        );
        assert_eq!(
            std::fs::read(&settings).expect("read"),
            bad,
            "{what}: changed"
        );
    }
}

// ------------------------------- 11. R13 last point with a quoted older program

/// R13 last point: a group whose command is `'/old path/phrone' hook --host
/// claude-code` (a quoted older program) is left in place and reported on
/// stdout as `changed`, on the line saying every turn is captured twice.
#[test]
fn install_reports_quoted_older_command_as_changed() {
    const OLD: &str = "'/old path/phrone' hook --host claude-code";
    let (_d, t) = tmp();
    let home = t.join("ph");
    std::fs::create_dir(&home).expect("home");
    let settings = t.join("settings.json");
    let group = json!({"hooks": [{"type": "command", "command": OLD, "timeout": 10}]});
    let before = json!({"hooks": {"UserPromptSubmit": [group.clone()], "Stop": [group]}});
    std::fs::write(&settings, serde_json::to_vec(&before).expect("ser")).expect("write");
    let o = install(&settings, &home);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let out = text(&o.stdout);
    let lines: Vec<&str> = out.lines().filter(|l| l.contains(OLD)).collect();
    assert!(
        !lines.is_empty(),
        "the older command is not reported: {out:?}"
    );
    for l in &lines {
        assert!(l.contains("changed"), "not reported as changed: {l:?}");
    }
    assert!(
        lines.iter().any(|l| l.contains("twice")),
        "no line says every turn is captured twice: {out:?}"
    );
    let v = json_of(&settings);
    for ev in EVENTS {
        let cs = commands(&v, ev);
        assert!(
            cs.iter().any(|c| c == OLD),
            "{ev}: the older group was removed"
        );
        assert!(
            cs.iter()
                .any(|c| c != OLD && c.contains(" hook --host claude-code")),
            "{ev}: our group was not added: {cs:?}"
        );
    }
}
