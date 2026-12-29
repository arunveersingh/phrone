//! specs/D2a R16 (`phrone anchor`) and R17 (`phrone anchor verify`), both
//! over `GET /v0/anchor` (decision 074 §2).
//!
//! Written by the test author from the spec only (tests first).
//!
//! Three layers:
//! - a fake API: `phrone_cli::anchor::run_on` on one end of
//!   `UnixStream::pair()`, a thread on the other end that records the
//!   request target and answers with a chosen body;
//! - the real daemon (`Daemon::start_unbound`, `Running::serve_stream`)
//!   behind the same pair, so no bind is needed;
//! - the binary, for usage errors and a daemon that is down; the bound
//!   end-to-end run is owner-run (the sandbox refuses bind):
//!   cargo test -p phrone --test d2a_anchor -- --ignored --test-threads=1
//!
//! Assumed (the spec names the commands, not the library surface):
//! - `phrone_cli::anchor::Command::{Show, Verify { store, seq, fingerprint }}`
//!   and `phrone_cli::anchor::run_on(UnixStream, &Command) -> Report`
//!   (`fixtures::Report { code, out, err }`, as `phrone decisions`).
//! - `phrone anchor` asks `GET /v0/anchor`; `verify` asks
//!   `GET /v0/anchor?store=<id>&seq=<n>` and compares the fingerprint.
//! - The printed log path is the system one,
//!   `/Library/Application Support/Phrone/anchors/anchors.log`.
//! - Each store is on one line with its id, its seq as a word and its
//!   fingerprint; the state appears in the output.
//! - Exit codes for `off` and `unsupported` are not asserted (R16 names
//!   only ok → 0 and missing / error / mismatch → non-zero).
//! - `verify` prints exactly one of `match`, `no match`, `no event` as a
//!   line of its own; an unknown store (404) exits non-zero and never
//!   prints `match`.
//! - Usage errors (missing or non-numeric arguments) exit 2, as the other
//!   subcommands.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command as Proc, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use phrone_cli::anchor::{Command, run_on};
use phrone_cli::fixtures::Report;
use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_phrone");
const LOG_PATH: &str = "/Library/Application Support/Phrone/anchors/anchors.log";
const SA: &str = "st_0193f2a4-7b1c-7d2e-8f3a-0123456789ab";
const SB: &str = "st_0193f2a5-0000-7000-8000-000000000001";
const FP: &str = "3f2a-91bc-0d44-e7a1";

// ---------------------------------------------------------------- fake API

struct Fake {
    target: Arc<Mutex<Option<String>>>,
    server: JoinHandle<()>,
}

/// Answer one request on `s` with `status` and `body`; record the target.
fn fake_api(s: UnixStream, status: u16, body: Value) -> Fake {
    let target = Arc::new(Mutex::new(None));
    let t2 = Arc::clone(&target);
    let server = std::thread::spawn(move || {
        let mut s = s;
        s.set_read_timeout(Some(Duration::from_secs(10)))
            .expect("timeout");
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            match s.read(&mut b) {
                Ok(1) => head.push(b[0]),
                _ => return,
            }
        }
        let text = String::from_utf8_lossy(&head).into_owned();
        let first = text.lines().next().unwrap_or("").to_string();
        let mut parts = first.split(' ');
        let method = parts.next().unwrap_or("").to_string();
        let tgt = parts.next().unwrap_or("").to_string();
        assert_eq!(method, "GET", "read-only route: {first:?}");
        *t2.lock().expect("lock") = Some(tgt);
        let bytes = serde_json::to_vec(&body).expect("json");
        let ctype = if status == 200 {
            "application/json"
        } else {
            "application/problem+json"
        };
        let resp = format!(
            "HTTP/1.1 {status} X\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            bytes.len()
        );
        let _ = s.write_all(resp.as_bytes());
        let _ = s.write_all(&bytes);
    });
    Fake { target, server }
}

fn call(cmd: &Command, status: u16, body: Value) -> (Report, Option<String>) {
    let (c, s) = UnixStream::pair().expect("pair");
    let f = fake_api(s, status, body);
    let r = run_on(c, cmd);
    f.server.join().expect("fake server");
    let t = f.target.lock().expect("lock").clone();
    (r, t)
}

/// A report as text, for failure messages (`Report` has no `Debug`).
fn show(r: &Report) -> String {
    format!("code {} out {:?} err {:?}", r.code, r.out, r.err)
}

fn out_lines(r: &Report) -> Vec<String> {
    r.out
        .iter()
        .flat_map(|l| l.lines().map(str::to_string).collect::<Vec<_>>())
        .collect()
}

