//! specs/D2a R5, design §1.2: `phrone_sys::set_system_append_only` and
//! `has_system_append_only` (the system flag `SF_APPEND`, `chflags sappnd`).
//!
//! Written by the test author from the spec only (tests first).
//!
//! Without root only the refusals and the reading side can be tested; the
//! root case is owner-run (specs/D2a/owner-run.md), as root, from the built
//! test binary so that no root-owned file lands in `target/`:
//!
//!   cargo test -p phrone-sys --test d2a_append_only --no-run
//!   sudo target/debug/deps/d2a_append_only-<hash> --ignored --test-threads=1
//!
//! Assumed: `has_system_append_only` reads only the system flag, so the
//! user flag `uappnd` (which the owner can set without root) reads false.

use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;

fn temp_file(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("phs-d2a-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("temp dir");
    let f = d.join("anchors.log");
    std::fs::write(&f, b"line\n").expect("seed");
    f
}

fn cleanup(f: &Path) {
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("chflags").arg("nouappnd").arg(f).status();
    }
    if let Some(d) = f.parent() {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[cfg(target_os = "macos")]
fn is_root() -> bool {
    use std::os::unix::fs::MetadataExt;
    let p = temp_file("whoami");
    let uid = std::fs::metadata(&p).expect("meta").uid();
    cleanup(&p);
    uid == 0
}

#[cfg(target_os = "macos")]
#[test]
fn d2a_r5_append_only_flag_refused_without_root() {
    if is_root() {
        eprintln!("skipped: running as root (the owner-run test covers it)");
        return;
    }
    let f = temp_file("noroot");
    assert!(
        phrone_sys::set_system_append_only(&f).is_err(),
        "R5: setting the system flag must fail without root"
    );
    assert!(
        !phrone_sys::has_system_append_only(&f).expect("flags readable"),
        "the flag must not be set after a refused call"
    );
    // The file is unchanged and still writable by its owner.
    std::fs::write(&f, b"rewritten\n").expect("still a plain file");
    cleanup(&f);
}

#[cfg(target_os = "macos")]
#[test]
fn d2a_r5_has_flag_is_false_for_a_plain_file() {
    let f = temp_file("plain");
    assert!(!phrone_sys::has_system_append_only(&f).expect("flags"));
    cleanup(&f);
}

#[cfg(target_os = "macos")]
#[test]
fn d2a_r5_has_flag_ignores_the_user_append_flag() {
    let f = temp_file("uappnd");
    let st = Command::new("chflags")
        .arg("uappnd")
        .arg(&f)
        .status()
        .expect("run chflags");
    assert!(st.success(), "chflags uappnd on an own file");
    assert!(
        !phrone_sys::has_system_append_only(&f).expect("flags"),
        "uappnd (user flag) is not the system flag"
    );
    cleanup(&f);
}

#[test]
fn d2a_r5_missing_path_is_an_error() {
    let p = std::env::temp_dir().join(format!("phs-d2a-none-{}/nope.log", std::process::id()));
    assert!(phrone_sys::set_system_append_only(&p).is_err());
    assert!(phrone_sys::has_system_append_only(&p).is_err());
}

#[cfg(not(target_os = "macos"))]
#[test]
fn d2a_r18_set_flag_is_unsupported_off_macos() {
    let f = temp_file("notmac");
    let e = phrone_sys::set_system_append_only(&f).expect_err("not macOS");
    assert_eq!(e.kind(), std::io::ErrorKind::Unsupported);
    cleanup(&f);
}

/// `ls -lO` flags column of `f` (macOS).
#[cfg(target_os = "macos")]
fn ls_flags(f: &Path) -> String {
    let o = Command::new("ls")
        .arg("-lO")
        .arg(f)
        .output()
        .expect("ls -lO");
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "pending(owner-run: run the test binary with sudo; sets and clears sappnd on a temp file)"]
fn d2a_r5_owner_run_root_sets_flag_keeps_other_flags_and_blocks_rewrite() {
    assert!(is_root(), "run this test as root (see the file header)");
    let f = temp_file("root");
    assert!(
        Command::new("chflags")
            .arg("uappnd")
            .arg(&f)
            .status()
            .expect("chflags")
            .success()
    );
    phrone_sys::set_system_append_only(&f).expect("root sets the system flag");
    assert!(phrone_sys::has_system_append_only(&f).expect("flags"));
    let flags = ls_flags(&f);
    assert!(flags.contains("sappnd"), "{flags}");
    assert!(flags.contains("uappnd"), "earlier flags kept: {flags}");
    // Append works, even for root; truncation and rewrite do not.
    {
        use std::io::Write;
        let mut a = std::fs::OpenOptions::new()
            .append(true)
            .open(&f)
            .expect("append is allowed");
        a.write_all(b"more\n").expect("append");
    }
    assert!(
        std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&f)
            .is_err(),
        "truncation must fail with sappnd"
    );
    assert!(
        std::fs::OpenOptions::new().write(true).open(&f).is_err(),
        "a non-append write open must fail with sappnd"
    );
    assert_eq!(std::fs::read_to_string(&f).expect("read"), "line\nmore\n");
    // Calling it again is harmless.
    phrone_sys::set_system_append_only(&f).expect("idempotent");
    let _ = Command::new("chflags")
        .arg("nosappnd,nouappnd")
        .arg(&f)
        .status();
    cleanup(&f);
}
