//! specs/E1a R15 (`phrone extract`), R18 (no network: the source check
//! extended to `cli/src`), decision 060 §4, 061 §1.
//!
//! Written by the test author from the spec only.
//!
//! The binary cargo builds for tests is run with temp homes. Tests that
//! need a bound socket (`Daemon::start`) are owner-run, as in
//! `binary_owner.rs` (the sandbox refuses the bind, decision Q11):
//!   cargo test -p phrone --test extract -- --ignored --test-threads=1

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_phrone");
const MASTER: [u8; 32] = [7; 32];

/// One spawn of `phrone` at a time in this file (see `hook.rs`: a child
/// spawned while another test's pipe is being made can inherit it).
static SPAWN: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    SPAWN.lock().unwrap_or_else(|e| e.into_inner())
}

fn home() -> tempfile::TempDir {
    // Short prefix: `<home>/run/phrone.sock` must fit `sun_path`.
    tempfile::Builder::new()
        .prefix("pxe-")
        .tempdir()
        .expect("temp dir")
}

/// `phrone <args>`, stdin closed, HOME a throwaway folder, no PHRONE_HOME.
fn run(args: &[&str]) -> Output {
    let _one = one_at_a_time();
    let scratch = home();
    Command::new(EXE)
        .args(args)
        .env_remove("PHRONE_HOME")
        .env_remove("CLAUDE_PROJECT_DIR")
        .env("HOME", scratch.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run phrone")
}

fn extract_args<'a>(home: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    let mut a = vec!["extract"];
    a.extend_from_slice(extra);
    a.push("--home");
    a.push(home);
    a
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// Exit 2, nothing on stdout, a `phrone: usage:` line on stderr.
fn assert_usage(o: &Output, what: &str) {
    assert_eq!(
        o.status.code(),
        Some(2),
        "{what}: {:?} {}",
        o.status,
        stderr(o)
    );
    assert!(o.stdout.is_empty(), "{what}: stdout {:?}", stdout(o));
    assert!(
        stderr(o).starts_with("phrone: usage:"),
        "{what}: stderr {:?}",
        stderr(o)
    );
}

/// Exit 1, nothing on stdout, exactly one `phrone: extract: <reason>` line.
fn assert_failed(o: &Output, what: &str) {
    assert_eq!(
        o.status.code(),
        Some(1),
        "{what}: {:?} {}",
        o.status,
        stderr(o)
    );
    assert!(o.stdout.is_empty(), "{what}: stdout {:?}", stdout(o));
    let err = stderr(o);
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines.len(), 1, "{what}: stderr {err:?}");
    let reason = lines[0]
        .strip_prefix("phrone: extract: ")
        .unwrap_or_else(|| panic!("{what}: stderr {err:?}"));
    assert!(!reason.trim().is_empty(), "{what}: no reason in {err:?}");
}

// ---------------------------------------------------------------- R15 usage

/// R15: `--session` needs `--host`; a usage error exits 2.
#[test]
fn r15_session_without_host_is_a_usage_error() {
    let h = home();
    let hs = h.path().to_string_lossy().into_owned();
    assert_usage(
        &run(&extract_args(&hs, &["--session", "s1"])),
        "--session alone",
    );
}

/// R15: other bad command lines exit 2 too.
#[test]
fn r15_bad_command_lines_exit_2() {
    let h = home();
    let hs = h.path().to_string_lossy().into_owned();
    for (extra, what) in [
        (vec!["--bogus"], "unknown flag"),
        (vec!["--host"], "--host without a value"),
        (
            vec!["--host", "cc", "--session"],
            "--session without a value",
        ),
        (vec!["stray"], "a stray argument"),
    ] {
        assert_usage(&run(&extract_args(&hs, &extra)), what);
    }
    assert_usage(&run(&["extract", "--home"]), "--home without a value");
    // Nothing was created in the home by a usage error.
    assert!(!h.path().join("global.db").exists());
    assert!(!h.path().join("turns.db").exists());
}

