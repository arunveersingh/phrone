//! D2a review fixes (regression tests written before the fixes):
//! H2 — the helper must start when the log already has the append-only
//! flag (chmod/chown on such a file fail with EPERM, even for root);
//! M1 — root must not follow a symlink or a hard link in the log path, and
//! every directory on the way must be safe.
//!
//! The user flag `uappnd` stands in for the system flag `sappnd` here: the
//! kernel refuses a mode or owner change for either (no root needed).

#![cfg(target_os = "macos")]

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anchor::log::{ensure_dirs, open_log};

fn temp_dir(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let d = std::env::temp_dir().join(format!(
        "pha-rev-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("temp dir");
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    d
}

fn chflags(flag: &str, p: &Path) {
    let st = Command::new("chflags")
        .arg(flag)
        .arg(p)
        .status()
        .expect("chflags");
    assert!(st.success(), "chflags {flag}");
}

fn cleanup(d: &Path, flagged: &[&Path]) {
    for f in flagged {
        let _ = Command::new("chflags").arg("nouappnd").arg(f).status();
    }
    let _ = std::fs::remove_dir_all(d);
}

fn me() -> u32 {
    nix::unistd::geteuid().as_raw()
}

#[test]
fn d2a_h2_open_log_on_an_already_flagged_log_appends() {
    let d = temp_dir("h2");
    let p = d.join("anchors.log");
    std::fs::write(&p, b"one\n").expect("seed");
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).expect("chmod");
    chflags("uappnd", &p);
    let mut f = open_log(&p, None).expect("H2: a flagged log with the right mode opens");
    f.write_all(b"two\n").expect("append");
    drop(f);
    assert_eq!(std::fs::read_to_string(&p).expect("read"), "one\ntwo\n");
    cleanup(&d, &[&p]);
}

#[test]
fn d2a_h2_open_append_on_an_already_flagged_log_appends() {
    let d = temp_dir("h2b");
    let p = d.join("anchors.log");
    std::fs::write(&p, b"").expect("seed");
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).expect("chmod");
    chflags("uappnd", &p);
    assert!(
        anchor::log::open_append(&p).is_ok(),
        "H2: open_append must not chmod a flagged log"
    );
    cleanup(&d, &[&p]);
}

#[test]
fn d2a_h2_flagged_log_with_a_wrong_mode_is_refused() {
    let d = temp_dir("h2c");
    let p = d.join("anchors.log");
    std::fs::write(&p, b"").expect("seed");
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    chflags("uappnd", &p);
    assert!(
        open_log(&p, None).is_err(),
        "a flagged log whose mode cannot be fixed is refused, not served"
    );
    cleanup(&d, &[&p]);
}

#[test]
fn d2a_m1_open_log_refuses_a_symlink() {
    let d = temp_dir("m1s");
    let target = d.join("victim");
    std::fs::write(&target, b"precious\n").expect("seed");
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    let p = d.join("anchors.log");
    std::os::unix::fs::symlink(&target, &p).expect("symlink");
    assert!(open_log(&p, None).is_err(), "M1: never follow a symlink");
    assert_eq!(
        std::fs::read_to_string(&target).expect("read"),
        "precious\n"
    );
    let mode = std::fs::metadata(&target)
        .expect("meta")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "M1: the target's mode is not changed");
    cleanup(&d, &[]);
}

#[test]
fn d2a_m1_open_log_refuses_a_hard_link() {
    let d = temp_dir("m1h");
    let target = d.join("victim");
    std::fs::write(&target, b"precious\n").expect("seed");
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    let p = d.join("anchors.log");
    std::fs::hard_link(&target, &p).expect("hard link");
    assert!(
        open_log(&p, None).is_err(),
        "M1: never a file with two links"
    );
    assert_eq!(
        std::fs::read_to_string(&target).expect("read"),
        "precious\n"
    );
    let mode = std::fs::metadata(&target)
        .expect("meta")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "M1: the linked file's mode is not changed");
    cleanup(&d, &[]);
}

#[test]
fn d2a_m1_open_log_creates_0644() {
    let d = temp_dir("m1c");
    let p = d.join("anchors.log");
    open_log(&p, None).expect("created");
    let mode = std::fs::metadata(&p).expect("meta").permissions().mode() & 0o777;
    assert_eq!(mode, 0o644);
    cleanup(&d, &[]);
}

#[test]
fn d2a_m1_ensure_dirs_creates_the_chain_0755() {
    let base = temp_dir("m1d");
    let dir = base.join("Phrone").join("anchors");
    ensure_dirs(&base, &dir, me()).expect("created");
    for p in [base.join("Phrone"), dir.clone()] {
        let m = std::fs::symlink_metadata(&p).expect("meta");
        assert!(m.is_dir());
        assert_eq!(m.permissions().mode() & 0o777, 0o755, "{}", p.display());
    }
    ensure_dirs(&base, &dir, me()).expect("idempotent");
    cleanup(&base, &[]);
}

#[test]
fn d2a_m1_ensure_dirs_refuses_a_symlinked_directory() {
    let base = temp_dir("m1e");
    let elsewhere = temp_dir("m1e-target");
    std::os::unix::fs::symlink(&elsewhere, base.join("Phrone")).expect("symlink");
    assert!(
        ensure_dirs(&base, &base.join("Phrone").join("anchors"), me()).is_err(),
        "M1: a symlink on the way is refused"
    );
    assert!(
        !elsewhere.join("anchors").exists(),
        "nothing created through it"
    );
    cleanup(&base, &[]);
    cleanup(&elsewhere, &[]);
}

#[test]
fn d2a_m1_ensure_dirs_refuses_a_writable_directory() {
    let base = temp_dir("m1w");
    let ph = base.join("Phrone");
    std::fs::create_dir(&ph).expect("mkdir");
    std::fs::set_permissions(&ph, std::fs::Permissions::from_mode(0o777)).expect("chmod");
    assert!(
        ensure_dirs(&base, &ph.join("anchors"), me()).is_err(),
        "M1: a group- or other-writable directory on the way is refused"
    );
    cleanup(&base, &[]);
}

#[test]
fn d2a_m1_ensure_dirs_refuses_a_directory_of_another_owner() {
    let base = temp_dir("m1o");
    // The base belongs to this user; asking for root ownership fails.
    if me() == 0 {
        cleanup(&base, &[]);
        return;
    }
    assert!(ensure_dirs(&base, &base.join("x"), 0).is_err());
    cleanup(&base, &[]);
}
