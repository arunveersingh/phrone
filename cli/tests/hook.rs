//! specs/D3 design §2, §7 (`cli/tests/hook.rs`): the `phrone hook` command
//! of the binary cargo builds for tests, daemon down, temp homes only.
//! Requirements covered: R5 (payload → turn through D2's path: the spool
//! entry's fields; home as in D2 R1), R6 (exit 0, empty stdout, exactly one
//! `phrone:` stderr line when nothing is stored or spooled, bad command
//! lines included), R7 (each `unmapped:*` loss with a loss mark holding no
//! payload text), R8 (`no-reply`), R10 (p99 spawn-to-exit within the `hook`
//! budget, with and without `--record-fixtures`), R11 (nothing under
//! `fixtures/` without the flag), R17 (every fixture of
//! `tests/adapters/fixtures/claude-code/` through the binary: exit 0, empty
//! stdout, the spool entry or loss mark its sidecar names).
//! Reused from D2: R2, R3, R6, R7 (stdin bound, `stdin-timeout`), R8.
//!
//! Written by the test author from the spec only.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_phrone");

fn tmp() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("phd3k-")
        .tempdir()
        .expect("temp dir")
}

fn hook_args(home: &Path, extra: &[&str]) -> Vec<String> {
    let mut a: Vec<String> = ["hook", "--host", "claude-code", "--home"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    a.push(home.to_string_lossy().into_owned());
    a.extend(extra.iter().map(|s| s.to_string()));
    a
}

/// Run the binary: HOME a throwaway folder, no PHRONE_HOME, and none of the
/// caller's `CLAUDE_PROJECT_DIR` (this suite may itself run under Claude
/// Code); then `env` on top.
/// One spawn of `phrone` at a time in this file. On macOS a pipe becomes
/// close-on-exec only after it is created, so a child spawned at that
/// moment can inherit another test's stdin pipe; the stdin-timeout test's
/// child lives about 1 s, which would delay the other test's end of stdin
/// (seen in D2's turn_limits during D3's CI).
static SPAWN: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    SPAWN.lock().unwrap_or_else(|e| e.into_inner())
}