// ---------------------------------------------------------------- R15 daemon down

/// R15, design §6: the daemon cannot be reached → `phrone: extract:
/// <reason>` on stderr, exit 1, at once; the CLI never opens a store
/// (decision 061 §1), so the home gets no store.
#[test]
fn r15_daemon_down_exits_1() {
    let h = home();
    let hs = h.path().to_string_lossy().into_owned();
    for extra in [
        vec![],
        vec!["--host", "cc"],
        vec!["--host", "cc", "--session", "s1"],
    ] {
        let started = Instant::now();
        let o = run(&extract_args(&hs, &extra));
        assert_failed(&o, &format!("daemon down {extra:?}"));
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "no daemon must fail at once, not wait out the 30 s deadline"
        );
    }
    for f in ["global.db", "turns.db", "keys.db"] {
        assert!(!h.path().join(f).exists(), "{f} created by the CLI");
    }
}

// ---------------------------------------------------------------- R18

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read_dir {}: {e}", dir.display())) {
        let p = e.expect("entry").path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// R18 (decision 060 §2, S19 case 1): the D1 `no_tcp` source check,
/// extended to `cli/src`: no TCP, UDP or inet socket. (`phrone extract`
/// reaches the daemon only over the Unix socket, R15.)
#[test]
fn r18_cli_source_has_no_tcp_or_udp() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rs_files(&root, &mut files);
    assert!(
        files.iter().any(|f| f.ends_with("extract.rs")),
        "design §1: cli/src/extract.rs exists: {files:?}"
    );
    let banned = [
        "TcpListener",
        "TcpStream",
        "UdpSocket",
        "std::net::",
        "AddressFamily::Inet",
        "SockaddrIn",
        "AF_INET",
        "PF_INET",
        "SocketAddrV4",
        "SocketAddrV6",
        "Ipv4Addr",
        "Ipv6Addr",
        "ToSocketAddrs",
    ];
    let mut hits = Vec::new();
    for f in &files {
        let text = std::fs::read_to_string(f).expect("read");
        for (n, line) in text.lines().enumerate() {
            let rest = line.replace("std::net::Shutdown", "");
            for b in banned {
                if rest.contains(b) {
                    hits.push(format!("{}:{}: {}", f.display(), n + 1, line.trim()));
                }
            }
        }
        let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut at = 0;
        while let Some(i) = flat[at..].find("socket(") {
            let start = at + i;
            let window: String = flat[start..].chars().take(200).collect();
            if window.contains("Inet") || window.contains("INET") {
                hits.push(format!("{}: inet socket( call: {window}", f.display()));
            }
            at = start + "socket(".len();
        }
    }
    assert!(hits.is_empty(), "TCP/UDP in cli/src:\n{}", hits.join("\n"));
}

// ---------------------------------------------------------------- owner-run (bound socket)

fn decode_hex32(s: &str) -> [u8; 32] {
    assert_eq!(s.len(), 64, "{s:?}");
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).expect("hex");
    }
    out
}

/// SHA-256 of a file, by the system tool (no new dependency).
fn sha256_file(p: &Path) -> [u8; 32] {
    let tries: [(&str, &[&str]); 2] = [("shasum", &["-a", "256"]), ("sha256sum", &[])];
    for (tool, args) in tries {
        if let Ok(out) = Command::new(tool).args(args).arg(p).output()
            && out.status.success()
        {
            let s = String::from_utf8(out.stdout).expect("utf-8");
            return decode_hex32(s.split_whitespace().next().expect("a digest"));
        }
    }
    panic!("neither shasum nor sha256sum could hash {}", p.display());
}

