//! specs/D3 design §1.2, §7 (`core/tests/hookcfg.rs`): `phrone_core::hookcfg`.
//! Requirements covered: R13 (the command string, its quoting and refusal;
//! `ensure` adds every group, is idempotent, keeps every other value, refuses
//! wrong types; `stale`; install records replaced by host + settings), R14
//! (`present`, `program`, `check_all` states ok / missing / changed /
//! unreadable), R15 (a damaged `hooks.json` gives one `unreadable` entry with
//! host `*`; no expected shim gives `changed`). Decisions 051 §5 (T3), 058 §4.
//!
//! Written by the test author from the spec only.

mod common;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use phrone_core::hookcfg::{self, EVENTS_CLAUDE_CODE, EntryState, InstallRecord, Refusal};
use serde_json::{Value, json};

const EV: &[&str] = &EVENTS_CLAUDE_CODE;

fn group(cmd: &str) -> Value {
    json!({"hooks": [{"type": "command", "command": cmd, "timeout": 10}]})
}

fn tmp() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("phd3h-")
        .tempdir()
        .expect("temp dir")
}

// ---------------------------------------------------------------- command

/// R13: the events of the Claude Code mapping.
#[test]
fn r13_claude_code_events() {
    assert_eq!(EVENTS_CLAUDE_CODE, ["UserPromptSubmit", "Stop"]);
}

/// R13: `<phrone> hook --host <h>`, then ` --home <home>` when given, then
/// ` --record-fixtures` when asked.
#[test]
fn r13_command_plain_path() {
    let p = Path::new("/usr/local/bin/phrone");
    assert_eq!(
        hookcfg::command(p, "claude-code", None, false).expect("ok"),
        "/usr/local/bin/phrone hook --host claude-code"
    );
    assert_eq!(
        hookcfg::command(p, "claude-code", Some(Path::new("/Users/o/.phrone")), false).expect("ok"),
        "/usr/local/bin/phrone hook --host claude-code --home /Users/o/.phrone"
    );
    assert_eq!(
        hookcfg::command(p, "claude-code", None, true).expect("ok"),
        "/usr/local/bin/phrone hook --host claude-code --record-fixtures"
    );
    assert_eq!(
        hookcfg::command(p, "claude-code", Some(Path::new("/h")), true).expect("ok"),
        "/usr/local/bin/phrone hook --host claude-code --home /h --record-fixtures"
    );
    // Letters, digits, `/`, `.`, `_`, `-` need no quotes.
    let p = Path::new("/opt/Phrone_2.0-beta/bin/phrone");
    assert_eq!(
        hookcfg::command(p, "claude-code", None, false).expect("ok"),
        "/opt/Phrone_2.0-beta/bin/phrone hook --host claude-code"
    );
}

/// R13: a path with any other character is quoted with `'`.
#[test]
fn r13_command_quotes_other_characters() {
    for (path, quoted) in [
        (
            "/Applications/My App/phrone",
            "'/Applications/My App/phrone'",
        ),
        ("/opt/a$b/phrone", "'/opt/a$b/phrone'"),
        ("/opt/a\"b/phrone", "'/opt/a\"b/phrone'"),
        ("/opt/caf\u{e9}/phrone", "'/opt/caf\u{e9}/phrone'"),
        ("/opt/a;b/phrone", "'/opt/a;b/phrone'"),
        ("/opt/a~b/phrone", "'/opt/a~b/phrone'"),
    ] {
        let c = hookcfg::command(Path::new(path), "claude-code", None, false)
            .unwrap_or_else(|e| panic!("{path:?}: {e}"));
        assert_eq!(c, format!("{quoted} hook --host claude-code"), "{path:?}");
    }
}

/// R13: a path holding `'` or a control character is refused.
#[test]
fn r13_command_refuses_quote_and_control_characters() {
    for path in [
        "/opt/it's/phrone",
        "/opt/a\nb/phrone",
        "/opt/a\tb/phrone",
        "/opt/a\rb/phrone",
        "/opt/a\u{7f}b/phrone",
        "/opt/a\u{1b}b/phrone",
    ] {
        assert!(
            hookcfg::command(Path::new(path), "claude-code", None, false).is_err(),
            "{path:?} accepted"
        );
    }
}

