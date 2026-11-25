//! specs/D2 design §1.2 (`main.rs`), §4 (`cli/tests/binary.rs`): the
//! `phrone` binary cargo builds for tests. R2 (exit 0 whatever happens,
//! nothing on stdout, exactly one `phrone:` stderr line when a turn is lost
//! or the command line is wrong, nothing otherwise) and R8 (with no daemon,
//! p99 of spawn-to-exit over 200 runs within the `hook` budget, decision 037,
//! scenario S12). Decision 034 §3.
//!
//! Written by the test author from the spec only.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_phrone");

fn home() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("phb-")
        .tempdir()
        .expect("temp dir")
}

fn turn_args(role: &str, host: &str, home: &Path) -> Vec<String> {
    [
        "turn",
        role,
        "--host",
        host,
        "--session",
        "s1",
        "--project",
        "/work/p1",
        "--home",
    ]
    .iter()
    .map(|s| s.to_string())
    .chain([home.to_string_lossy().into_owned()])
    .collect()
}

/// Run the binary with `args` and `stdin`; no PHRONE_HOME, HOME set to a
/// throwaway folder so nothing reaches the real home.
fn run_env(args: &[String], stdin: &[u8], env: &[(&str, &Path)]) -> Output {
    let scratch = home();
    let mut c = Command::new(EXE);
    c.args(args)
        .env_remove("PHRONE_HOME")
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
    // A writer thread: the shim may stop reading early (too large), so a
    // broken pipe here is expected and ignored.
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
    let s = home.join("spool");
    match std::fs::read_dir(&s) {
        Ok(rd) => rd
            .map(|e| e.expect("entry").path())
            .filter(|p| {
                let n = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                n.ends_with(".json") && !n.starts_with('.')
            })
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// R2 for a turn that is stored or spooled.
fn assert_quiet(o: &Output, what: &str) {
    assert_eq!(
        o.status.code(),
        Some(0),
        "{what}: exit status {:?}",
        o.status
    );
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

/// R2 for a lost turn or a wrong command line: exit 0, no stdout, exactly
/// one stderr line starting `phrone:` that names `reason`.
fn assert_one_line(o: &Output, reason: &str, what: &str) {
    assert_eq!(
        o.status.code(),
        Some(0),
        "{what}: exit status {:?}",
        o.status
    );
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

#[test]
fn no_daemon_spools_quietly() {
    let h = home();
    let text = "the owner's words\n  with spaces  \n";
    let o = run(&turn_args("--in", "cc", h.path()), text.as_bytes());
    assert_quiet(&o, "no daemon");
    let e = entries(h.path());
    assert_eq!(e.len(), 1, "{e:?}");
    let v: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&e[0]).expect("read")).expect("json");
    assert_eq!(
        v["text"],
        serde_json::json!(text),
        "stdin read to its end, verbatim"
    );
    assert_eq!(v["role"], serde_json::json!("owner"));
    let o = run(&turn_args("--out", "cc", h.path()), b"reply");
    assert_quiet(&o, "--out");
    assert_eq!(entries(h.path()).len(), 2);
}

#[test]
fn empty_stdin_is_a_turn_with_empty_text() {
    let h = home();
    let o = run(&turn_args("--in", "cc", h.path()), b"");
    assert_quiet(&o, "empty stdin");
    assert_eq!(entries(h.path()).len(), 1);
}

#[test]
fn home_from_phrone_home_then_home() {
    let ph = home();
    let mut a: Vec<String> = turn_args("--in", "cc", ph.path());
    a.truncate(a.len() - 2); // drop --home <dir>
    let o = run_env(&a, b"x", &[("PHRONE_HOME", ph.path())]);
    assert_quiet(&o, "PHRONE_HOME");
    assert_eq!(entries(ph.path()).len(), 1, "spooled under $PHRONE_HOME");

    let u = home();
    // The spec does not say whether the shim creates a missing home; the
    // home is made here so only the resolution is tested.
    std::fs::create_dir(u.path().join(".phrone")).expect("mkdir .phrone");
    let o = run_env(&a, b"x", &[("HOME", u.path())]);
    assert_quiet(&o, "HOME");
    assert_eq!(
        entries(&u.path().join(".phrone")).len(),
        1,
        "spooled under $HOME/.phrone"
    );
}

#[test]
fn lost_turns_print_one_line_and_exit_0() {
    let h = home();
    let o = run(&turn_args("--in", "c:c", h.path()), b"x");
    assert_one_line(&o, "host-colon", "host with a colon");
    let o = run(&turn_args("--in", "cc", h.path()), &[b'o', 0xff, 0xfe]);
    assert_one_line(&o, "not-utf8", "stdin not UTF-8");
    assert!(entries(h.path()).is_empty(), "a lost turn was spooled");
}

/// Design §1.2 clarification "Empty values": `--host ""` is a valid
/// command line and a failed check, lost as `empty-host` with a loss mark.
#[test]
fn empty_host_is_lost_as_empty_host_with_a_mark() {
    let h = home();
    let o = run(&turn_args("--in", "", h.path()), b"x");
    assert_one_line(&o, "empty-host", "--host \"\"");
    assert!(entries(h.path()).is_empty(), "a lost turn was spooled");
    let lost = h.path().join("spool").join("lost");
    let marks: Vec<PathBuf> = std::fs::read_dir(&lost)
        .unwrap_or_else(|e| panic!("no {}: {e}", lost.display()))
        .map(|e| e.expect("mark").path())
        .collect();
    assert_eq!(marks.len(), 1, "{marks:?}");
    let v: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&marks[0]).expect("read mark")).expect("json");
    assert_eq!(v["reason"], serde_json::json!("empty-host"));
}

