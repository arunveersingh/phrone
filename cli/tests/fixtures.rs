//! specs/D3 design §3, §7 (`cli/tests/fixtures.rs`): fixture recording and
//! `phrone fixtures redact`, through the binary, temp homes only.
//! Requirements covered: R11 (`--record-fixtures`: file name and format,
//! `stdin_utf8`, env limited to the mapping's names, folder 0700 / file
//! 0600, an unsafe folder records nothing, the 200 cap, a failed or skipped
//! recording is one `phrone: fixture` line and never changes the turn) and
//! R12 (redact: string markers depth-first in sorted key order, event value
//! kept, env redacted continuing the count, non-JSON payload, never
//! overwrite, one line per file, exit codes).
//!
//! Written by the test author from the spec only.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_phrone");

fn tmp() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("phd3f-")
        .tempdir()
        .expect("temp dir")
}

fn run_env(args: &[String], stdin: &[u8], env: &[(&str, &str)]) -> Output {
    let scratch = tmp();
    let mut c = Command::new(EXE);
    c.args(args)
        .env_remove("PHRONE_HOME")
        .env_remove("CLAUDE_PROJECT_DIR")
        .env("HOME", scratch.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env {
        c.env(k, v);
    }
    let mut child = c.spawn().expect("spawn phrone");
    let mut sin = child.stdin.take().expect("stdin");
    let data = stdin.to_vec();
    let w = std::thread::spawn(move || {
        let _ = sin.write_all(&data);
    });
    let out = child.wait_with_output().expect("wait");
    let _ = w.join();
    out
}

fn record_args(home: &Path) -> Vec<String> {
    vec![
        "hook".into(),
        "--host".into(),
        "claude-code".into(),
        "--home".into(),
        home.to_string_lossy().into_owned(),
        "--record-fixtures".into(),
    ]
}

fn plain_args(home: &Path) -> Vec<String> {
    let mut a = record_args(home);
    a.pop();
    a
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd.map(|e| e.expect("entry").path()).collect(),
        Err(_) => Vec::new(),
    };
    v.sort();
    v
}

fn entries(home: &Path) -> Vec<PathBuf> {
    files(&home.join("spool"))
        .into_iter()
        .filter(|p| {
            let n = p.file_name().expect("n").to_string_lossy().into_owned();
            n.ends_with(".json") && !n.starts_with('.') && p.is_file()
        })
        .collect()
}

