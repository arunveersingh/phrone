//! specs/D3 design §1, §7 (`cli/tests/hooks.rs`): `phrone hooks install`
//! and `phrone hooks check` through the binary. Every run has HOME set to a
//! temp folder and an explicit temp settings file or HOME-relative default:
//! the real `~/.claude` is never touched.
//! Requirements covered: R13 (install into missing / empty / existing
//! settings, default path under `$HOME`, the command string and its quoting
//! and refusal, backup and mode kept, temporary file then rename, twice
//! changes nothing, refusals of wrong types, the install record, stale groups
//! reported as `changed`) and R14 (check: ok / missing / changed /
//! unreadable, one line per record and event, exit codes, no records).
//! Decisions 051 §5 (T3), 058 §4.
//!
//! Written by the test author from the spec only.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_phrone");

/// A temp folder, canonical (macOS temp paths go through a symlink), so
/// paths the binary makes absolute compare equal.
fn tmp() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::Builder::new()
        .prefix("phd3i-")
        .tempdir()
        .expect("temp dir");
    let p = d.path().canonicalize().expect("canonical");
    (d, p)
}

struct Run<'a> {
    exe: &'a Path,
    args: Vec<String>,
    home_env: Option<&'a Path>,
    cwd: Option<&'a Path>,
}

fn go(r: Run) -> Output {
    let (_scratch, sp) = tmp();
    let mut c = Command::new(r.exe);
    c.args(&r.args)
        .env_remove("PHRONE_HOME")
        .env_remove("CLAUDE_PROJECT_DIR")
        .env("HOME", r.home_env.unwrap_or(&sp))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(d) = r.cwd {
        c.current_dir(d);
    }
    c.output().expect("run phrone")
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn install_args(settings: Option<&Path>, home: &Path, record: bool) -> Vec<String> {
    let mut a: Vec<String> = vec![
        "hooks".into(),
        "install".into(),
        "--host".into(),
        "claude-code".into(),
    ];
    if let Some(st) = settings {
        a.push("--settings".into());
        a.push(s(st));
    }
    a.push("--home".into());
    a.push(s(home));
    if record {
        a.push("--record-fixtures".into());
    }
    a
}

fn install(settings: &Path, home: &Path) -> Output {
    go(Run {
        exe: Path::new(EXE),
        args: install_args(Some(settings), home, false),
        home_env: None,
        cwd: None,
    })
}

fn check_with(exe: &Path, home: &Path) -> Output {
    go(Run {
        exe,
        args: vec!["hooks".into(), "check".into(), "--home".into(), s(home)],
        home_env: None,
        cwd: None,
    })
}

fn check(home: &Path) -> Output {
    check_with(Path::new(EXE), home)
}

fn json_of(p: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(p).expect("read")).expect("json")
}