/// R13: the `--home` path is quoted and refused by the same rule.
#[test]
fn r13_command_quotes_and_refuses_the_home_path() {
    let p = Path::new("/usr/local/bin/phrone");
    assert_eq!(
        hookcfg::command(
            p,
            "claude-code",
            Some(Path::new("/Users/o/My Home/.phrone")),
            false
        )
        .expect("ok"),
        "/usr/local/bin/phrone hook --host claude-code --home '/Users/o/My Home/.phrone'"
    );
    for home in ["/Users/o/it's/.phrone", "/Users/o/a\nb"] {
        assert!(
            hookcfg::command(p, "claude-code", Some(Path::new(home)), false).is_err(),
            "{home:?} accepted"
        );
    }
}

/// Design §1.2: `program` is the first word, a `'...'` word unquoted.
#[test]
fn r14_program_of_a_command() {
    assert_eq!(
        hookcfg::program("/usr/local/bin/phrone hook --host claude-code"),
        Some(PathBuf::from("/usr/local/bin/phrone"))
    );
    assert_eq!(
        hookcfg::program("'/Applications/My App/phrone' hook --host claude-code"),
        Some(PathBuf::from("/Applications/My App/phrone"))
    );
    assert_eq!(
        hookcfg::program("/bin/phrone"),
        Some(PathBuf::from("/bin/phrone"))
    );
    assert_eq!(hookcfg::program(""), None);
    // `program` inverts `command`.
    for p in ["/a/b/phrone", "/a b/c$d/phrone"] {
        let c = hookcfg::command(Path::new(p), "claude-code", Some(Path::new("/h")), true)
            .expect("command");
        assert_eq!(hookcfg::program(&c), Some(PathBuf::from(p)), "{c}");
    }
}

// ---------------------------------------------------------------- ensure

const C: &str = "/usr/local/bin/phrone hook --host claude-code";

/// R13: into empty settings, one group per event.
#[test]
fn r13_ensure_adds_every_group() {
    let (v, changed) = hookcfg::ensure(json!({}), C, EV).unwrap_or_else(|_| panic!("refused"));
    assert!(changed);
    assert_eq!(
        v,
        json!({"hooks": {"UserPromptSubmit": [group(C)], "Stop": [group(C)]}})
    );
}

/// R13: running it twice changes nothing.
#[test]
fn r13_ensure_is_idempotent() {
    let (v1, _) = hookcfg::ensure(json!({}), C, EV).unwrap_or_else(|_| panic!("refused"));
    let (v2, changed) = hookcfg::ensure(v1.clone(), C, EV).unwrap_or_else(|_| panic!("refused"));
    assert!(!changed, "second run reported a change");
    assert_eq!(v2, v1);
}

/// R13: every other key and entry keeps its value; our group is added
/// beside the owner's groups.
#[test]
fn r13_ensure_keeps_other_values() {
    let other =
        json!({"matcher": "", "hooks": [{"type": "command", "command": "/usr/bin/say hi"}]});
    let settings = json!({
        "model": "opus",
        "permissions": {"allow": ["Bash(ls)"], "deny": []},
        "env": {"A": "1"},
        "hooks": {
            "PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "/x"}]}],
            "Stop": [other.clone()]
        }
    });
    let (v, changed) =
        hookcfg::ensure(settings.clone(), C, EV).unwrap_or_else(|_| panic!("refused"));
    assert!(changed);
    for k in ["model", "permissions", "env"] {
        assert_eq!(v[k], settings[k], "{k}");
    }
    assert_eq!(v["hooks"]["PreToolUse"], settings["hooks"]["PreToolUse"]);
    let stop = v["hooks"]["Stop"].as_array().expect("Stop array");
    assert_eq!(stop.len(), 2, "{stop:?}");
    assert!(stop.contains(&other), "the owner's Stop group was kept");
    assert!(stop.contains(&group(C)));
    assert_eq!(v["hooks"]["UserPromptSubmit"], json!([group(C)]));
}

/// R13: only the missing event is added when the other is there.
#[test]
fn r13_ensure_adds_only_what_is_missing() {
    let s = json!({"hooks": {"Stop": [group(C)]}});
    let (v, changed) = hookcfg::ensure(s, C, EV).unwrap_or_else(|_| panic!("refused"));
    assert!(changed);
    assert_eq!(v["hooks"]["Stop"], json!([group(C)]), "Stop not duplicated");
    assert_eq!(v["hooks"]["UserPromptSubmit"], json!([group(C)]));
}