fn fx_dir(home: &Path) -> PathBuf {
    home.join("fixtures").join("claude-code")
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

fn stderr_lines(o: &Output) -> Vec<String> {
    String::from_utf8_lossy(&o.stderr)
        .lines()
        .map(str::to_string)
        .collect()
}

fn payload(text: &str) -> String {
    json!({
        "session_id": "sess-9", "cwd": "/work/cwd", "hook_event_name": "UserPromptSubmit",
        "prompt": text, "permission_mode": "default"
    })
    .to_string()
}

/// The turn fields of the only spool entry (id and times left out).
fn spooled_turn(home: &Path) -> Value {
    let e = entries(home);
    assert_eq!(e.len(), 1, "{e:?}");
    let v = json_of(&e[0]);
    json!({
        "host": v["host"], "role": v["role"], "text": v["text"],
        "session_id": v["session_id"], "project": v["project"]
    })
}

// ---------------------------------------------------------------- R11

/// R11: `<home>/fixtures/<host>/<20 digits>.json`, a JSON object
/// `{"v": 1, "host", "recorded_at", "stdin", "env"}`; `stdin` the payload
/// verbatim; `env` only the mapping's `env:` names; folder 0700, file 0600;
/// no temporary file left; the turn handled as without the flag.
#[test]
fn r11_records_the_payload_then_handles_the_turn() {
    let h = tmp();
    let p = payload("Hello \u{e9}\n  spaced  ");
    let o = run_env(
        &record_args(h.path()),
        p.as_bytes(),
        &[
            ("CLAUDE_PROJECT_DIR", "/work/proj"),
            ("UNRELATED_VAR", "nope"),
        ],
    );
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stdout.is_empty());
    assert!(o.stderr.is_empty(), "{:?}", stderr_lines(&o));
    let fs = files(&fx_dir(h.path()));
    assert_eq!(fs.len(), 1, "{fs:?}");
    let name = fs[0].file_name().expect("n").to_string_lossy().into_owned();
    let stem = name
        .strip_suffix(".json")
        .unwrap_or_else(|| panic!("{name}"));
    assert_eq!(stem.len(), 20, "{name}");
    assert!(stem.chars().all(|c| c.is_ascii_digit()), "{name}");
    assert_eq!(mode(&fx_dir(h.path())), 0o700);
    assert_eq!(mode(&fs[0]), 0o600);
    let v = json_of(&fs[0]);
    let keys: Vec<&str> = v
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    let mut keys = keys;
    keys.sort();
    assert_eq!(keys, vec!["env", "host", "recorded_at", "stdin", "v"]);
    assert_eq!(v["v"], json!(1));
    assert_eq!(v["host"], json!("claude-code"));
    assert!(v["recorded_at"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(v["stdin"], json!(p), "payload recorded verbatim");
    assert_eq!(v["env"], json!({"CLAUDE_PROJECT_DIR": "/work/proj"}));
    // The turn as without the flag.
    assert_eq!(
        spooled_turn(h.path()),
        json!({"host": "claude-code", "role": "owner", "text": "Hello \u{e9}\n  spaced  ",
               "session_id": "sess-9", "project": "/work/proj"})
    );
}

/// R11: an absent env variable is left out of `env`.
#[test]
fn r11_absent_env_is_left_out() {
    let h = tmp();
    let o = run_env(&record_args(h.path()), payload("x").as_bytes(), &[]);
    assert_eq!(o.status.code(), Some(0));
    let fs = files(&fx_dir(h.path()));
    assert_eq!(fs.len(), 1);
    assert_eq!(json_of(&fs[0])["env"], json!({}));
}

/// R11: bytes that are not UTF-8 become U+FFFD and `"stdin_utf8": false`
/// is added; a payload that is not JSON is recorded too (and lost as R7).
#[test]
fn r11_non_utf8_payload_is_recorded_with_replacement() {
    let h = tmp();
    let o = run_env(&record_args(h.path()), &[b'{', 0xff, b'x', 0xfe, b'}'], &[]);
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stdout.is_empty());
    let fs = files(&fx_dir(h.path()));
    assert_eq!(fs.len(), 1);
    let v = json_of(&fs[0]);
    assert_eq!(v["stdin"], json!("{\u{fffd}x\u{fffd}}"));
    assert_eq!(v["stdin_utf8"], json!(false));
    let l = stderr_lines(&o);
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(
        l[0].starts_with("phrone:") && l[0].contains("unmapped:not-json"),
        "{l:?}"
    );

    let h = tmp();
    let o = run_env(&record_args(h.path()), b"plain words", &[]);
    assert_eq!(o.status.code(), Some(0));
    let fs = files(&fx_dir(h.path()));
    assert_eq!(fs.len(), 1);
    let v = json_of(&fs[0]);
    assert_eq!(v["stdin"], json!("plain words"));
    assert!(
        v.get("stdin_utf8").is_none(),
        "valid UTF-8 has no stdin_utf8: {v}"
    );
}

/// R11: an existing folder that is not 0700 is unsafe: nothing recorded,
/// one `phrone: fixture` line, the turn goes on (spooled, same fields).
#[test]
fn r11_unsafe_folder_records_nothing_and_the_turn_goes_on() {
    let h = tmp();
    let d = fx_dir(h.path());
    std::fs::create_dir_all(&d).expect("mkdir");
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let o = run_env(&record_args(h.path()), payload("go on").as_bytes(), &[]);
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stdout.is_empty());
    let l = stderr_lines(&o);
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(l[0].starts_with("phrone: fixture"), "{l:?}");
    assert!(files(&d).is_empty(), "recorded into an unsafe folder");
    assert_eq!(mode(&d), 0o755, "the folder was changed");
    assert_eq!(spooled_turn(h.path())["text"], json!("go on"));
}