fn run_env(args: &[String], stdin: &[u8], env: &[(&str, &str)]) -> Output {
    let _one = one_at_a_time();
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

fn run(args: &[String], stdin: &[u8]) -> Output {
    run_env(args, stdin, &[])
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

fn marks(home: &Path) -> Vec<PathBuf> {
    files(&home.join("spool").join("lost"))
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

fn assert_quiet(o: &Output, what: &str) {
    assert_eq!(o.status.code(), Some(0), "{what}: {:?}", o.status);
    assert!(
        o.stdout.is_empty(),
        "{what}: stdout {:?}",
        String::from_utf8_lossy(&o.stdout)
    );
    assert!(
        o.stderr.is_empty(),
        "{what}: stderr {:?}",
        String::from_utf8_lossy(&o.stderr)
    );
}

fn assert_one_line(o: &Output, reason: &str, what: &str) {
    assert_eq!(o.status.code(), Some(0), "{what}: {:?}", o.status);
    assert!(
        o.stdout.is_empty(),
        "{what}: stdout {:?}",
        String::from_utf8_lossy(&o.stdout)
    );
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines.len(), 1, "{what}: stderr {err:?}");
    assert!(lines[0].starts_with("phrone:"), "{what}: {err:?}");
    assert!(
        lines[0].contains(reason),
        "{what}: {err:?} does not name {reason:?}"
    );
}

fn prompt_payload(text: &str) -> Value {
    json!({
        "session_id": "sess-1", "transcript_path": "/t/sess-1.jsonl", "cwd": "/work/cwd",
        "permission_mode": "default", "hook_event_name": "UserPromptSubmit", "prompt": text
    })
}

fn is_hex32(s: &str) -> bool {
    s.len() == 32
        && s.chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

// ---------------------------------------------------------------- R5

/// R5, R6: a prompt with the daemon down is spooled quietly; the entry holds
/// host, role, verbatim text, session, project (env before cwd), a fresh
/// turn id and time, as `phrone turn` makes them.
#[test]
fn r5_prompt_is_spooled_with_mapped_fields() {
    let h = tmp();
    let text = "  Write a function\nthat adds two numbers  \u{e9}\n";
    let o = run_env(
        &hook_args(h.path(), &[]),
        prompt_payload(text).to_string().as_bytes(),
        &[("CLAUDE_PROJECT_DIR", "/work/proj")],
    );
    assert_quiet(&o, "prompt");
    let e = entries(h.path());
    assert_eq!(e.len(), 1, "{e:?}");
    let v = json_of(&e[0]);
    assert_eq!(v["host"], json!("claude-code"));
    assert_eq!(v["role"], json!("owner"));
    assert_eq!(v["text"], json!(text), "verbatim");
    assert_eq!(v["session_id"], json!("sess-1"));
    assert_eq!(v["project"], json!("/work/proj"));
    assert_eq!(v["v"], json!(1));
    assert!(is_hex32(v["turn_id"].as_str().expect("turn_id")), "{v}");
    let at = v["occurred_at"].as_str().expect("occurred_at");
    assert!(
        at.ends_with('Z') && at.contains('T') && at.contains('.'),
        "{at}"
    );
    assert!(marks(h.path()).is_empty());
}

/// R5: a reply is spooled with role `agent`; project from `cwd` without
/// `CLAUDE_PROJECT_DIR`.
#[test]
fn r5_reply_is_spooled_as_agent() {
    let h = tmp();
    let p = json!({
        "session_id": "sess-1", "cwd": "/work/cwd", "hook_event_name": "Stop",
        "stop_hook_active": false, "last_assistant_message": "Done.\n"
    });
    let o = run(&hook_args(h.path(), &[]), p.to_string().as_bytes());
    assert_quiet(&o, "reply");
    let e = entries(h.path());
    assert_eq!(e.len(), 1);
    let v = json_of(&e[0]);
    assert_eq!(v["role"], json!("agent"));
    assert_eq!(v["text"], json!("Done.\n"));
    assert_eq!(v["project"], json!("/work/cwd"));
}

/// R5 (home as in D2 R1): without `--home`, `$PHRONE_HOME`.
#[test]
fn r5_home_from_phrone_home() {
    let h = tmp();
    let o = run_env(
        &["hook".into(), "--host".into(), "claude-code".into()],
        prompt_payload("x").to_string().as_bytes(),
        &[("PHRONE_HOME", h.path().to_str().expect("utf8"))],
    );
    assert_quiet(&o, "PHRONE_HOME");
    assert_eq!(entries(h.path()).len(), 1);
}

/// R5: each run makes a new turn id (D2 R3).
#[test]
fn r5_new_turn_id_per_run() {
    let h = tmp();
    for _ in 0..3 {
        let o = run(
            &hook_args(h.path(), &[]),
            prompt_payload("same").to_string().as_bytes(),
        );
        assert_quiet(&o, "run");
    }
    let mut ids: Vec<String> = entries(h.path())
        .iter()
        .map(|p| json_of(p)["turn_id"].as_str().expect("id").to_string())
        .collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 3);
}

// ---------------------------------------------------------------- R6

/// R6: bad command lines: exit 0, nothing on stdout, one `phrone:` line, no
/// turn and no loss mark (design §2: no mapping is not a loss).
#[test]
fn r6_bad_command_lines_print_one_line_and_exit_0() {
    let h = tmp();
    let hs = h.path().to_string_lossy().into_owned();
    let cases: Vec<Vec<String>> = vec![
        vec!["hook".into()],
        vec!["hook".into(), "--home".into(), hs.clone()],
        vec!["hook".into(), "--host".into()],
        vec![
            "hook".into(),
            "--host".into(),
            "claude-code".into(),
            "--bogus".into(),
            "--home".into(),
            hs.clone(),
        ],
        vec![
            "hook".into(),
            "--host".into(),
            "claude-code".into(),
            "--home".into(),
        ],
        vec![
            "hook".into(),
            "--host".into(),
            "claude-code".into(),
            "extra-word".into(),
            "--home".into(),
            hs.clone(),
        ],
    ];
    for a in cases {
        let o = run(&a, prompt_payload("x").to_string().as_bytes());
        assert_eq!(o.status.code(), Some(0), "{a:?}");
        assert!(o.stdout.is_empty(), "{a:?}: stdout");
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert_eq!(err.lines().count(), 1, "{a:?}: {err:?}");
        assert!(err.starts_with("phrone:"), "{a:?}: {err:?}");
    }
    assert!(entries(h.path()).is_empty());
    assert!(marks(h.path()).is_empty());
}

/// R6, design §2: a host with no built-in mapping: one line naming it, no
/// turn, no loss mark.
#[test]
fn r6_host_without_mapping_is_one_line_no_mark() {
    let h = tmp();
    for host in ["kiro", "cc", "test-owner-only", ""] {
        let a: Vec<String> = vec![
            "hook".into(),
            "--host".into(),
            host.into(),
            "--home".into(),
            h.path().to_string_lossy().into_owned(),
        ];
        let o = run(&a, prompt_payload("x").to_string().as_bytes());
        assert_one_line(&o, "no mapping", host);
    }
    assert!(entries(h.path()).is_empty());
    assert!(marks(h.path()).is_empty());
}

/// R6, D2 R7 / decision 054 §2: stdin that never ends is `stdin-timeout`:
/// exit 0 after about 1 s, one line, a loss mark.
#[test]
fn r6_stdin_never_ending_is_stdin_timeout() {
    let _one = one_at_a_time();
    let h = tmp();
    let scratch = tmp();
    let t0 = Instant::now();
    let mut child = Command::new(EXE)
        .args(hook_args(h.path(), &[]))
        .env_remove("PHRONE_HOME")
        .env("HOME", scratch.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    let mut sin = child.stdin.take().expect("stdin");
    sin.write_all(b"{\"hook_event_name\": \"UserPromptSubmit\"")
        .expect("write");
    // Keep stdin open until the process has exited.
    let out = child.wait_with_output().expect("wait");
    drop(sin);
    assert!(t0.elapsed() < Duration::from_secs(10), "{:?}", t0.elapsed());
    assert_one_line(&out, "stdin-timeout", "stdin open");
    let m = marks(h.path());
    assert_eq!(m.len(), 1, "{m:?}");
    let v = json_of(&m[0]);
    assert_eq!(v["reason"], json!("stdin-timeout"));
    assert_eq!(v["host"], json!("claude-code"));
}

/// R6: a payload far over D2's limit still exits 0 with one line and
/// nothing on stdout.
#[test]
fn r6_oversized_payload_never_fails() {
    let h = tmp();
    let big = prompt_payload(&"a".repeat(3 * 1024 * 1024)).to_string();
    let o = run(&hook_args(h.path(), &[]), big.as_bytes());
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stdout.is_empty());
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert_eq!(err.lines().count(), 1, "{err:?}");
    assert!(err.starts_with("phrone:"), "{err:?}");
    assert!(entries(h.path()).is_empty());
}

/// R5 (D2's path unchanged): an unsafe spool folder is `unsafe-spool`.
#[test]
fn r5_unsafe_spool_is_reported_as_in_d2() {
    let h = tmp();
    let s = h.path().join("spool");
    std::fs::create_dir(&s).expect("mkdir");
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let o = run(
        &hook_args(h.path(), &[]),
        prompt_payload("x").to_string().as_bytes(),
    );
    assert_one_line(&o, "unsafe-spool", "0755 spool");
}

// ---------------------------------------------------------------- R7, R8

/// R7, R8: each unreadable payload is lost with its reason: one line, a mark
/// holding reason, host, role, session and project when known (empty strings
/// otherwise) and `occurred_at`, never any text of the payload.
#[test]
fn r7_r8_losses_leave_a_mark_without_payload_text() {
    const SECRET: &str = "SECRET-OWNER-WORDS-7f3a";
    // (what, payload, reason, role, session, project)
    type Case<'a> = (&'a str, Vec<u8>, &'a str, &'a str, &'a str, &'a str);
    let cases: Vec<Case> = vec![
        ("not json", format!("not json {SECRET}").into_bytes(), "unmapped:not-json", "owner", "", ""),
        ("not utf-8", {
            let mut b = format!("{{\"prompt\": \"{SECRET}").into_bytes();
            b.extend_from_slice(&[0xff, b'"', b'}']);
            b
        }, "unmapped:not-json", "owner", "", ""),
        ("no event", json!({"session_id": "s", "cwd": "/c", "prompt": SECRET}).to_string().into_bytes(),
            "unmapped:no-event", "owner", "", ""),
        ("unknown event", json!({"hook_event_name": "SessionStart", "session_id": "s", "cwd": "/c", "prompt": SECRET}).to_string().into_bytes(),
            "unmapped:unknown-event", "owner", "", ""),
        ("no session", json!({"hook_event_name": "UserPromptSubmit", "cwd": "/c", "prompt": SECRET}).to_string().into_bytes(),
            "unmapped:no-session", "owner", "", ""),
        ("no project", json!({"hook_event_name": "UserPromptSubmit", "session_id": "s", "prompt": SECRET}).to_string().into_bytes(),
            "unmapped:no-project", "owner", "s", ""),
        ("no text", json!({"hook_event_name": "UserPromptSubmit", "session_id": "s", "cwd": "/c", "prompt": "", "x": SECRET}).to_string().into_bytes(),
            "unmapped:no-text", "owner", "s", "/c"),
        ("no reply", json!({"hook_event_name": "Stop", "session_id": "s", "cwd": "/c", "stop_hook_active": false, "x": SECRET}).to_string().into_bytes(),
            "no-reply", "agent", "s", "/c"),
    ];
    for (what, payload, reason, role, session, project) in cases {
        let h = tmp();
        let o = run(&hook_args(h.path(), &[]), &payload);
        assert_one_line(&o, reason, what);
        assert!(
            !String::from_utf8_lossy(&o.stderr).contains(SECRET),
            "{what}: text on stderr"
        );
        assert!(entries(h.path()).is_empty(), "{what}: spooled");
        let m = marks(h.path());
        assert_eq!(m.len(), 1, "{what}: {m:?}");
        let bytes = std::fs::read(&m[0]).expect("read mark");
        assert!(
            !String::from_utf8_lossy(&bytes).contains(SECRET),
            "{what}: the mark holds payload text"
        );
        let v: Value = serde_json::from_slice(&bytes).expect("mark json");
        assert_eq!(v["reason"], json!(reason), "{what}");
        assert_eq!(v["host"], json!("claude-code"), "{what}");
        // Design §2: role from the event when known, else owner.
        assert_eq!(v["role"], json!(role), "{what}");
        assert_eq!(v["session_id"], json!(session), "{what}");
        assert_eq!(v["project"], json!(project), "{what}");
        assert!(
            v["occurred_at"].as_str().is_some_and(|s| !s.is_empty()),
            "{what}: {v}"
        );
        assert!(v.get("text").is_none_or(|t| t == &json!("")), "{what}: {v}");
    }
}

// ---------------------------------------------------------------- R11

/// R11: without `--record-fixtures` nothing is written under `fixtures/`.
#[test]
fn r11_nothing_recorded_without_the_flag() {
    let h = tmp();
    let o = run(
        &hook_args(h.path(), &[]),
        prompt_payload("x").to_string().as_bytes(),
    );
    assert_quiet(&o, "prompt");
    let o = run(&hook_args(h.path(), &[]), b"not json");
    assert_eq!(o.status.code(), Some(0));
    assert!(
        !h.path().join("fixtures").exists(),
        "fixtures/ written without the flag"
    );
}

// ---------------------------------------------------------------- R17

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("tests")
        .join("adapters")
        .join("fixtures")
        .join("claude-code")
}