/// R13: a settings value that is not an object, or whose `hooks` or
/// `hooks.<Event>` has the wrong type, is refused.
#[test]
fn r13_ensure_refuses_wrong_types() {
    for s in [json!([]), json!("x"), json!(null), json!(1)] {
        assert!(
            matches!(hookcfg::ensure(s.clone(), C, EV), Err(Refusal::NotObject)),
            "{s}"
        );
    }
    for h in [json!([]), json!("x"), json!(null), json!(true)] {
        let s = json!({"hooks": h});
        assert!(
            matches!(
                hookcfg::ensure(s.clone(), C, EV),
                Err(Refusal::HooksNotObject)
            ),
            "{s}"
        );
    }
    for e in [json!({}), json!("x"), json!(null), json!(3)] {
        let s = json!({"hooks": {"Stop": e}});
        assert!(
            matches!(hookcfg::ensure(s.clone(), C, EV), Err(Refusal::EventNotArray(ref n)) if n == "Stop"),
            "{s}"
        );
    }
}

// ---------------------------------------------------------------- present

/// Design §1.2: per event, whether a hook with exactly the command is there;
/// a matcher on the group is ignored; `type` must be `command`.
#[test]
fn r14_present_exact_command_per_event() {
    let s = json!({"hooks": {
        "UserPromptSubmit": [{"matcher": "anything", "hooks": [
            {"type": "command", "command": "/other"},
            {"type": "command", "command": C}
        ]}],
        "Stop": [{"hooks": [{"type": "command", "command": format!("{C} ")}]}]
    }});
    let got = hookcfg::present(&s, C, EV).unwrap_or_else(|_| panic!("refused"));
    assert_eq!(
        got,
        vec![
            ("UserPromptSubmit".to_string(), true),
            ("Stop".to_string(), false)
        ]
    );
    // A hook of another type with the same string does not count.
    let s = json!({"hooks": {"Stop": [{"hooks": [{"type": "prompt", "command": C}]}]}});
    let got = hookcfg::present(&s, C, &["Stop"]).unwrap_or_else(|_| panic!("refused"));
    assert_eq!(got, vec![("Stop".to_string(), false)]);
    // No `hooks` at all: every event false, not a refusal.
    let got = hookcfg::present(&json!({}), C, EV).unwrap_or_else(|_| panic!("refused"));
    assert_eq!(
        got,
        vec![
            ("UserPromptSubmit".to_string(), false),
            ("Stop".to_string(), false)
        ]
    );
    // Wrong types are refused as in `ensure`.
    assert!(matches!(
        hookcfg::present(&json!([]), C, EV),
        Err(Refusal::NotObject)
    ));
    assert!(matches!(
        hookcfg::present(&json!({"hooks": []}), C, EV),
        Err(Refusal::HooksNotObject)
    ));
    assert!(matches!(
        hookcfg::present(&json!({"hooks": {"Stop": {}}}), C, EV),
        Err(Refusal::EventNotArray(_))
    ));
}

// ---------------------------------------------------------------- stale

/// R13 last point: other phrone groups for the same host with a different
/// command are reported; other hosts and other programs are not.
#[test]
fn r13_stale_reports_older_phrone_groups_for_the_host() {
    let old = "/old/place/phrone hook --host claude-code";
    let s = json!({"hooks": {
        "UserPromptSubmit": [group(C), group(old)],
        "Stop": [group(C), group(old), group("/old/place/phrone hook --host kiro"), group("/usr/bin/say done")]
    }});
    // Design §1.2: the stale commands, once each.
    assert_eq!(
        hookcfg::stale(&s, C, "claude-code", EV),
        vec![old.to_string()]
    );
    // Only the current command: nothing stale.
    let (fresh, _) = hookcfg::ensure(json!({}), C, EV).unwrap_or_else(|_| panic!("refused"));
    assert!(hookcfg::stale(&fresh, C, "claude-code", EV).is_empty());
}

// ---------------------------------------------------------------- records