/// R11: recording that fails (the host folder's place is a file) is one
/// `phrone: fixture` line, and the turn is exactly as without the flag.
#[test]
fn r11_failed_recording_never_changes_the_turn() {
    let h = tmp();
    std::fs::create_dir_all(h.path().join("fixtures")).expect("mkdir");
    std::fs::set_permissions(
        h.path().join("fixtures"),
        std::fs::Permissions::from_mode(0o700),
    )
    .expect("chmod");
    std::fs::write(fx_dir(h.path()), b"a file, not a folder").expect("file");
    let o = run_env(
        &record_args(h.path()),
        payload("same turn").as_bytes(),
        &[("CLAUDE_PROJECT_DIR", "/p")],
    );
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stdout.is_empty());
    let l = stderr_lines(&o);
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(l[0].starts_with("phrone: fixture"), "{l:?}");
    let with = spooled_turn(h.path());

    let h2 = tmp();
    let o = run_env(
        &plain_args(h2.path()),
        payload("same turn").as_bytes(),
        &[("CLAUDE_PROJECT_DIR", "/p")],
    );
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(spooled_turn(h2.path()), with);
}

/// R11: at most 200 fixture files per host; past that nothing is recorded
/// (one `phrone: fixture` line) and the turn goes on.
#[test]
fn r11_cap_of_200_files() {
    let h = tmp();
    let d = fx_dir(h.path());
    std::fs::create_dir_all(&d).expect("mkdir");
    std::fs::set_permissions(
        h.path().join("fixtures"),
        std::fs::Permissions::from_mode(0o700),
    )
    .expect("chmod");
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    for i in 0..199u64 {
        let p = d.join(format!("{:020}.json", 1_000 + i));
        std::fs::write(&p, b"{}").expect("prefill");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    }
    let o = run_env(&record_args(h.path()), payload("200th").as_bytes(), &[]);
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stderr.is_empty(), "{:?}", stderr_lines(&o));
    assert_eq!(files(&d).len(), 200, "the 200th is recorded");

    let o = run_env(&record_args(h.path()), payload("201st").as_bytes(), &[]);
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stdout.is_empty());
    let l = stderr_lines(&o);
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(l[0].starts_with("phrone: fixture"), "{l:?}");
    assert_eq!(files(&d).len(), 200, "nothing past 200");
    assert_eq!(entries(h.path()).len(), 2, "both turns spooled");
}

// ---------------------------------------------------------------- R12

fn redact_args(home: &Path, to: &Path) -> Vec<String> {
    vec![
        "fixtures".into(),
        "redact".into(),
        "--host".into(),
        "claude-code".into(),
        "--to".into(),
        to.to_string_lossy().into_owned(),
        "--home".into(),
        home.to_string_lossy().into_owned(),
    ]
}

/// Write a fixture as R11 records it (written here, so redact is tested on
/// its own).
fn put_fixture(home: &Path, name: &str, doc: &Value) -> PathBuf {
    let d = fx_dir(home);
    std::fs::create_dir_all(&d).expect("mkdir");
    std::fs::set_permissions(
        home.join("fixtures"),
        std::fs::Permissions::from_mode(0o700),
    )
    .expect("chmod");
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    let p = d.join(name);
    std::fs::write(&p, serde_json::to_vec(doc).expect("ser")).expect("write");
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    p
}

const N1: &str = "00000000000000000001.json";
const N2: &str = "00000000000000000002.json";