fn mode(p: &Path) -> u32 {
    std::fs::symlink_metadata(p)
        .expect("stat")
        .permissions()
        .mode()
        & 0o777
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn backups(settings: &Path) -> Vec<PathBuf> {
    let name = settings
        .file_name()
        .expect("n")
        .to_string_lossy()
        .into_owned();
    let prefix = format!("{name}.phrone-backup-");
    let mut v: Vec<PathBuf> = std::fs::read_dir(settings.parent().expect("parent"))
        .expect("ls")
        .map(|e| e.expect("e").path())
        .filter(|p| {
            p.file_name()
                .expect("n")
                .to_string_lossy()
                .starts_with(&prefix)
        })
        .collect();
    v.sort();
    v
}

/// The program of a command: first word, `'...'` unquoted.
fn program_of(cmd: &str) -> (PathBuf, String) {
    if let Some(rest) = cmd.strip_prefix('\'') {
        let end = rest.find('\'').expect("closing quote");
        (PathBuf::from(&rest[..end]), rest[end + 1..].to_string())
    } else {
        let end = cmd.find(' ').unwrap_or(cmd.len());
        (PathBuf::from(&cmd[..end]), cmd[end..].to_string())
    }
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

/// The single phrone group each event got; checks its shape (R13).
fn our_command(settings: &Value, event: &str) -> String {
    let groups = settings["hooks"][event].as_array().expect("list");
    let ours: Vec<&Value> = groups
        .iter()
        .filter(|g| {
            g["hooks"].as_array().is_some_and(|hs| {
                hs.iter().any(|h| {
                    h["command"]
                        .as_str()
                        .is_some_and(|c| c.contains(" hook --host claude-code"))
                })
            })
        })
        .collect();
    assert!(!ours.is_empty(), "no phrone group in {event}: {settings}");
    let g = ours.last().expect("one");
    let hs = g["hooks"].as_array().expect("hooks");
    assert_eq!(hs.len(), 1, "{g}");
    assert_eq!(hs[0]["type"], json!("command"));
    assert_eq!(hs[0]["timeout"], json!(10));
    hs[0]["command"].as_str().expect("command").to_string()
}

fn exe_canonical() -> PathBuf {
    Path::new(EXE).canonicalize().expect("exe")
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

/// R14: the state printed for `event` (one line per record and event).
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

// ---------------------------------------------------------------- R13 install

/// R13: a missing settings file is created 0600 (its folder 0700), holding
/// one group per event with the command `<phrone> hook --host claude-code
/// --home <home>`, `"type": "command"`, `"timeout": 10`; no backup; the
/// install record is written to `<home>/hooks.json` (0600).
#[test]
fn r13_install_into_missing_settings() {
    let (_d, t) = tmp();
    let home = t.join("home");
    std::fs::create_dir(&home).expect("home");
    let settings = t.join("newdir").join("settings.json");
    let o = install(&settings, &home);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert_eq!(mode(&settings), 0o600);
    assert_eq!(mode(settings.parent().expect("p")), 0o700);
    let v = json_of(&settings);
    let c = our_command(&v, "UserPromptSubmit");
    assert_eq!(our_command(&v, "Stop"), c);
    let (prog, rest) = program_of(&c);
    assert_eq!(
        prog.canonicalize().expect("program exists"),
        exe_canonical()
    );
    assert!(prog.is_absolute(), "{c}");
    assert_eq!(
        rest,
        format!(" hook --host claude-code --home {}", s(&home))
    );
    assert!(backups(&settings).is_empty(), "a backup of a missing file");

    let rec = home.join("hooks.json");
    assert_eq!(mode(&rec), 0o600);
    let r = json_of(&rec);
    assert_eq!(r["v"], json!(1));
    assert_eq!(
        r["records"],
        json!([{"host": "claude-code", "settings": s(&settings), "command": c}])
    );
}

/// R13: without `--settings`, `$HOME/.claude/settings.json`.
#[test]
fn r13_default_settings_path_is_under_home() {
    let (_d, t) = tmp();
    let fake_home = t.join("user");
    std::fs::create_dir(&fake_home).expect("user");
    let home = t.join("ph");
    std::fs::create_dir(&home).expect("ph");
    let o = go(Run {
        exe: Path::new(EXE),
        args: install_args(None, &home, false),
        home_env: Some(&fake_home),
        cwd: None,
    });
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let settings = fake_home.join(".claude").join("settings.json");
    assert!(settings.is_file());
    assert_eq!(mode(&fake_home.join(".claude")), 0o700);
    assert_eq!(
        json_of(&home.join("hooks.json"))["records"][0]["settings"],
        json!(s(&settings))
    );
}

/// R13: `--record-fixtures` ends the command.
#[test]
fn r13_record_fixtures_flag_in_the_command() {
    let (_d, t) = tmp();
    let settings = t.join("settings.json");
    let o = go(Run {
        exe: Path::new(EXE),
        args: install_args(Some(&settings), &t, true),
        home_env: None,
        cwd: None,
    });
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let c = our_command(&json_of(&settings), "Stop");
    assert!(
        c.ends_with(&format!(
            " hook --host claude-code --home {} --record-fixtures",
            s(&t)
        )),
        "{c}"
    );
}

/// R13: an existing file: other keys and entries kept, our groups added,
/// a byte-exact backup `<settings>.phrone-backup-<20 digits>` with the same
/// mode, the file's mode kept, no temporary file left.
#[test]
fn r13_install_into_existing_settings_backup_and_mode() {
    let (_d, t) = tmp();
    let settings = t.join("settings.json");
    let other =
        json!({"matcher": "", "hooks": [{"type": "command", "command": "/usr/bin/say done"}]});
    let original = format!(
        "{{\n    \"model\": \"opus\",\n  \"permissions\": {{\"allow\": [\"Bash(ls)\"]}},\n  \"hooks\": {{\"Stop\": [{other}], \"PreToolUse\": []}}\n}}\n"
    );
    std::fs::write(&settings, &original).expect("write");
    std::fs::set_permissions(&settings, std::fs::Permissions::from_mode(0o640)).expect("chmod");
    let o = install(&settings, &t);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert_eq!(mode(&settings), 0o640, "mode kept");
    let v = json_of(&settings);
    assert_eq!(v["model"], json!("opus"));
    assert_eq!(v["permissions"], json!({"allow": ["Bash(ls)"]}));
    assert_eq!(v["hooks"]["PreToolUse"], json!([]));
    let stop = v["hooks"]["Stop"].as_array().expect("Stop");
    assert!(
        stop.contains(&other),
        "the owner's group was kept: {stop:?}"
    );
    assert_eq!(stop.len(), 2);
    our_command(&v, "Stop");
    our_command(&v, "UserPromptSubmit");

    let b = backups(&settings);
    assert_eq!(b.len(), 1, "{b:?}");
    let suffix = b[0]
        .file_name()
        .expect("n")
        .to_string_lossy()
        .rsplit('-')
        .next()
        .expect("suffix")
        .to_string();
    assert_eq!(suffix.len(), 20, "{b:?}");
    assert!(suffix.chars().all(|c| c.is_ascii_digit()), "{b:?}");
    assert_eq!(std::fs::read_to_string(&b[0]).expect("backup"), original);
    assert_eq!(mode(&b[0]), 0o640, "backup keeps the mode");
    // Only the settings file, its backup and hooks.json remain in the folder.
    let mut names: Vec<String> = std::fs::read_dir(&t)
        .expect("ls")
        .map(|e| e.expect("e").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names.len(), 3, "a temporary file was left: {names:?}");
}

/// R13: `{}` gets both groups.
#[test]
fn r13_install_into_empty_object() {
    let (_d, t) = tmp();
    let settings = t.join("settings.json");
    std::fs::write(&settings, b"{}").expect("write");
    std::fs::set_permissions(&settings, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    let o = install(&settings, &t);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let v = json_of(&settings);
    assert_eq!(v["hooks"]["Stop"].as_array().expect("Stop").len(), 1);
    assert_eq!(
        v["hooks"]["UserPromptSubmit"]
            .as_array()
            .expect("UPS")
            .len(),
        1
    );
    assert_eq!(backups(&settings).len(), 1);
}

/// R13: running it twice changes nothing: same bytes, no new backup, and it
/// says so (exit 0, output not empty).
#[test]
fn r13_install_twice_changes_nothing() {
    let (_d, t) = tmp();
    let settings = t.join("settings.json");
    std::fs::write(&settings, b"{\"model\": \"x\"}").expect("write");
    assert_eq!(install(&settings, &t).status.code(), Some(0));
    let bytes = std::fs::read(&settings).expect("read");
    let rec = std::fs::read(t.join("hooks.json")).expect("record");
    let nb = backups(&settings).len();
    let o = install(&settings, &t);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert!(
        !o.stdout.is_empty() || !o.stderr.is_empty(),
        "it should say nothing changed"
    );
    assert_eq!(std::fs::read(&settings).expect("read"), bytes, "rewritten");
    assert_eq!(backups(&settings).len(), nb, "a second backup");
    assert_eq!(std::fs::read(t.join("hooks.json")).expect("record"), rec);
}

/// R13: a settings file that is not a JSON object, or whose `hooks` or
/// `hooks.<Event>` has the wrong type, is refused: exit 1, a reason on
/// stderr, nothing written (no backup, no record).
#[test]
fn r13_refuses_wrong_types() {
    for bad in [
        &b"not json"[..],
        b"[]",
        b"\"x\"",
        b"{\"hooks\": []}",
        b"{\"hooks\": \"x\"}",
        b"{\"hooks\": {\"Stop\": {}}}",
        b"{\"hooks\": {\"UserPromptSubmit\": \"cmd\"}}",
    ] {
        let (_d, t) = tmp();
        let settings = t.join("settings.json");
        std::fs::write(&settings, bad).expect("write");
        let o = install(&settings, &t);
        let what = text(bad);
        assert_eq!(o.status.code(), Some(1), "{what}");
        assert!(!o.stderr.is_empty(), "{what}: no reason");
        assert_eq!(
            std::fs::read(&settings).expect("read"),
            bad,
            "{what}: changed"
        );
        assert!(backups(&settings).is_empty(), "{what}: backup written");
        assert!(!t.join("hooks.json").exists(), "{what}: record written");
    }
}

/// Copy the test binary to `dir/phrone` (making `dir`), keeping it executable.
fn copy_exe(dir: &Path) -> PathBuf {
    std::fs::create_dir_all(dir).expect("mkdir");
    let p = dir.join("phrone");
    std::fs::copy(EXE, &p).expect("copy phrone");
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    p
}

/// R13: a phrone path with a space is quoted with `'`.
#[test]
fn r13_path_with_space_is_quoted() {
    let (_d, t) = tmp();
    let exe = copy_exe(&t.join("My Apps"));
    let settings = t.join("settings.json");
    let o = go(Run {
        exe: &exe,
        args: install_args(Some(&settings), &t, false),
        home_env: None,
        cwd: None,
    });
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let c = our_command(&json_of(&settings), "Stop");
    assert!(
        c.starts_with(&format!("'{}' hook --host claude-code", s(&exe))),
        "{c}"
    );
}

/// R13: a phrone path holding `'` is refused: exit 1, nothing written.
#[test]
fn r13_path_with_quote_is_refused() {
    let (_d, t) = tmp();
    let exe = copy_exe(&t.join("it's"));
    let settings = t.join("settings.json");
    let o = go(Run {
        exe: &exe,
        args: install_args(Some(&settings), &t, false),
        home_env: None,
        cwd: None,
    });
    assert_eq!(o.status.code(), Some(1));
    assert!(!settings.exists(), "settings written");
    assert!(!t.join("hooks.json").exists(), "record written");
}

/// R13: the record holds the settings path as an absolute path; a second
/// install for the same host and settings replaces the record; the older
/// group is kept and reported as `changed`.
#[test]
fn r13_record_absolute_replaced_and_stale_group_reported() {
    let (_d, t) = tmp();
    let home = t.join("ph");
    std::fs::create_dir(&home).expect("ph");
    let o = go(Run {
        exe: Path::new(EXE),
        args: install_args(Some(Path::new("rel-settings.json")), &home, false),
        home_env: None,
        cwd: Some(&t),
    });
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let settings = t.join("rel-settings.json");
    let r = json_of(&home.join("hooks.json"));
    assert_eq!(r["records"][0]["settings"], json!(s(&settings)));
    let first = r["records"][0]["command"].as_str().expect("c").to_string();

    // Again with another command (with --record-fixtures).
    let o = go(Run {
        exe: Path::new(EXE),
        args: install_args(Some(&settings), &home, true),
        home_env: None,
        cwd: None,
    });
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let r = json_of(&home.join("hooks.json"));
    let recs = r["records"].as_array().expect("records");
    assert_eq!(recs.len(), 1, "replaced, not added: {r}");
    let second = recs[0]["command"].as_str().expect("c").to_string();
    assert!(second.ends_with(" --record-fixtures"), "{second}");
    let v = json_of(&settings);
    for ev in ["UserPromptSubmit", "Stop"] {
        let cs = commands(&v, ev);
        assert!(cs.contains(&first), "{ev}: the older group was removed");
        assert!(cs.contains(&second), "{ev}: the new group is missing");
    }
    let out = text(&o.stdout);
    assert!(out.contains("changed"), "stale group not reported: {out:?}");
}

/// Design §6: a damaged `hooks.json` makes install refuse (exit 1) and the
/// file is left as it is (never silently drops other records).
#[test]
fn r13_damaged_hooks_json_is_refused() {
    let (_d, t) = tmp();
    std::fs::write(t.join("hooks.json"), b"{damaged").expect("write");
    let o = install(&t.join("settings.json"), &t);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        std::fs::read(t.join("hooks.json")).expect("read"),
        b"{damaged"
    );
}

// ---------------------------------------------------------------- R14 check

/// R14: no install record: it says so and exits 0.
#[test]
fn r14_check_without_records() {
    let (_d, t) = tmp();
    let o = check(&t);
    assert_eq!(o.status.code(), Some(0));
    // R14 prints its lines on stdout; "it says so" read as stdout too.
    assert!(!o.stdout.is_empty(), "it should say there are none");
    assert!(!text(&o.stderr).contains("usage"), "{}", text(&o.stderr));
}

/// R14: after install, both events `ok`, one line each, exit 0.
#[test]
fn r14_check_ok() {
    let (_d, t) = tmp();
    let settings = t.join("settings.json");
    assert_eq!(install(&settings, &t).status.code(), Some(0));
    let o = check(&t);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{out} {}", text(&o.stderr));
    assert_eq!(
        out.lines().filter(|l| !l.trim().is_empty()).count(),
        2,
        "{out:?}"
    );
    for ev in ["UserPromptSubmit", "Stop"] {
        assert!(has_state(&state_line(&out, ev), "ok"), "{ev}: {out:?}");
    }
}

/// R14: a removed hook is `missing`; exit 1.
#[test]
fn r14_check_missing() {
    let (_d, t) = tmp();
    let settings = t.join("settings.json");
    assert_eq!(install(&settings, &t).status.code(), Some(0));
    let mut v = json_of(&settings);
    v["hooks"]["Stop"] = json!([]);
    std::fs::write(&settings, v.to_string()).expect("write");
    let o = check(&t);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{out}");
    assert!(has_state(&state_line(&out, "Stop"), "missing"), "{out:?}");
    assert!(
        has_state(&state_line(&out, "UserPromptSubmit"), "ok"),
        "{out:?}"
    );
}

/// R14: the command's program replaced (its SHA-256 no longer the running
/// phrone's) is `changed`; removed is `changed`; exit 1.
#[test]
fn r14_check_changed() {
    let (_d, t) = tmp();
    let exe = copy_exe(&t.join("bin"));
    let settings = t.join("settings.json");
    let o = go(Run {
        exe: &exe,
        args: install_args(Some(&settings), &t, false),
        home_env: None,
        cwd: None,
    });
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    // Same bytes as the running phrone: ok.
    let o = check(&t);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stdout));
    // Replaced.
    let mut bytes = std::fs::read(&exe).expect("read");
    bytes.extend_from_slice(b"tampered");
    std::fs::write(&exe, bytes).expect("tamper");
    let o = check(&t);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{out}");
    for ev in ["UserPromptSubmit", "Stop"] {
        assert!(has_state(&state_line(&out, ev), "changed"), "{ev}: {out:?}");
    }
    // Removed.
    std::fs::remove_file(&exe).expect("rm");
    let o = check(&t);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{out}");
    for ev in ["UserPromptSubmit", "Stop"] {
        assert!(has_state(&state_line(&out, ev), "changed"), "{ev}: {out:?}");
    }
}

/// R14: settings not valid (R13's types) is `unreadable`; exit 1.
#[test]
fn r14_check_unreadable() {
    for bad in [&b"{oops"[..], b"{\"hooks\": []}"] {
        let (_d, t) = tmp();
        let settings = t.join("settings.json");
        assert_eq!(install(&settings, &t).status.code(), Some(0));
        std::fs::write(&settings, bad).expect("write");
        let o = check(&t);
        let out = text(&o.stdout);
        assert_eq!(o.status.code(), Some(1), "{out}");
        for ev in ["UserPromptSubmit", "Stop"] {
            assert!(
                has_state(&state_line(&out, ev), "unreadable"),
                "{ev}: {out:?}"
            );
        }
    }
}

/// R13: a `--home` path with a space is quoted with `'` in the command.
#[test]
fn r13_home_with_space_is_quoted() {
    let (_d, t) = tmp();
    let home = t.join("My Home");
    std::fs::create_dir(&home).expect("home");
    let settings = t.join("settings.json");
    let o = install(&settings, &home);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let c = our_command(&json_of(&settings), "Stop");
    assert!(
        c.ends_with(&format!(" hook --host claude-code --home '{}'", s(&home))),
        "{c}"
    );
}

/// R13: a `--home` path holding `'` is refused: exit 1, settings untouched,
/// no backup, no record.
#[test]
fn r13_home_with_quote_is_refused() {
    let (_d, t) = tmp();
    let home = t.join("it's");
    std::fs::create_dir(&home).expect("home");
    let settings = t.join("settings.json");
    std::fs::write(&settings, b"{\"model\": \"x\"}").expect("write");
    let o = install(&settings, &home);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o.stdout));
    assert_eq!(
        std::fs::read(&settings).expect("read"),
        b"{\"model\": \"x\"}",
        "settings changed"
    );
    assert!(backups(&settings).is_empty(), "backup written");
    assert!(!home.join("hooks.json").exists(), "record written");
}

/// R13: our group whose timeout the owner changed counts as there: install
/// writes nothing (same bytes, no new backup) and says so.
#[test]
fn r13_changed_timeout_counts_as_there() {
    let (_d, t) = tmp();
    let settings = t.join("settings.json");
    assert_eq!(install(&settings, &t).status.code(), Some(0));
    let mut v = json_of(&settings);
    for ev in ["UserPromptSubmit", "Stop"] {
        for g in v["hooks"][ev].as_array_mut().expect("list") {
            for h in g["hooks"].as_array_mut().expect("hooks") {
                h["timeout"] = json!(30);
            }
        }
    }
    std::fs::write(&settings, serde_json::to_vec_pretty(&v).expect("ser")).expect("write");
    let bytes = std::fs::read(&settings).expect("read");
    let nb = backups(&settings).len();
    let o = install(&settings, &t);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert!(
        !o.stdout.is_empty() || !o.stderr.is_empty(),
        "it should say the hooks are there"
    );
    assert_eq!(std::fs::read(&settings).expect("read"), bytes, "rewritten");
    assert_eq!(backups(&settings).len(), nb, "a new backup");
}