fn rec(host: &str, settings: &str, command: &str) -> InstallRecord {
    InstallRecord {
        host: host.into(),
        settings: PathBuf::from(settings),
        command: command.into(),
    }
}

fn summary(rs: &[InstallRecord]) -> Vec<(String, PathBuf, String)> {
    let mut v: Vec<_> = rs
        .iter()
        .map(|r| (r.host.clone(), r.settings.clone(), r.command.clone()))
        .collect();
    v.sort();
    v
}

/// R13, design §5: no `hooks.json` → no records; a written record is read
/// back; the file is `{"v": 1, "records": [...]}` with mode 0600.
#[test]
fn r13_records_write_and_read() {
    let d = tmp();
    assert!(hookcfg::read_records(d.path()).expect("no file").is_empty());
    hookcfg::write_record(d.path(), rec("claude-code", "/s/settings.json", C)).expect("write");
    let rs = hookcfg::read_records(d.path()).expect("read");
    assert_eq!(
        summary(&rs),
        vec![(
            "claude-code".to_string(),
            PathBuf::from("/s/settings.json"),
            C.to_string()
        )]
    );
    let p = d.path().join("hooks.json");
    let mode = std::fs::metadata(&p).expect("stat").permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let v: Value = serde_json::from_slice(&std::fs::read(&p).expect("read")).expect("json");
    assert_eq!(v["v"], json!(1));
    assert_eq!(
        v["records"],
        json!([{"host": "claude-code", "settings": "/s/settings.json", "command": C}])
    );
    // No temporary file is left behind.
    let names: Vec<String> = std::fs::read_dir(d.path())
        .expect("ls")
        .map(|e| e.expect("e").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["hooks.json"], "{names:?}");
}

/// R13: the record for the same host and settings path is replaced; others
/// are kept.
#[test]
fn r13_records_replace_by_host_and_settings() {
    let d = tmp();
    hookcfg::write_record(d.path(), rec("claude-code", "/a/settings.json", "/old")).expect("1");
    hookcfg::write_record(d.path(), rec("claude-code", "/b/settings.json", "/b-cmd")).expect("2");
    hookcfg::write_record(d.path(), rec("kiro", "/a/settings.json", "/k")).expect("3");
    hookcfg::write_record(d.path(), rec("claude-code", "/a/settings.json", "/new")).expect("4");
    assert_eq!(
        summary(&hookcfg::read_records(d.path()).expect("read")),
        vec![
            (
                "claude-code".into(),
                PathBuf::from("/a/settings.json"),
                "/new".into()
            ),
            (
                "claude-code".into(),
                PathBuf::from("/b/settings.json"),
                "/b-cmd".into()
            ),
            (
                "kiro".into(),
                PathBuf::from("/a/settings.json"),
                "/k".into()
            ),
        ]
    );
}

/// Design §6: a damaged `hooks.json` is an error to read, and writing a
/// record then fails without dropping it (never silently drops records).
#[test]
fn r13_damaged_records_are_never_overwritten() {
    let d = tmp();
    let p = d.path().join("hooks.json");
    for bad in [
        &b"not json"[..],
        b"[]",
        b"{\"v\": 2, \"records\": []}",
        b"{\"v\": 1, \"records\": {}}",
    ] {
        std::fs::write(&p, bad).expect("write");
        assert!(
            hookcfg::read_records(d.path()).is_err(),
            "{:?} read as records",
            String::from_utf8_lossy(bad)
        );
        assert!(
            hookcfg::write_record(d.path(), rec("claude-code", "/s", C)).is_err(),
            "{:?} overwritten",
            String::from_utf8_lossy(bad)
        );
        assert_eq!(std::fs::read(&p).expect("read"), bad, "file changed");
    }
}

// ---------------------------------------------------------------- check_all

fn state(s: &EntryState) -> &'static str {
    match s {
        EntryState::Ok => "ok",
        EntryState::Missing => "missing",
        EntryState::Changed => "changed",
        EntryState::Unreadable => "unreadable",
        // specs/D3d: states this file's fixtures never produce.
        EntryState::ManagedOnly => "managed_only",
        EntryState::Disabled => "disabled",
        EntryState::SkippedIf => "skipped_if",
        EntryState::TimeoutLow => "timeout_low",
    }
}