/// Design §1.2 clarification "Missing home": PHRONE_HOME naming a folder
/// that does not exist yet (its parent does) is created 0700; the turn is
/// spooled there, quietly.
#[test]
fn a_missing_phrone_home_is_created_and_the_turn_spooled() {
    let parent = home();
    let ph = parent.path().join("not-yet");
    let mut a: Vec<String> = turn_args("--in", "cc", &ph);
    a.truncate(a.len() - 2); // drop --home <dir>
    let o = run_env(&a, b"x", &[("PHRONE_HOME", ph.as_path())]);
    assert_quiet(&o, "missing PHRONE_HOME folder");
    assert_eq!(entries(&ph).len(), 1, "spooled under the new home");
    assert_eq!(
        std::fs::symlink_metadata(&ph)
            .expect("home")
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
}

#[test]
fn stdin_over_the_limit_is_too_large() {
    let h = home();
    // Far more than MAX_BODY + 1: the shim stops reading and says too-large.
    let big = vec![b'a'; 4 * 1024 * 1024];
    let t0 = Instant::now();
    let o = run(&turn_args("--in", "cc", h.path()), &big);
    assert_one_line(&o, "too-large", "4 MiB on stdin");
    assert!(entries(h.path()).is_empty());
    assert!(t0.elapsed() < Duration::from_secs(10));
}

#[test]
fn unsafe_spool_prints_one_line() {
    let h = home();
    let s = h.path().join("spool");
    std::fs::create_dir(&s).expect("mkdir");
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let o = run(&turn_args("--in", "cc", h.path()), b"x");
    assert_one_line(&o, "unsafe-spool", "0755 spool");
    assert_eq!(std::fs::read_dir(&s).expect("read").count(), 0);
}

#[test]
fn failed_spool_write_prints_one_line() {
    let h = home();
    let s = h.path().join("spool");
    std::fs::create_dir(&s).expect("mkdir");
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o500)).expect("chmod");
    let o = run(&turn_args("--in", "cc", h.path()), b"x");
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o700)).expect("chmod back");
    assert_one_line(&o, "spool-write-failed", "0500 spool");
}

#[test]
fn wrong_command_lines_print_one_line_and_exit_0() {
    let h = home();
    let hs = h.path().to_string_lossy().into_owned();
    let cases: Vec<Vec<String>> = vec![
        vec![],
        vec!["frobnicate".into()],
        vec!["turn".into()],
        vec!["turn".into(), "--in".into(), "--home".into(), hs.clone()],
        vec![
            "turn".into(),
            "--in".into(),
            "--host".into(),
            "cc".into(),
            "--session".into(),
            "s1".into(),
            "--project".into(),
            "/p".into(),
            "--bogus".into(),
            "--home".into(),
            hs.clone(),
        ],
    ];
    for a in cases {
        let o = run(&a, b"x");
        assert_eq!(o.status.code(), Some(0), "{a:?}: {:?}", o.status);
        assert!(o.stdout.is_empty(), "{a:?}: stdout");
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert_eq!(err.lines().count(), 1, "{a:?}: stderr {err:?}");
        assert!(err.starts_with("phrone:"), "{a:?}: {err:?}");
    }
    assert!(entries(h.path()).is_empty(), "a usage error spooled a turn");
}

/// R8: p99 of spawn-to-exit over 200 runs, no daemon, against the `hook`
/// budget (decision 037; `harness/src/bench.rs`, not changed).
#[test]
fn p99_spawn_to_exit_with_no_daemon_is_within_the_hook_budget() {
    let budget = phrone_harness::bench::budget("hook").expect("hook budget");
    assert_eq!(budget.percentile, 99);
    let h = home();
    let a = turn_args("--in", "cc", h.path());
    let text = b"a typical owner turn of a sentence or two, sent by a hook";
    let mut samples = Vec::with_capacity(200);
    for i in 0..200 {
        let t0 = Instant::now();
        let mut child = Command::new(EXE)
            .args(&a)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn");
        {
            let mut sin = child.stdin.take().expect("stdin");
            sin.write_all(text).expect("write stdin");
        }
        let st = child.wait().expect("wait");
        samples.push(t0.elapsed());
        assert_eq!(st.code(), Some(0), "run {i}");
    }
    assert_eq!(entries(h.path()).len(), 200, "every run spooled its turn");
    let p = phrone_harness::bench::percentile(&samples, budget.percentile).expect("p99");
    eprintln!(
        "phrone turn, no daemon: p99 {p:?} over 200 runs (budget {:?})",
        budget.limit
    );
    assert!(
        p <= budget.limit,
        "p99 {p:?} over the hook budget {:?} ({})",
        budget.limit,
        budget.source
    );
}
