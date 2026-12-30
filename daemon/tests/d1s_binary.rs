//! specs/D1s design §4: the `phroned` binary stops cleanly on SIGTERM and
//! SIGINT (R7, R9). Owner-run: these bind sockets and read the OS keystore
//! (account `d1s-owner-run`), so they are ignored in CI. Run with
//! `cargo test -p phroned --test d1s_binary -- --ignored`.

mod common;

use std::io::Read;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;

const ACCOUNT: &str = "d1s-owner-run";

/// One test at a time: they share the keystore account, and a first
/// `load_or_create` from two processes at once could race.
static SERIAL: Mutex<()> = Mutex::new(());

/// A short home (socket paths must fit `sun_path`, 104 bytes on macOS):
/// `tempfile::Builder` in `std::env::temp_dir()`, as `Fx::bare` does.
fn home_dir() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::Builder::new()
        .prefix("phd1s-")
        .tempdir()
        .expect("temp dir");
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).expect("home");
    (dir, home)
}

/// Start `phroned` on `home` and wait (up to 20 s) until `run/phrone.sock`
/// accepts a connection, as harness/src/sim.rs `spawn` does.
fn start(home: &Path) -> Child {
    let mut c = {
        let _spawn = common::spawn_guard();
        Command::new(env!("CARGO_BIN_EXE_phroned"))
            .arg("--home")
            .arg(home)
            .arg("--keystore-account")
            .arg(ACCOUNT)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn phroned")
    };
    let sock = home.join("run").join("phrone.sock");
    let t0 = Instant::now();
    loop {
        if UnixStream::connect(&sock).is_ok() {
            return c;
        }
        if let Ok(Some(status)) = c.try_wait() {
            panic!(
                "phroned exited at start: {status}; stderr: {}",
                stderr_of(&mut c)
            );
        }
        if t0.elapsed() > Duration::from_secs(20) {
            let _ = c.kill();
            let _ = c.wait();
            panic!(
                "phroned did not answer within 20 s; stderr: {}",
                stderr_of(&mut c)
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn stderr_of(c: &mut Child) -> String {
    let mut s = String::new();
    if let Some(mut e) = c.stderr.take() {
        let _ = e.read_to_string(&mut s);
    }
    s
}

/// Send `sig` and wait (up to 10 s) for the exit; on a timeout, kill the
/// child and fail. Returns the status and all of stderr.
fn signal_and_wait(c: &mut Child, sig: Signal) -> (ExitStatus, String) {
    let pid = Pid::from_raw(i32::try_from(c.id()).expect("pid fits i32"));
    kill(pid, sig).unwrap_or_else(|e| panic!("kill({sig:?}): {e}"));
    let t0 = Instant::now();
    loop {
        match c.try_wait() {
            Ok(Some(status)) => return (status, stderr_of(c)),
            Ok(None) => {}
            Err(e) => panic!("try_wait: {e}"),
        }
        if t0.elapsed() > Duration::from_secs(10) {
            let _ = c.kill();
            let _ = c.wait();
            panic!(
                "phroned did not exit within 10 s of {sig:?}; stderr: {}",
                stderr_of(c)
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Asserts a clean stop: exit 0, the message, no socket file left, and the
/// lock free.
fn assert_clean_stop(home: &Path, status: ExitStatus, stderr: &str, name: &str) {
    assert_eq!(
        status.code(),
        Some(0),
        "exit status {status}; stderr: {stderr}"
    );
    let want = format!("phroned: stopped on {name}");
    assert!(stderr.contains(&want), "stderr lacks {want:?}: {stderr}");
    let run = home.join("run");
    let socks: Vec<PathBuf> = std::fs::read_dir(&run)
        .expect("read run/")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "sock"))
        .collect();
    assert!(socks.is_empty(), "socket files left: {socks:?}");
    let _spawn = common::spawn_guard();
    let lock = std::fs::File::open(run.join("phroned.lock")).expect("open run/phroned.lock");
    lock.try_lock()
        .unwrap_or_else(|e| panic!("run/phroned.lock still locked: {e:?}"));
}

// R9: SIGTERM → clean stop, exit 0, `phroned: stopped on SIGTERM`.
#[test]
#[ignore = "owner-run: needs socket bind and the OS keystore"]
fn d1s_r9_sigterm_stops_cleanly() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (_dir, home) = home_dir();
    let mut c = start(&home);
    let (status, stderr) = signal_and_wait(&mut c, Signal::SIGTERM);
    assert_clean_stop(&home, status, &stderr, "SIGTERM");
}

// R9: SIGINT (Ctrl-C) → clean stop, exit 0, `phroned: stopped on SIGINT`.
#[test]
#[ignore = "owner-run: needs socket bind and the OS keystore"]
fn d1s_r9_sigint_stops_cleanly() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (_dir, home) = home_dir();
    let mut c = start(&home);
    let (status, stderr) = signal_and_wait(&mut c, Signal::SIGINT);
    assert_clean_stop(&home, status, &stderr, "SIGINT");
}

// R7, R9: after a SIGTERM stop, a second start on the same home serves
// (nothing stale to remove: the first stop left no socket file).
#[test]
#[ignore = "owner-run: needs socket bind and the OS keystore"]
fn d1s_r7_restart_after_sigterm_serves() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (_dir, home) = home_dir();
    let mut first = start(&home);
    let (status, stderr) = signal_and_wait(&mut first, Signal::SIGTERM);
    assert_clean_stop(&home, status, &stderr, "SIGTERM");

    let mut second = start(&home);
    let mut s = UnixStream::connect(home.join("run").join("phrone.sock")).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(10)))
        .expect("timeout");
    std::io::Write::write_all(&mut s, &common::request("GET", "/v0/health", &[], None))
        .expect("write");
    let r = common::read_response(&mut s).expect("health response");
    assert_eq!(r.status, 200, "health after restart: {}", r.text());
    drop(s);
    let (status, stderr) = signal_and_wait(&mut second, Signal::SIGTERM);
    assert!(
        stderr.contains("phroned: serving"),
        "second start did not serve: {stderr}"
    );
    assert_clean_stop(&home, status, &stderr, "SIGTERM");
}
