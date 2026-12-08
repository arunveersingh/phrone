//! specs/D3d review (2026-12-08): regression tests for findings M1 and L1,
//! written before the fixes.

use std::path::Path;
use std::time::Duration;

use phrone_core::hookcfg;
use serde_json::json;

fn tmp() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("phd3dr-")
        .tempdir()
        .expect("temp dir")
}

/// Review L1: `handler` finds our `type: command` handler, not an earlier
/// entry of another type with the same command string.
#[test]
fn l1_handler_is_the_command_handler() {
    let c = "/opt/phrone hook --host claude-code";
    let not_ours = json!({"type": "prompt", "command": c});
    let untyped = json!({"command": c});
    let ours = json!({"type": "command", "command": c, "if": "x"});
    let s = json!({"hooks": {"UserPromptSubmit": [{"hooks": [not_ours, untyped, ours.clone()]}]}});
    assert_eq!(hookcfg::handler(&s, c, "UserPromptSubmit"), Some(&ours));
    assert_eq!(
        hookcfg::handler(&s, c, "UserPromptSubmit").and_then(hookcfg::handler_state),
        Some(hookcfg::EntryState::SkippedIf)
    );
    let only_other = json!({"hooks": {"Stop": [{"hooks": [{"type": "prompt", "command": c}]}]}});
    assert_eq!(hookcfg::handler(&only_other, c, "Stop"), None);
}

/// Review M1: a managed settings file that exists but cannot be read is
/// named, never skipped silently; an absent or readable one is not.
#[test]
fn m1_managed_problem_names_an_unreadable_managed_file() {
    let d = tmp();
    let p = d.path().join("managed-settings.json");
    assert_eq!(hookcfg::managed_problem(None), None);
    assert_eq!(hookcfg::managed_problem(Some(&p)), None, "absent is normal");
    std::fs::write(&p, json!({"disableAllHooks": false}).to_string()).expect("w");
    assert_eq!(hookcfg::managed_problem(Some(&p)), None, "readable object");
    for bad in [&b"not json"[..], b"[]", b"\"text\""] {
        std::fs::write(&p, bad).expect("w");
        let got = hookcfg::managed_problem(Some(&p));
        assert!(
            got.is_some(),
            "{:?} must be named",
            String::from_utf8_lossy(bad)
        );
    }
    let big = vec![b' '; (hookcfg::MAX_CONFIG + 1) as usize];
    std::fs::write(&p, big).expect("w");
    assert!(hookcfg::managed_problem(Some(&p)).is_some(), "oversize");
    std::fs::remove_file(&p).expect("rm");
    std::fs::create_dir(&p).expect("dir");
    assert!(hookcfg::managed_problem(Some(&p)).is_some(), "a directory");
}

/// Review M1: a FIFO as the managed file is named, and never blocks.
#[test]
fn m1_managed_problem_never_blocks_on_a_fifo() {
    let d = tmp();
    let p = d.path().join("managed-settings.json");
    let st = std::process::Command::new("mkfifo")
        .arg(&p)
        .status()
        .expect("mkfifo");
    assert!(st.success());
    let (tx, rx) = std::sync::mpsc::channel();
    let q = p.clone();
    std::thread::spawn(move || {
        let _ = tx.send(hookcfg::managed_problem(Some(Path::new(&q))));
    });
    let got = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("managed_problem blocked on a FIFO");
    assert!(got.is_some());
}

/// Mutation run 1 (D3d): a managed path whose metadata cannot be read for a
/// reason other than "not found" (here: a folder without search permission)
/// is named, never taken as "no managed file".
#[test]
fn m1_managed_problem_names_an_unreadable_parent() {
    use std::os::unix::fs::PermissionsExt;
    let d = tmp();
    let locked = d.path().join("locked");
    std::fs::create_dir(&locked).expect("dir");
    let p = locked.join("managed-settings.json");
    std::fs::write(&p, json!({"disableAllHooks": true}).to_string()).expect("w");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).expect("chmod");
    let got = hookcfg::managed_problem(Some(&p));
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).expect("chmod back");
    if running_as_root() {
        return; // root ignores permissions; nothing to test
    }
    assert!(got.is_some(), "permission denied must be named, got None");
}

fn running_as_root() -> bool {
    std::process::Command::new("id")
        .arg("-u")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "0")
        .unwrap_or(false)
}
