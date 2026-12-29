//! specs/D2a R1, R3, R5, R7, R8, R9: checks against the helper the owner
//! installed with `sudo scripts/anchor-helper.sh install`. They need the
//! real launchd daemon, root-owned files and a bound socket, so they are
//! owner-run (specs/D2a/owner-run.md), run as the owner (not root):
//!
//!   cargo test -p phrone-anchor --test d2a_owner_run -- --ignored --test-threads=1
//!
//! Written by the test author from the spec only (tests first).
//!
//! Note: `d2a_r1_owner_run_real_helper_appends_and_owner_cannot_rewrite`
//! appends one entry for the made-up store `TEST_STORE` to the real,
//! never-cleaned log. No daemon ever opens that store, so the daemon
//! counts it under `other_stores` (R14) and never flags it.

use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const HELPER: &str = "/Library/PrivilegedHelperTools/phrone-anchord";
const PLIST: &str = "/Library/LaunchDaemons/dev.phrone.anchor.plist";
const SOCKET: &str = "/var/run/phrone-anchor.sock";
const LOG_DIR: &str = "/Library/Application Support/Phrone/anchors";
const LOG: &str = "/Library/Application Support/Phrone/anchors/anchors.log";
const TEST_STORE: &str = "st_00000000-0000-7000-8000-0000000d2a00";

fn own_uid() -> u32 {
    nix::unistd::getuid().as_raw()
}

fn assert_root_wheel(path: &str, mode: u32) {
    let m = std::fs::metadata(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    assert_eq!(m.uid(), 0, "{path} owner");
    assert_eq!(m.gid(), 0, "{path} group (wheel)");
    assert_eq!(
        m.mode() & 0o7777,
        mode,
        "{path} mode {:o}",
        m.mode() & 0o7777
    );
}

#[test]
#[ignore = "pending(owner-run: after `sudo scripts/anchor-helper.sh install`; checks root-owned files, the flag and the socket)"]
fn d2a_r9_owner_run_installed_files_and_modes() {
    assert!(
        !nix::unistd::geteuid().is_root(),
        "run as the owner, not root"
    );
    assert_root_wheel(HELPER, 0o755);
    assert_root_wheel(PLIST, 0o644);
    assert_root_wheel(LOG_DIR, 0o755);
    assert_root_wheel(LOG, 0o644);
    assert!(
        phrone_sys::has_system_append_only(Path::new(LOG)).expect("flags of the log"),
        "R5: the log has the system append-only flag"
    );
    let plist = std::fs::read_to_string(PLIST).expect("read plist");
    assert_eq!(
        plist.trim_end(),
        anchor::plist::render(own_uid()).trim_end(),
        "R9: the installed plist is R7's for the owner"
    );
    let s = std::fs::metadata(SOCKET).expect("R8: socket exists");
    assert_eq!(s.uid(), own_uid(), "R8: socket owned by the owner");
    assert_eq!(s.mode() & 0o777, 0o600, "R8: socket mode");
}

#[test]
#[ignore = "pending(owner-run: needs the installed helper; appends one test entry to the real log)"]
fn d2a_r1_owner_run_real_helper_appends_and_owner_cannot_rewrite() {
    let before = std::fs::read_to_string(LOG).expect("the log is world-readable");
    let head = [0x5au8; 32];
    // specs/D2d: a project role no real project has, so the owner's daemon
    // never reads this test entry as a replaced `global` or `turns`.
    let role = phrone_core::anchor::role_of_project("/phrone-owner-run-test/.phrone/phrone.db");
    let line = phrone_core::anchor::request_line(&role, TEST_STORE, 1, &head);
    let mut c = UnixStream::connect(SOCKET).expect("connect to the helper");
    c.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let t0 = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    c.write_all(line.as_bytes()).expect("send");
    let mut reply = String::new();
    c.read_to_string(&mut reply).expect("reply");
    assert_eq!(reply, "ok\n");
    let after = std::fs::read_to_string(LOG).expect("read log");
    assert!(after.starts_with(&before), "R4: earlier lines unchanged");
    let added = &after[before.len()..];
    let fields: Vec<&str> = added.trim_end().split(' ').collect();
    assert_eq!(
        added.matches('\n').count(),
        1,
        "exactly one line: {added:?}"
    );
    // specs/D2d R2: a v2 request is written as a 5-field line.
    assert_eq!(fields.len(), 5, "{added:?}");
    let t: u64 = fields[0].parse().expect("unix seconds");
    assert!(t + 5 >= t0 && t <= t0 + 60, "helper time {t}, now {t0}");
    assert_eq!(fields[1], role);
    assert_eq!(fields[2], TEST_STORE);
    assert_eq!(fields[3], "1");
    assert_eq!(fields[4], "5a".repeat(32));

    // The owner (and so a same-user agent) cannot change the log.
    assert!(
        std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(LOG)
            .is_err(),
        "owner opened the log for truncation"
    );
    assert!(
        std::fs::OpenOptions::new().append(true).open(LOG).is_err(),
        "owner opened the log for append"
    );
    assert!(std::fs::remove_file(LOG).is_err(), "owner removed the log");
    assert!(
        std::fs::rename(LOG, format!("{LOG}.moved")).is_err(),
        "owner renamed the log"
    );
}
