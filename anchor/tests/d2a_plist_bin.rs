//! specs/D2a R6, R7, R18 (helper binary, no root): the launchd plist, the
//! `--print-plist` mode, and refusing to serve without root (or off macOS).
//!
//! Written by the test author from the spec only (tests first).
//!
//! Assumed (the spec leaves these open):
//! - The serving arguments are `--owner-uid <N> --socket <path> --log
//!   <path>` (R7 says the plist carries "the arguments for the owner uid,
//!   the socket and the log"; only `--owner-uid` is named).
//! - The uid appears in the plist as its decimal string; the program path
//!   appears either as `Program` or as the first `ProgramArguments` string
//!   (only "contains the path" is asserted).
//! - `--print-plist` prints exactly `render(uid)` (a trailing newline
//!   difference is allowed).
//! - Off macOS, serving refuses with "macOS only for now" whether or not
//!   the process is root (platform first).

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use anchor::plist::render;

const EXE: &str = env!("CARGO_BIN_EXE_phrone-anchord");

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pha-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("temp dir");
    d
}

fn run(args: &[&str], cwd: &std::path::Path) -> Output {
    Command::new(EXE)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run phrone-anchord")
}

/// `<key>name</key>` followed (after whitespace) by `<true/>`.
fn key_is_true(plist: &str, key: &str) -> bool {
    let k = format!("<key>{key}</key>");
    plist
        .find(&k)
        .map(|i| plist[i + k.len()..].trim_start().starts_with("<true/>"))
        .unwrap_or(false)
}

#[test]
fn d2a_r7_plist_renders_label_paths_and_uid() {
    let p = render(4321);
    assert!(p.trim_start().starts_with("<?xml"), "{p}");
    assert!(p.contains("<plist version=\"1.0\">"), "{p}");
    let label = "<key>Label</key>";
    let i = p.find(label).unwrap_or_else(|| panic!("no Label in {p}"));
    assert!(
        p[i + label.len()..]
            .trim_start()
            .starts_with("<string>dev.phrone.anchor</string>"),
        "label must be dev.phrone.anchor: {p}"
    );
    for needle in [
        "/Library/PrivilegedHelperTools/phrone-anchord",
        "/var/run/phrone-anchor.sock",
        "/Library/Application Support/Phrone/anchors/anchors.log",
        "<key>ProgramArguments</key>",
        "<string>4321</string>",
    ] {
        assert!(p.contains(needle), "plist lacks {needle:?}:\n{p}");
    }
    assert!(key_is_true(&p, "RunAtLoad"), "RunAtLoad true:\n{p}");
    assert!(key_is_true(&p, "KeepAlive"), "KeepAlive true:\n{p}");
}

#[test]
fn d2a_r7_plist_carries_the_given_uid_only() {
    let a = render(501);
    let b = render(1_000_042);
    assert!(a.contains("<string>501</string>"));
    assert!(!a.contains("1000042"));
    assert!(b.contains("<string>1000042</string>"));
    assert!(!b.contains("<string>501</string>"));
    assert_eq!(
        a.replace("<string>501</string>", "<string>UID</string>"),
        b.replace("<string>1000042</string>", "<string>UID</string>"),
        "only the uid differs"
    );
}

#[test]
fn d2a_r7_print_plist_needs_no_root() {
    let cwd = temp_dir("plist");
    let o = run(&["--print-plist", "--owner-uid", "501"], &cwd);
    assert_eq!(
        o.status.code(),
        Some(0),
        "stderr {}",
        String::from_utf8_lossy(&o.stderr)
    );
    let out = String::from_utf8(o.stdout).expect("utf-8");
    assert_eq!(out.trim_end(), render(501).trim_end());
    assert_eq!(
        std::fs::read_dir(&cwd).expect("read cwd").count(),
        0,
        "R7: --print-plist writes nothing"
    );
    std::fs::remove_dir_all(&cwd).ok();
}

#[cfg(target_os = "macos")]
#[test]
fn d2a_r6_serve_refuses_without_root() {
    if nix::unistd::geteuid().is_root() {
        eprintln!("skipped: running as root (owner-run covers serving)");
        return;
    }
    let cwd = temp_dir("noroot");
    let sock = cwd.join("a.sock");
    let log = cwd.join("anchors").join("anchors.log");
    let o = run(
        &[
            "--owner-uid",
            "501",
            "--socket",
            sock.to_str().expect("utf-8"),
            "--log",
            log.to_str().expect("utf-8"),
        ],
        &cwd,
    );
    assert_ne!(o.status.code(), Some(0), "R6: must exit non-zero");
    let err = String::from_utf8_lossy(&o.stderr).to_lowercase();
    assert!(err.contains("root"), "R6: say why (root); stderr {err:?}");
    assert!(!sock.exists(), "R6: nothing bound");
    assert!(!log.exists(), "R6: no log created");
    assert!(
        !cwd.join("anchors").exists(),
        "R6: no log directory created"
    );
    std::fs::remove_dir_all(&cwd).ok();
}

#[cfg(not(target_os = "macos"))]
#[test]
fn d2a_r18_serve_is_macos_only() {
    let cwd = temp_dir("notmac");
    let sock = cwd.join("a.sock");
    let log = cwd.join("anchors.log");
    let o = run(
        &[
            "--owner-uid",
            "501",
            "--socket",
            sock.to_str().expect("utf-8"),
            "--log",
            log.to_str().expect("utf-8"),
        ],
        &cwd,
    );
    assert_ne!(o.status.code(), Some(0));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("macOS only for now"), "stderr {err:?}");
    assert!(!sock.exists());
    assert!(!log.exists());
    std::fs::remove_dir_all(&cwd).ok();
}
