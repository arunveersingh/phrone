//! D2a review fixes, daemon side (regression tests written before the
//! fixes): L1 — a mismatch stays until the daemon restarts (R13), even if
//! the log or the store changes back; L2 — one store's refusal is not
//! hidden by another store's acknowledgement; M1 — the daemon reports a log
//! that its helper says is not protected.

#![cfg(target_os = "macos")]

mod common;
mod d2a_support;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use d2a_support::*;
use phroned::anchor::{AnchorConfig, AnchorLink, LinkError};

const FAST: Duration = Duration::from_millis(50);

/// Acknowledges every line except those naming `refuse`, and answers
/// `log_protected` with `protection`.
struct PickyLink {
    refuse: Option<String>,
    protection: Result<(), String>,
    sent: Arc<Mutex<Vec<String>>>,
}

impl AnchorLink for PickyLink {
    fn send(&self, line: &str) -> Result<(), LinkError> {
        self.sent.lock().expect("lock").push(line.to_string());
        match &self.refuse {
            Some(id) if line.contains(id.as_str()) => {
                Err(LinkError::Refused("not-this-one".into()))
            }
            _ => Ok(()),
        }
    }
    fn log_protected(&self, _log: &Path) -> Result<(), String> {
        self.protection.clone()
    }
}

fn picky(a: &AFx, refuse: Option<String>, protection: Result<(), String>) -> AnchorConfig {
    AnchorConfig {
        link: Box::new(PickyLink {
            refuse,
            protection,
            sent: Arc::new(Mutex::new(Vec::new())),
        }),
        log: a.log.clone(),
        interval: FAST,
    }
}

fn write_log(log: &PathBuf, lines: &[String]) {
    std::fs::create_dir_all(log.parent().expect("dir")).expect("dir");
    std::fs::write(log, lines.concat()).expect("write log");
}

#[test]
fn d2a_l1_mismatch_stays_until_restart() {
    let mut a = AFx::bare(FAST);
    a.start_with(None);
    a.turns("latch", 2);
    let tid = a.store_id(&a.turns_db());
    a.stop();
    let (seq, head) = last_head(&a.turns_db());
    write_log(&a.log, &[entry(10, &tid, seq, &hex(&head))]);
    a.helper.set_mode(Mode::OkNoLog);
    a.start();
    a.wait_anchor("ok", |v| state(v) == "ok");
    // A forged entry: mismatch.
    append_log(&a.log, &[entry(11, &tid, 1, &hex(&sha256(b"forged")))]);
    a.wait_anchor("mismatch", |v| state(v) == "mismatch");
    // The forged line disappears (a test log can be rewritten; the real one
    // cannot): the alarm must not clear before a restart.
    write_log(&a.log, &[entry(10, &tid, seq, &hex(&head))]);
    std::thread::sleep(FAST * 12);
    let an = a.anchor();
    assert_eq!(state(&an), "mismatch", "R13: stays until restart: {an}");
    assert!(
        problems(&an)
            .iter()
            .any(|p| p["seq"] == 1 && p["time"] == 11),
        "the first problem is still shown: {an}"
    );
    // After a restart on a clean log: ok.
    a.restart();
    a.wait_anchor("ok after restart", |v| state(v) == "ok");
}

#[test]
fn d2a_l2_one_refused_store_is_not_hidden_by_another_ack() {
    let mut a = AFx::bare(FAST);
    a.start_with(None);
    a.turns("l2", 1);
    a.stop();
    let proj = project_db(&a.fx, "p1", 2);
    // Learn the project's id with anchoring off.
    a.start_with(None);
    let pid = a.store_id(&proj);
    a.stop();
    let cfg = picky(&a, Some(pid.clone()), Ok(()));
    a.start_with(Some(cfg));
    let an = a.wait_anchor("a round finished", |v| state(v) != "missing");
    let s = state(&an);
    assert!(
        s.starts_with("error") && s.contains("not-this-one"),
        "L2: the refusal for {pid} must show, got {s:?}"
    );
    // It stays an error at later rounds (the refused head is retried).
    std::thread::sleep(FAST * 10);
    assert!(state(&a.anchor()).starts_with("error"));
}

#[test]
fn d2a_m1_unprotected_log_is_an_error() {
    let mut a = AFx::bare(FAST);
    a.start_with(None);
    a.turns("m1", 1);
    let tid = a.store_id(&a.turns_db());
    a.stop();
    let (seq, head) = last_head(&a.turns_db());
    write_log(&a.log, &[entry(10, &tid, seq, &hex(&head))]);
    let cfg = picky(&a, None, Err("not owned by root".into()));
    a.start_with(Some(cfg));
    let an = a.wait_anchor("a round finished", |v| state(v) != "missing");
    let s = state(&an);
    assert!(
        s.starts_with("error") && s.contains("not protected") && s.contains("not owned by root"),
        "M1: an unprotected log is not trusted: {s:?}"
    );
}

#[test]
fn d2a_m1_log_protection_of_a_user_file_fails() {
    let d = tempfile::tempdir().expect("temp");
    let p = d.path().join("anchors.log");
    std::fs::write(&p, b"").expect("seed");
    let e = phroned::anchor::log_protection(&p).expect_err("a user-owned log is not protected");
    assert!(e.contains("root"), "{e}");
    assert!(phroned::anchor::log_protection(&d.path().join("none")).is_err());
}