/// R12: strings become `redacted-<n>` from 1, depth-first, keys sorted,
/// arrays in order; keys, numbers, booleans, null kept; the event value
/// kept; env values continue the count in sorted name order;
/// `recorded_at` kept; nothing else of the original remains.
#[test]
fn r12_redact_markers_in_order_event_and_recorded_at_kept() {
    let h = tmp();
    let to = tmp();
    let stdin = json!({
        "b_list": ["SECRET-1", {"c": "SECRET-2", "a": "SECRET-3"}, 5, true, null, 2.5],
        "a_cwd": "SECRET-4",
        "hook_event_name": "Stop",
        "n": 3,
        "t": false,
        "z": null
    })
    .to_string();
    put_fixture(
        h.path(),
        N1,
        &json!({
            "v": 1, "host": "claude-code", "recorded_at": "2026-12-04T10:11:12.345Z",
            "stdin": stdin,
            "env": {"ZED": "SECRET-ENV-2", "CLAUDE_PROJECT_DIR": "SECRET-ENV-1"}
        }),
    );
    let o = run_env(&redact_args(h.path(), to.path()), b"", &[]);
    assert_eq!(o.status.code(), Some(0), "{:?}", stderr_lines(&o));
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    assert_eq!(out.lines().count(), 1, "one line per file written: {out:?}");
    let written = to.path().join(N1);
    let bytes = std::fs::read(&written).expect("redacted file");
    assert!(
        !String::from_utf8_lossy(&bytes).contains("SECRET"),
        "original strings remain"
    );
    let v: Value = serde_json::from_slice(&bytes).expect("json");
    let mut keys: Vec<&str> = v
        .as_object()
        .expect("o")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort();
    assert_eq!(keys, vec!["env", "host", "recorded_at", "stdin", "v"]);
    assert_eq!(v["v"], json!(1));
    assert_eq!(v["host"], json!("claude-code"));
    assert_eq!(v["recorded_at"], json!("2026-12-04T10:11:12.345Z"));
    // R12: the redacted payload is written back into `stdin` as a JSON string.
    let payload: Value =
        serde_json::from_str(v["stdin"].as_str().expect("stdin is a string")).expect("payload");
    assert_eq!(
        payload,
        json!({
            "a_cwd": "redacted-1",
            "b_list": ["redacted-2", {"a": "redacted-3", "c": "redacted-4"}, 5, true, null, 2.5],
            "hook_event_name": "Stop",
            "n": 3, "t": false, "z": null
        })
    );
    assert_eq!(
        v["env"],
        json!({"CLAUDE_PROJECT_DIR": "redacted-5", "ZED": "redacted-6"})
    );
}

/// R12: the kept event value takes no number, and empty strings are kept as
/// `""` (no number either); the event key sits among the other strings, so
/// the count after it shows the event took no number. The redacted payload
/// is a JSON string in `stdin`.
#[test]
fn r12_event_and_empty_strings_take_no_number() {
    let h = tmp();
    let to = tmp();
    let stdin = json!({
        "session_id": "SECRET-a", "transcript_path": "SECRET-b", "cwd": "SECRET-c",
        "permission_mode": "SECRET-d", "hook_event_name": "UserPromptSubmit",
        "prompt": "SECRET-e", "empty_field": "", "nested": {"blank": "", "word": "SECRET-f"}
    })
    .to_string();
    put_fixture(
        h.path(),
        N1,
        &json!({"v": 1, "host": "claude-code", "recorded_at": "t", "stdin": stdin,
                "env": {"CLAUDE_PROJECT_DIR": "SECRET-g"}}),
    );
    let o = run_env(&redact_args(h.path(), to.path()), b"", &[]);
    assert_eq!(o.status.code(), Some(0), "{:?}", stderr_lines(&o));
    let v = json_of(&to.path().join(N1));
    let stdin = v["stdin"].as_str().expect("stdin is a JSON string");
    let p: Value = serde_json::from_str(stdin).expect("stdin parses");
    // Sorted: cwd, empty_field, hook_event_name, nested{blank, word},
    // permission_mode, prompt, session_id, transcript_path.
    assert_eq!(
        p,
        json!({
            "cwd": "redacted-1",
            "empty_field": "",
            "hook_event_name": "UserPromptSubmit",
            "nested": {"blank": "", "word": "redacted-2"},
            "permission_mode": "redacted-3",
            "prompt": "redacted-4",
            "session_id": "redacted-5",
            "transcript_path": "redacted-6"
        })
    );
    assert_eq!(v["env"], json!({"CLAUDE_PROJECT_DIR": "redacted-7"}));
}