/// `(host, settings, event) → state`.
fn check(
    home: &Path,
    expected: Option<[u8; 32]>,
) -> BTreeMap<(String, PathBuf, String), &'static str> {
    hookcfg::check_all(home, expected)
        .into_iter()
        // specs/D3d: the fourth field (project) is always None here.
        .map(|(r, ev, s, _project)| ((r.host, r.settings, ev), state(&s)))
        .collect()
}

struct Setup {
    dir: tempfile::TempDir,
    home: PathBuf,
    shim: PathBuf,
    hash: [u8; 32],
    settings: PathBuf,
    command: String,
}

/// A home, a fake shim at `bin/phrone`, a settings file with both groups,
/// and the install record.
fn setup() -> Setup {
    let dir = tmp();
    let home = dir.path().join("home");
    std::fs::create_dir(&home).expect("home");
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).expect("bin");
    let shim = bin.join("phrone");
    std::fs::write(&shim, b"#!genuine phrone shim\n").expect("shim");
    let hash = common::sha256(b"#!genuine phrone shim\n");
    let command = hookcfg::command(&shim, "claude-code", Some(&home), false).expect("command");
    let (s, _) =
        hookcfg::ensure(json!({"model": "x"}), &command, EV).unwrap_or_else(|_| panic!("refused"));
    let settings = dir.path().join("settings.json");
    std::fs::write(&settings, serde_json::to_vec_pretty(&s).expect("ser")).expect("settings");
    hookcfg::write_record(
        &home,
        InstallRecord {
            host: "claude-code".into(),
            settings: settings.clone(),
            command: command.clone(),
        },
    )
    .expect("record");
    Setup {
        dir,
        home,
        shim,
        hash,
        settings,
        command,
    }
}

fn states_of(
    m: &BTreeMap<(String, PathBuf, String), &'static str>,
    settings: &Path,
) -> Vec<(String, &'static str)> {
    m.iter()
        .filter(|((h, s, _), _)| h == "claude-code" && s == settings)
        .map(|((_, _, e), st)| (e.clone(), *st))
        .collect()
}

/// R14: no install record → nothing to check.
#[test]
fn r14_no_records_no_entries() {
    let d = tmp();
    assert!(hookcfg::check_all(d.path(), Some([0; 32])).is_empty());
}

/// R14: the exact command is there and its program hashes to the expected
/// shim → `ok` for both events.
#[test]
fn r14_ok() {
    let s = setup();
    let m = check(&s.home, Some(s.hash));
    assert_eq!(
        states_of(&m, &s.settings),
        vec![
            ("Stop".to_string(), "ok"),
            ("UserPromptSubmit".to_string(), "ok")
        ]
    );
    assert_eq!(m.len(), 2, "{m:?}");
}

/// R14: a hook removed from one event → `missing` there only.
#[test]
fn r14_missing() {
    let s = setup();
    let mut v: Value =
        serde_json::from_slice(&std::fs::read(&s.settings).expect("read")).expect("json");
    v["hooks"]["Stop"] = json!([]);
    std::fs::write(&s.settings, v.to_string()).expect("write");
    let m = check(&s.home, Some(s.hash));
    assert_eq!(
        states_of(&m, &s.settings),
        vec![
            ("Stop".to_string(), "missing"),
            ("UserPromptSubmit".to_string(), "ok")
        ]
    );
    // An edited command (one byte more) is missing too.
    let mut v: Value =
        serde_json::from_slice(&std::fs::read(&s.settings).expect("read")).expect("json");
    v["hooks"]["UserPromptSubmit"] = json!([group(&format!("{} --x", s.command))]);
    std::fs::write(&s.settings, v.to_string()).expect("write");
    let m = check(&s.home, Some(s.hash));
    assert_eq!(
        states_of(&m, &s.settings),
        vec![
            ("Stop".to_string(), "missing"),
            ("UserPromptSubmit".to_string(), "missing")
        ]
    );
}