/// R17: every committed Claude Code fixture through the binary (daemon
/// down): exit 0, empty stdout; a turn → one spool entry with the expected
/// fields and nothing on stderr; a loss → one line and one mark with the reason.
#[test]
fn r17_every_fixture_through_the_binary() {
    let mut seen = 0;
    for e in std::fs::read_dir(fixture_dir()).expect("fixtures") {
        let p = e.expect("e").path();
        let n = p.file_name().expect("n").to_string_lossy().into_owned();
        if !n.ends_with(".json") || n.ends_with(".expect.json") {
            continue;
        }
        seen += 1;
        let fx = json_of(&p);
        let want =
            json_of(&p.with_file_name(format!("{}.expect.json", n.trim_end_matches(".json"))));
        let env: Vec<(String, String)> = fx["env"]
            .as_object()
            .expect("env")
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().expect("s").to_string()))
            .collect();
        let env_ref: Vec<(&str, &str)> =
            env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let h = tmp();
        let o = run_env(
            &hook_args(h.path(), &[]),
            fx["stdin"].as_str().expect("stdin").as_bytes(),
            &env_ref,
        );
        if let Some(reason) = want.get("lost") {
            let reason = reason.as_str().expect("reason");
            assert_one_line(&o, reason, &n);
            assert!(entries(h.path()).is_empty(), "{n}: spooled");
            let m = marks(h.path());
            assert_eq!(m.len(), 1, "{n}: {m:?}");
            assert_eq!(json_of(&m[0])["reason"], json!(reason), "{n}");
        } else {
            assert_quiet(&o, &n);
            let es = entries(h.path());
            assert_eq!(es.len(), 1, "{n}: {es:?}");
            let v = json_of(&es[0]);
            assert_eq!(v["host"], json!("claude-code"), "{n}");
            for k in ["role", "text", "session_id", "project"] {
                assert_eq!(v[k], want[k], "{n}: {k}");
            }
            assert!(marks(h.path()).is_empty(), "{n}: marked");
        }
    }
    assert!(seen >= 8, "only {seen} fixtures");
}