fn answer(state: &str) -> Value {
    json!({
        "anchor": {
            "state": state,
            "last_ack_at": "2026-12-24T09:00:00Z",
            "checked": 2, "good": 2, "mismatches": 0, "missing": 0,
            "other_stores": 0, "bad_lines": 0, "problems": [],
        },
        "stores": [
            {"store": SA, "seq": 12, "fingerprint": FP},
            {"store": SB, "seq": 0, "fingerprint": null},
        ],
    })
}

#[test]
fn d2a_r16_anchor_prints_fingerprints_and_exit_codes() {
    let (r, target) = call(&Command::Show, 200, answer("ok"));
    assert_eq!(target.as_deref(), Some("/v0/anchor"));
    assert_eq!(r.code, 0, "state ok exits 0: {}", show(&r));
    let lines = out_lines(&r);
    let a = lines
        .iter()
        .find(|l| l.contains(SA))
        .unwrap_or_else(|| panic!("no line for {SA}: {lines:?}"));
    assert!(a.contains(FP), "fingerprint on the store's line: {a:?}");
    assert!(
        a.split_whitespace().any(|w| w == "12"),
        "head seq on the store's line: {a:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains(SB)),
        "the empty store is listed too: {lines:?}"
    );
    let all = lines.join("\n");
    assert!(all.contains("ok"), "state printed: {all}");
    assert!(all.contains(LOG_PATH), "log path printed: {all}");
}

#[test]
fn d2a_r16_anchor_exit_code_per_state() {
    for st in [
        "missing",
        "error timeout",
        "error store-not-allowed",
        "mismatch",
    ] {
        let (r, _) = call(&Command::Show, 200, answer(st));
        assert_ne!(r.code, 0, "state {st:?} must exit non-zero: {}", show(&r));
        let all = out_lines(&r).join("\n") + &r.err.join("\n");
        assert!(all.contains(st), "state {st:?} shown: {all}");
    }
    let (r, _) = call(&Command::Show, 200, answer("ok"));
    assert_eq!(r.code, 0);
}

#[test]
fn d2a_r16_anchor_refused_call_exits_non_zero() {
    let (r, _) = call(
        &Command::Show,
        403,
        json!({"type": "forbidden", "title": "no"}),
    );
    assert_ne!(r.code, 0);
}

fn verify_cmd(seq: u64, f: &str) -> Command {
    Command::Verify {
        store: SA.to_string(),
        seq,
        fingerprint: f.to_string(),
    }
}

fn has_line(r: &Report, want: &str) -> bool {
    out_lines(r).iter().any(|l| l.trim() == want)
}

#[test]
fn d2a_r17_verify_match_no_match_no_event() {
    // match
    let (r, target) = call(
        &verify_cmd(5, FP),
        200,
        json!({"store": SA, "seq": 5, "fingerprint": FP}),
    );
    assert_eq!(
        target.as_deref(),
        Some(format!("/v0/anchor?store={SA}&seq=5").as_str())
    );
    assert_eq!(r.code, 0, "{}", show(&r));
    assert!(has_line(&r, "match"), "{}", show(&r));

    // no match
    let (r, _) = call(
        &verify_cmd(5, "0000-0000-0000-0000"),
        200,
        json!({"store": SA, "seq": 5, "fingerprint": FP}),
    );
    assert_eq!(r.code, 1, "{}", show(&r));
    assert!(has_line(&r, "no match"), "{}", show(&r));
    assert!(!has_line(&r, "match"), "{}", show(&r));

    // no event
    let (r, target) = call(
        &verify_cmd(77, FP),
        200,
        json!({"store": SA, "seq": 77, "fingerprint": null, "result": "no-event"}),
    );
    assert_eq!(
        target.as_deref(),
        Some(format!("/v0/anchor?store={SA}&seq=77").as_str())
    );
    assert_eq!(r.code, 1, "{}", show(&r));
    assert!(has_line(&r, "no event"), "{}", show(&r));
    assert!(!has_line(&r, "match"), "{}", show(&r));
}

#[test]
fn d2a_r17_verify_unknown_store_never_matches() {
    let (r, _) = call(
        &verify_cmd(1, FP),
        404,
        json!({"type": "not-found", "title": "no such store"}),
    );
    assert_ne!(r.code, 0, "{}", show(&r));
    assert!(!has_line(&r, "match"), "{}", show(&r));
}

// ---------------------------------------------------------------- binary

static SPAWN: Mutex<()> = Mutex::new(());

fn temp_home() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("pxa-")
        .tempdir()
        .expect("temp dir")
}