/// R14: the command is there but its program differs, is missing, or no
/// expected shim is known (R15) → `changed`.
#[test]
fn r14_r15_changed() {
    let s = setup();
    std::fs::write(&s.shim, b"#!a replaced binary\n").expect("replace");
    let m = check(&s.home, Some(s.hash));
    assert_eq!(
        states_of(&m, &s.settings),
        vec![
            ("Stop".to_string(), "changed"),
            ("UserPromptSubmit".to_string(), "changed")
        ]
    );
    std::fs::remove_file(&s.shim).expect("rm");
    let m = check(&s.home, Some(s.hash));
    assert_eq!(
        states_of(&m, &s.settings),
        vec![
            ("Stop".to_string(), "changed"),
            ("UserPromptSubmit".to_string(), "changed")
        ]
    );
    let s = setup();
    let m = check(&s.home, None);
    assert_eq!(
        states_of(&m, &s.settings),
        vec![
            ("Stop".to_string(), "changed"),
            ("UserPromptSubmit".to_string(), "changed")
        ]
    );
    // A directory where the program was is not a regular file.
    let s = setup();
    std::fs::remove_file(&s.shim).expect("rm");
    std::fs::create_dir(&s.shim).expect("dir in its place");
    let m = check(&s.home, Some(s.hash));
    assert_eq!(
        states_of(&m, &s.settings),
        vec![
            ("Stop".to_string(), "changed"),
            ("UserPromptSubmit".to_string(), "changed")
        ]
    );
    let _ = &s.dir;
}

/// R14: settings not JSON, or with `hooks` of the wrong type, or gone →
/// `unreadable`.
#[test]
fn r14_unreadable() {
    for bad in [
        &b"{not json"[..],
        b"[]",
        b"{\"hooks\": []}",
        b"{\"hooks\": {\"Stop\": {}}}",
    ] {
        let s = setup();
        std::fs::write(&s.settings, bad).expect("write");
        let m = check(&s.home, Some(s.hash));
        assert_eq!(
            states_of(&m, &s.settings),
            vec![
                ("Stop".to_string(), "unreadable"),
                ("UserPromptSubmit".to_string(), "unreadable")
            ],
            "{:?}",
            String::from_utf8_lossy(bad)
        );
    }
    // R14: a settings file that no longer exists is `unreadable`.
    let s = setup();
    std::fs::remove_file(&s.settings).expect("rm");
    let m = check(&s.home, Some(s.hash));
    assert_eq!(
        states_of(&m, &s.settings),
        vec![
            ("Stop".to_string(), "unreadable"),
            ("UserPromptSubmit".to_string(), "unreadable")
        ]
    );
}

/// R15: a damaged `hooks.json` gives one entry, host `*`, `unreadable`.
#[test]
fn r15_damaged_hooks_json_is_one_unreadable_entry() {
    let d = tmp();
    std::fs::write(d.path().join("hooks.json"), b"{damaged").expect("write");
    let got = hookcfg::check_all(d.path(), Some([1; 32]));
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].0.host, "*");
    assert!(matches!(got[0].2, EntryState::Unreadable));
}

/// R14: each record is checked on its own (one ok, one missing).
#[test]
fn r14_each_record_on_its_own() {
    let s = setup();
    let other = s.dir.path().join("other-settings.json");
    std::fs::write(&other, b"{}").expect("other settings");
    hookcfg::write_record(
        &s.home,
        InstallRecord {
            host: "claude-code".into(),
            settings: other.clone(),
            command: s.command.clone(),
        },
    )
    .expect("record");
    let m = check(&s.home, Some(s.hash));
    assert_eq!(m.len(), 4, "{m:?}");
    assert_eq!(
        states_of(&m, &s.settings),
        vec![
            ("Stop".to_string(), "ok"),
            ("UserPromptSubmit".to_string(), "ok")
        ]
    );
    assert_eq!(
        states_of(&m, &other),
        vec![
            ("Stop".to_string(), "missing"),
            ("UserPromptSubmit".to_string(), "missing")
        ]
    );
}

/// R13: our group whose timeout the owner changed counts as there: `ensure`
/// reports no change and leaves the value as it is.
#[test]
fn r13_ensure_changed_timeout_counts_as_there() {
    let edited = json!({"hooks": {
        "UserPromptSubmit": [{"hooks": [{"type": "command", "command": C, "timeout": 30}]}],
        "Stop": [{"hooks": [{"type": "command", "command": C, "timeout": 30}]}]
    }});
    let (v, changed) = hookcfg::ensure(edited.clone(), C, EV).unwrap_or_else(|_| panic!("refused"));
    assert!(!changed);
    assert_eq!(v, edited);
}
