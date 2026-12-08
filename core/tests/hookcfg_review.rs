//! specs/D3 review M1 (R14, R15): the hook check never blocks and never reads
//! without bound. A settings file or `hooks.json` that is a FIFO, a device
//! (also behind a symlink) or larger than 4 MiB is `unreadable`, at once.
//! Regression tests written before the fix.

mod common;

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use phrone_core::hookcfg::{self, EVENTS_CLAUDE_CODE, EntryState, InstallRecord};
use serde_json::json;

const LIMIT: Duration = Duration::from_secs(5);

fn tmp() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("phd3r-")
        .tempdir()
        .expect("temp dir")
}

/// `check_all` on its own thread; panics if it has not returned within LIMIT.
fn check_in_time(home: &Path) -> Vec<(InstallRecord, String, EntryState)> {
    let (tx, rx) = mpsc::channel();
    let h = home.to_path_buf();
    std::thread::spawn(move || {
        let _ = tx.send(hookcfg::check_all(&h, Some([7; 32])));
    });
    rx.recv_timeout(LIMIT)
        .unwrap_or_else(|_| panic!("check_all did not return within {LIMIT:?}"))
        // specs/D3d: the fourth field (project) is always None from check_all.
        .into_iter()
        .map(|(r, e, s, _project)| (r, e, s))
        .collect()
}

fn mkfifo(p: &Path) {
    let st = std::process::Command::new("mkfifo")
        .arg(p)
        .status()
        .expect("mkfifo");
    assert!(st.success(), "mkfifo failed");
}

fn record(home: &Path, settings: PathBuf) {
    let cmd = "/usr/local/bin/phrone hook --host claude-code";
    hookcfg::write_record(
        home,
        InstallRecord {
            host: "claude-code".into(),
            settings,
            command: cmd.into(),
        },
    )
    .expect("record");
}

fn all_unreadable(got: &[(InstallRecord, String, EntryState)]) {
    assert_eq!(got.len(), EVENTS_CLAUDE_CODE.len(), "{got:?}");
    for (_, e, s) in got {
        assert_eq!(*s, EntryState::Unreadable, "{e}");
    }
}

/// M1: a settings path that is a FIFO (no writer) is unreadable, not a hang.
#[test]
fn m1_settings_fifo_is_unreadable_at_once() {
    let d = tmp();
    let fifo = d.path().join("settings.json");
    mkfifo(&fifo);
    record(d.path(), fifo);
    all_unreadable(&check_in_time(d.path()));
}

/// M1: a settings path that is a symlink to an endless device is unreadable.
#[test]
fn m1_settings_symlink_to_dev_zero_is_unreadable() {
    let d = tmp();
    let link = d.path().join("settings.json");
    std::os::unix::fs::symlink("/dev/zero", &link).expect("symlink");
    record(d.path(), link);
    all_unreadable(&check_in_time(d.path()));
}

/// M1: a settings file larger than 4 MiB is unreadable (bounded read).
#[test]
fn m1_settings_over_4_mib_is_unreadable() {
    let d = tmp();
    let p = d.path().join("settings.json");
    let pad = "x".repeat(4 * 1024 * 1024 + 1);
    std::fs::write(&p, json!({"pad": pad}).to_string()).expect("write");
    record(d.path(), p);
    all_unreadable(&check_in_time(d.path()));
}

/// M1: `hooks.json` that is a FIFO gives the one `*` entry, at once.
#[test]
fn m1_hooks_json_fifo_is_one_unreadable_entry() {
    let d = tmp();
    mkfifo(&d.path().join("hooks.json"));
    let got = check_in_time(d.path());
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0.host, "*");
    assert_eq!(got[0].2, EntryState::Unreadable);
}

/// M1: reading the records never blocks either (install reads them first).
#[test]
fn m1_read_records_of_a_fifo_is_an_error_at_once() {
    let d = tmp();
    mkfifo(&d.path().join("hooks.json"));
    let (tx, rx) = mpsc::channel();
    let h = d.path().to_path_buf();
    std::thread::spawn(move || {
        let _ = tx.send(hookcfg::read_records(&h).is_err());
    });
    assert!(
        rx.recv_timeout(LIMIT).expect("read_records did not return"),
        "a FIFO was read as records"
    );
}