/// A bound `phroned` on `home`, real peer source, test master key.
fn start(home: &Path, expected_shim: Option<[u8; 32]>) -> phroned::Running {
    let _one = one_at_a_time();
    let cfg = phroned::Config {
        home: home.to_path_buf(),
        master: Box::new(phrone_core::keys::testing::FixedMasterKey(MASTER)),
        peers: Box::new(phroned::peer::OsPeerSource),
        expected_shim,
        cap: 200,
        anchor: None,
    };
    phroned::Daemon::start(cfg).unwrap_or_else(|e| panic!("Daemon::start: {e:?}"))
}

/// `phrone turn --in|--out --host <h> --session <s> --project /p`.
fn shim_turn(home: &Path, host: &str, session: &str, role_flag: &str, text: &str) {
    let _one = one_at_a_time();
    let mut child = Command::new(EXE)
        .args(["turn", role_flag, "--host", host, "--session", session])
        .args(["--project", "/p", "--home"])
        .arg(home)
        .env_remove("PHRONE_HOME")
        .env("HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn phrone turn");
    let mut sin = child.stdin.take().expect("stdin");
    sin.write_all(text.as_bytes()).expect("stdin");
    drop(sin);
    let out = child.wait_with_output().expect("wait");
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
}

/// Turns stored in order: a warm-up turn first (the first request hashes
/// the caller's binary and may be spooled), then each turn followed by a
/// spool replay, so a spooled turn is stored before the next one.
fn store_turns(r: &phroned::Running, home: &Path, turns: &[(&str, &str, &str, &str)]) {
    shim_turn(home, "warm", "warm", "--in", "warm-up");
    r.replay_now();
    for (host, session, role_flag, text) in turns {
        shim_turn(home, host, session, role_flag, text);
        r.replay_now();
    }
}

/// R15: success prints exactly one stdout line and exits 0; a second run
/// counts `already` (R13); `--host` and `--session` narrow the run.
#[test]
#[ignore = "pending(owner-run: needs socket bind)"]
fn r15_success_prints_one_line() {
    let h = home();
    let hs = h.path().to_string_lossy().into_owned();
    let r = start(h.path(), Some(sha256_file(Path::new(EXE))));
    store_turns(
        &r,
        h.path(),
        &[
            (
                "cc",
                "s1",
                "--out",
                "I recommend using SQLite for the store.",
            ),
            ("cc", "s1", "--in", "yes"),
            ("cc", "s2", "--out", "I suggest caching the index."),
            ("cc", "s2", "--in", "no"),
            ("kiro", "s3", "--out", "I propose sharding by tenant."),
        ],
    );
    let o = run(&extract_args(&hs, &["--host", "cc", "--session", "s1"]));
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_eq!(
        stdout(&o),
        "extract: 1 sessions, 1 approved, 0 assistant-only, 0 already, 0 waiting\n"
    );
    assert!(o.stderr.is_empty(), "{}", stderr(&o));

    let o = run(&extract_args(&hs, &[]));
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    // The warm-up session has no proposal; it is still a session read.
    assert_eq!(
        stdout(&o),
        "extract: 4 sessions, 0 approved, 1 assistant-only, 1 already, 1 waiting\n"
    );

    let o = run(&extract_args(&hs, &["--host", "kiro"]));
    assert_eq!(
        stdout(&o),
        "extract: 1 sessions, 0 approved, 0 assistant-only, 0 already, 1 waiting\n"
    );
    r.stop();
}

/// R15, R11: a refused call (the daemon expects another shim) prints the
/// reason on stderr and exits 1.
#[test]
#[ignore = "pending(owner-run: needs socket bind)"]
fn r15_refused_call_exits_1() {
    let h = home();
    let hs = h.path().to_string_lossy().into_owned();
    let r = start(h.path(), Some([0xab; 32]));
    let o = run(&extract_args(&hs, &[]));
    assert_failed(&o, "refused");
    assert!(
        stderr(&o).contains("forbidden") || stderr(&o).contains("403"),
        "the reason names the refusal: {}",
        stderr(&o)
    );
    r.stop();
}