// ---------------------------------------------------------------- R10

/// p99 of spawn-to-exit over 200 runs of `phrone hook`, daemon down.
fn p99_of_hook(record: bool) {
    let _one = one_at_a_time();
    let budget = phrone_harness::bench::budget("hook").expect("hook budget");
    assert_eq!(budget.percentile, 99);
    let h = tmp();
    let scratch = tmp();
    let extra: &[&str] = if record { &["--record-fixtures"] } else { &[] };
    let a = hook_args(h.path(), extra);
    let payload = json!({
        "session_id": "0e9c6a3e-1f0b-4a51-9d39-2d7f4c1a6b10",
        "transcript_path": "/Users/o/.claude/projects/p/0e9c6a3e.jsonl",
        "cwd": "/Users/o/work/project", "permission_mode": "default",
        "hook_event_name": "UserPromptSubmit",
        "prompt": "a typical owner turn of a sentence or two, sent by a hook"
    })
    .to_string();
    let mut samples = Vec::with_capacity(200);
    for i in 0..200 {
        let t0 = Instant::now();
        let mut child = Command::new(EXE)
            .args(&a)
            .env_remove("PHRONE_HOME")
            .env("HOME", scratch.path())
            .env("CLAUDE_PROJECT_DIR", "/Users/o/work/project")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn");
        {
            let mut sin = child.stdin.take().expect("stdin");
            sin.write_all(payload.as_bytes()).expect("write stdin");
        }
        let st = child.wait().expect("wait");
        samples.push(t0.elapsed());
        assert_eq!(st.code(), Some(0), "run {i}");
    }
    assert_eq!(entries(h.path()).len(), 200, "every run spooled its turn");
    if record {
        let n = files(&h.path().join("fixtures").join("claude-code")).len();
        assert_eq!(n, 200, "every run recorded (the cap is 200)");
    }
    let p = phrone_harness::bench::percentile(&samples, budget.percentile).expect("p99");
    eprintln!(
        "phrone hook (record {record}), no daemon: p99 {p:?} over 200 runs (budget {:?})",
        budget.limit
    );
    assert!(
        p <= budget.limit,
        "p99 {p:?} over the hook budget {:?} ({})",
        budget.limit,
        budget.source
    );
}

/// R10: without recording.
#[test]
fn r10_p99_hook_within_budget() {
    p99_of_hook(false);
}

/// R10: with `--record-fixtures`.
#[test]
fn r10_p99_hook_with_recording_within_budget() {
    p99_of_hook(true);
}