/// R12: a payload that is not JSON is replaced whole by `redacted-0` with
/// `"stdin_json": false`; env still redacted.
#[test]
fn r12_non_json_payload() {
    let h = tmp();
    let to = tmp();
    put_fixture(
        h.path(),
        N1,
        &json!({"v": 1, "host": "claude-code", "recorded_at": "t",
                "stdin": "SECRET not json", "env": {"CLAUDE_PROJECT_DIR": "SECRET-dir"}}),
    );
    let o = run_env(&redact_args(h.path(), to.path()), b"", &[]);
    assert_eq!(o.status.code(), Some(0), "{:?}", stderr_lines(&o));
    let bytes = std::fs::read(to.path().join(N1)).expect("written");
    assert!(!String::from_utf8_lossy(&bytes).contains("SECRET"));
    let v: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(v["stdin"], json!("redacted-0"));
    assert_eq!(v["stdin_json"], json!(false));
    let e = v["env"]["CLAUDE_PROJECT_DIR"]
        .as_str()
        .expect("env kept as a key");
    assert!(e.starts_with("redacted-"), "{e}");
}

/// R12: never overwrites: an existing file in `<dir>` is left as it is and
/// named on stderr; other files are written; exit 1.
#[test]
fn r12_never_overwrites_and_exits_1() {
    let h = tmp();
    let to = tmp();
    for n in [N1, N2] {
        put_fixture(
            h.path(),
            n,
            &json!({"v": 1, "host": "claude-code", "recorded_at": "t",
                    "stdin": "{\"prompt\": \"SECRET\"}", "env": {}}),
        );
    }
    std::fs::write(to.path().join(N1), b"already here").expect("existing");
    let o = run_env(&redact_args(h.path(), to.path()), b"", &[]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        std::fs::read(to.path().join(N1)).expect("read"),
        b"already here"
    );
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(err.contains(N1), "existing file not named: {err:?}");
    assert!(
        to.path().join(N2).is_file(),
        "the other file was not written"
    );
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    assert_eq!(out.lines().count(), 1, "one line per file written: {out:?}");
}

/// R12: without fixtures it says there are none and exits 0; nothing written.
#[test]
fn r12_no_fixtures_exits_0() {
    let h = tmp();
    let to = tmp();
    let o = run_env(&redact_args(h.path(), to.path()), b"", &[]);
    assert_eq!(o.status.code(), Some(0));
    // R12 "prints": stdout, as the one line per file written.
    assert!(!o.stdout.is_empty(), "it should print that there are none");
    assert!(
        !String::from_utf8_lossy(&o.stderr).contains("usage"),
        "{:?}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(files(to.path()).is_empty());
}

/// R12: the originals in `<home>/fixtures/` are not changed.
#[test]
fn r12_originals_unchanged() {
    let h = tmp();
    let to = tmp();
    let doc = json!({"v": 1, "host": "claude-code", "recorded_at": "t",
                     "stdin": "{\"prompt\": \"keep me\"}", "env": {}});
    let p = put_fixture(h.path(), N1, &doc);
    let before = std::fs::read(&p).expect("read");
    let o = run_env(&redact_args(h.path(), to.path()), b"", &[]);
    assert_eq!(o.status.code(), Some(0));
    assert!(
        to.path().join(N1).is_file(),
        "the redacted copy was not written"
    );
    assert_eq!(std::fs::read(&p).expect("read"), before);
}