fn phrone(args: &[&str]) -> Output {
    let _one = SPAWN.lock().unwrap_or_else(|e| e.into_inner());
    let scratch = temp_home();
    Proc::new(EXE)
        .args(args)
        .env_remove("PHRONE_HOME")
        .env("HOME", scratch.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run phrone")
}

#[test]
fn d2a_r17_verify_usage_errors_exit_2() {
    let h = temp_home();
    let hs = h.path().to_str().expect("utf-8");
    for args in [
        vec!["anchor", "verify", "--home", hs],
        vec!["anchor", "verify", SA, "--home", hs],
        vec!["anchor", "verify", SA, "5", "--home", hs],
        vec!["anchor", "verify", SA, "five", FP, "--home", hs],
        vec!["anchor", "verify", SA, "-1", FP, "--home", hs],
    ] {
        let o = phrone(&args);
        assert_eq!(
            o.status.code(),
            Some(2),
            "{args:?}: stdout {:?} stderr {:?}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert!(!o.stderr.is_empty(), "{args:?}: a reason on stderr");
    }
}

#[test]
fn d2a_r16_daemon_down_exits_non_zero() {
    let h = temp_home();
    let hs = h.path().to_str().expect("utf-8");
    let o = phrone(&["anchor", "--home", hs]);
    assert!(
        !matches!(o.status.code(), Some(0)),
        "daemon down: {:?}",
        o.status
    );
    assert!(!o.stderr.is_empty(), "a reason on stderr");
    let o = phrone(&["anchor", "verify", SA, "1", FP, "--home", hs]);
    assert!(!matches!(o.status.code(), Some(0)));
    assert!(
        !String::from_utf8_lossy(&o.stdout)
            .lines()
            .any(|l| l.trim() == "match")
    );
}

// ---------------------------------------------------------------- real daemon

struct ShimPeers {
    shim: PathBuf,
}

impl phroned::PeerSource for ShimPeers {
    fn peer(&self, _s: &UnixStream) -> std::io::Result<phroned::Peer> {
        Ok(phroned::Peer {
            uid: nix::unistd::getuid().as_raw(),
            pid: 4242,
        })
    }
    fn exe(&self, pid: u32) -> std::io::Result<PathBuf> {
        if pid == 4242 {
            Ok(self.shim.clone())
        } else {
            Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no pid"))
        }
    }
}

/// Acknowledges every anchor and appends it to `log`, as the helper would.
struct OkLink {
    log: PathBuf,
}

impl phroned::anchor::AnchorLink for OkLink {
    fn send(&self, line: &str) -> Result<(), phroned::anchor::LinkError> {
        let f: Vec<&str> = line.trim_end().split(' ').collect();
        // `anchor v1 <store> <seq> <head>` or, since specs/D2d R2,
        // `anchor v2 <role> <store> <seq> <head>`: the log line drops the
        // verb and version, as the helper writes it.
        if f.len() == 5 || f.len() == 6 {
            let mut o = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.log)
                .map_err(|e| phroned::anchor::LinkError::Io(e.to_string()))?;
            let _ = writeln!(o, "{} {}", 1_766_000_000u64, f[2..].join(" "));
        }
        Ok(())
    }
}

struct Live {
    _dir: tempfile::TempDir,
    home: PathBuf,
    running: Option<Arc<phroned::Running>>,
}

impl Live {
    fn start() -> Live {
        let dir = temp_home();
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).expect("home");
        let shim = dir.path().join("phrone-shim");
        std::fs::write(&shim, b"#!a genuine shim\n").expect("shim");
        let hash = phroned::peer::ExeHasher::new()
            .hash(&shim)
            .expect("hash shim");
        let log = dir.path().join("anchors.log");
        let cfg = phroned::Config {
            home: home.clone(),
            master: Box::new(phrone_core::keys::testing::FixedMasterKey([7; 32])),
            peers: Box::new(ShimPeers { shim }),
            expected_shim: Some(hash),
            cap: 200,
            // Implementer's fix: the daemon starts empty, so a turn written
            // after the start is anchored at the next interval (R11); an
            // hour never came within the test's 60 s wait.
            anchor: Some(phroned::anchor::AnchorConfig {
                link: Box::new(OkLink { log: log.clone() }),
                log,
                interval: Duration::from_millis(50),
            }),
        };
        let r = phroned::Daemon::start_unbound(cfg).unwrap_or_else(|e| panic!("start: {e:?}"));
        Live {
            _dir: dir,
            home,
            running: Some(Arc::new(r)),
        }
    }

    fn pair(&self) -> UnixStream {
        let (c, s) = UnixStream::pair().expect("pair");
        c.set_read_timeout(Some(Duration::from_secs(20)))
            .expect("timeout");
        let r = Arc::clone(self.running.as_ref().expect("running"));
        std::thread::spawn(move || r.serve_stream(s));
        c
    }

    /// `POST /v0/turns`; panics unless 201.
    fn turn(&self, id: &str) {
        let mut c = self.pair();
        let body = serde_json::to_vec(&json!({
            "turn_id": id, "host": "cc", "session_id": "s1",
            "project": "/work/p1", "role": "owner", "text": "x",
        }))
        .expect("json");
        let head = format!(
            "POST /v0/turns HTTP/1.1\r\nHost: phrone\r\nPhrone-Seq: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        c.write_all(head.as_bytes()).expect("write");
        c.write_all(&body).expect("write");
        let mut got = Vec::new();
        let mut b = [0u8; 1];
        while !got.ends_with(b"\r\n") {
            assert_eq!(c.read(&mut b).expect("read"), 1, "closed early");
            got.push(b[0]);
        }
        let status = String::from_utf8_lossy(&got).into_owned();
        assert!(status.starts_with("HTTP/1.1 201"), "turn refused: {status}");
    }

    fn turns_head(&self, seq: u64) -> (String, [u8; 32]) {
        let s = phrone_core::store::Store::open(&self.home.join("turns.db")).expect("open turns");
        (
            s.store_id().expect("id"),
            s.hash_at(seq).expect("hash_at").expect("event"),
        )
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        if let Some(r) = self.running.take() {
            let until = Instant::now() + Duration::from_secs(10);
            let mut r = r;
            loop {
                match Arc::try_unwrap(r) {
                    Ok(x) => {
                        x.stop();
                        break;
                    }
                    Err(back) if Instant::now() < until => {
                        r = back;
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => break,
                }
            }
        }
    }
}

fn fingerprint(h: &[u8; 32]) -> String {
    let x: String = h[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}", &x[0..4], &x[4..8], &x[8..12], &x[12..16])
}

#[test]
fn d2a_r17_verify_against_the_real_daemon() {
    let live = Live::start();
    live.turn("v1");
    live.turn("v2");
    let (tid, h2) = live.turns_head(2);
    let good = fingerprint(&h2);
    let cmd = |seq: u64, f: &str| Command::Verify {
        store: tid.clone(),
        seq,
        fingerprint: f.to_string(),
    };
    let r = run_on(live.pair(), &cmd(2, &good));
    assert_eq!(r.code, 0, "{}", show(&r));
    assert!(has_line(&r, "match"), "{}", show(&r));
    let (_, h1) = live.turns_head(1);
    let r = run_on(live.pair(), &cmd(2, &fingerprint(&h1)));
    assert_eq!(r.code, 1, "{}", show(&r));
    assert!(has_line(&r, "no match"), "{}", show(&r));
    let r = run_on(live.pair(), &cmd(3, &good));
    assert_eq!(r.code, 1, "{}", show(&r));
    assert!(has_line(&r, "no event"), "{}", show(&r));
}

#[cfg(target_os = "macos")]
#[test]
fn d2a_r16_anchor_against_the_real_daemon() {
    let live = Live::start();
    live.turn("a1");
    let (tid, h1) = live.turns_head(1);
    let until = Instant::now() + Duration::from_secs(60);
    let r = loop {
        let r = run_on(live.pair(), &Command::Show);
        if r.code == 0 || Instant::now() > until {
            break r;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(r.code, 0, "state ok once anchored: {}", show(&r));
    let lines = out_lines(&r);
    let line = lines
        .iter()
        .find(|l| l.contains(&tid))
        .unwrap_or_else(|| panic!("no line for turns.db: {lines:?}"));
    assert!(line.contains(&fingerprint(&h1)), "{line:?}");
}

/// A bound daemon, the real `phrone` binary as the verified shim.
#[test]
#[ignore = "pending(owner-run: needs socket bind)"]
fn d2a_r16_r17_owner_run_binary_end_to_end() {
    let dir = temp_home();
    let home = dir.path().join("h");
    std::fs::create_dir_all(&home).expect("home");
    let hs = home.to_str().expect("utf-8");
    let log = dir.path().join("anchors.log");
    let hash = phroned::peer::ExeHasher::new()
        .hash(Path::new(EXE))
        .expect("hash phrone");
    let cfg = phroned::Config {
        home: home.clone(),
        master: Box::new(phrone_core::keys::testing::FixedMasterKey([7; 32])),
        peers: Box::new(phroned::peer::OsPeerSource),
        expected_shim: Some(hash),
        cap: 200,
        anchor: Some(phroned::anchor::AnchorConfig {
            link: Box::new(OkLink { log: log.clone() }),
            log,
            interval: Duration::from_secs(3600),
        }),
    };
    let running = phroned::Daemon::start(cfg).unwrap_or_else(|e| panic!("start: {e:?}"));
    let o = phrone(&["anchor", "--home", hs]);
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(out.contains(LOG_PATH), "{out}");
    let gid = phrone_core::store::Store::open(&home.join("global.db"))
        .expect("open global")
        .store_id()
        .expect("id");
    let o = phrone(&["anchor", "verify", &gid, "1", FP, "--home", hs]);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&o.stdout)
            .lines()
            .any(|l| l.trim() == "no event")
    );
    running.stop();
}
