//! specs/D1 design "Dependencies" (decision 052, Q1): `phrone_sys::exe_path`
//! covers the own pid, a dead pid and pid 0. Serves R9 (the caller's binary).

use std::path::{Path, PathBuf};

fn canon(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|e| panic!("canonicalize {}: {e}", p.display()))
}

#[test]
fn own_pid_gives_this_test_binary() {
    let got = phrone_sys::exe_path(std::process::id()).expect("exe_path of own pid");
    let want = std::env::current_exe().expect("current_exe");
    assert_eq!(canon(&got), canon(&want));
}

#[test]
fn dead_pid_is_an_error() {
    // A child that has exited and been reaped: its pid no longer exists.
    // (Pid reuse in the instant between `wait` and the call is possible in
    // principle but would need the whole pid space to wrap.)
    let exe = std::env::current_exe().expect("current_exe");
    let mut child = std::process::Command::new(exe)
        .arg("--list")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn a child");
    let pid = child.id();
    child.wait().expect("wait for the child");
    let r = phrone_sys::exe_path(pid);
    assert!(r.is_err(), "exe_path of dead pid {pid} gave {r:?}");
}

#[test]
fn pid_zero_is_an_error() {
    let r = phrone_sys::exe_path(0);
    assert!(r.is_err(), "exe_path(0) gave {r:?}");
}
