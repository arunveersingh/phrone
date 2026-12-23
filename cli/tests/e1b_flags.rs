//! specs/E1b R2 (decision 071 §5, §6): `phrone extract [--host <h>]
//! [--session <id>] [--mode none|local] [--model <name>] [--port <p>]`.
//!
//! Written by the test author from the spec only, before the
//! implementation. The binary is run with temp homes and no daemon (as
//! `extract.rs` does): a usage error exits 2 before the daemon is called,
//! a valid command line reaches the (absent) daemon and exits 1.
//!
//! Names the implementer must follow (design: `cli/src/extract.rs`):
//! - `phrone_cli::extract::DEADLINE` stays 30 s (E1a R15, mode none);
//!   `phrone_cli::extract::LOCAL_DEADLINE` is 15 minutes (R2);
//!   `phrone_cli::extract::deadline(mode: phrone_core::provider::Mode) ->
//!   Duration` chooses between them.
//! - `phrone_cli::extract::request_body(host: Option<&str>, session:
//!   Option<&str>, mode: Mode, model: Option<&str>, port: Option<u16>) ->
//!   serde_json::Value`: the JSON body sent to `POST /v0/extract` (R1).

use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use phrone_core::provider::Mode;
use serde_json::json;

const EXE: &str = env!("CARGO_BIN_EXE_phrone");

static SPAWN: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn home() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("pxf-")
        .tempdir()
        .expect("temp dir")
}

/// `phrone extract <extra> --home <home>`, no daemon.
fn run(home: &str, extra: &[&str]) -> Output {
    let _one = SPAWN.lock().unwrap_or_else(|e| e.into_inner());
    let scratch = self::home();
    let mut args = vec!["extract"];
    args.extend_from_slice(extra);
    args.extend_from_slice(&["--home", home]);
    Command::new(EXE)
        .args(&args)
        .env_remove("PHRONE_HOME")
        .env_remove("CLAUDE_PROJECT_DIR")
        .env("HOME", scratch.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run phrone")
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn assert_usage(o: &Output, what: &str) {
    assert_eq!(
        o.status.code(),
        Some(2),
        "{what}: {:?} {}",
        o.status,
        stderr(o)
    );
    assert!(o.stdout.is_empty(), "{what}: stdout");
    assert!(
        stderr(o).starts_with("phrone: usage:"),
        "{what}: stderr {:?}",
        stderr(o)
    );
}

// ---------------------------------------------------------------- R2 usage

/// specs/E1b R2: `--model` and `--port` without `--mode local` are a usage
/// error (exit 2) before the daemon is called.
#[test]
fn e1b_r2_model_or_port_without_local_is_usage() {
    let h = home();
    let hs = h.path().to_string_lossy().into_owned();
    for (extra, what) in [
        (vec!["--model", "qwen"], "--model alone"),
        (vec!["--port", "11434"], "--port alone"),
        (
            vec!["--model", "qwen", "--port", "11434"],
            "--model and --port",
        ),
        (
            vec!["--mode", "none", "--model", "qwen"],
            "--model with mode none",
        ),
        (
            vec!["--mode", "none", "--port", "11434"],
            "--port with mode none",
        ),
    ] {
        assert_usage(&run(&hs, &extra), what);
    }
    for f in ["global.db", "turns.db", "keys.db"] {
        assert!(!h.path().join(f).exists(), "{f} created by a usage error");
    }
}

/// specs/E1b R2: `--mode` takes only `none` or `local`, and each flag
/// needs its value.
#[test]
fn e1b_r2_bad_mode_and_missing_values_are_usage() {
    let h = home();
    let hs = h.path().to_string_lossy().into_owned();
    for (extra, what) in [
        (vec!["--mode", "cloud"], "unknown mode"),
        (vec!["--mode", "LOCAL"], "mode is exact"),
        (vec!["--mode"], "--mode without a value"),
        (
            vec!["--mode", "local", "--model"],
            "--model without a value",
        ),
        (
            vec!["--mode", "local", "--model", "m", "--port"],
            "--port without a value",
        ),
        (
            vec!["--mode", "local", "--mode", "local", "--model", "m"],
            "--mode twice",
        ),
    ] {
        assert_usage(&run(&hs, &extra), what);
    }
}

/// specs/E1b R2, R1 (review 2026-12-23, L10): `--mode local` without
/// `--model` is a usage error (exit 2) before the daemon is called (R1
/// requires the model in mode local).
#[test]
fn e1b_r2_local_without_model_is_usage() {
    let h = home();
    let hs = h.path().to_string_lossy().into_owned();
    for extra in [
        vec!["--mode", "local"],
        vec!["--mode", "local", "--port", "11500"],
    ] {
        assert_usage(&run(&hs, &extra), "--mode local without --model");
    }
}

/// specs/E1b R2: valid command lines are not usage errors: they reach for
/// the daemon, which is not running here, and exit 1 at once.
#[test]
fn e1b_r2_valid_flags_reach_the_daemon() {
    let h = home();
    let hs = h.path().to_string_lossy().into_owned();
    for extra in [
        vec!["--mode", "none"],
        vec!["--mode", "local", "--model", "qwen2.5:7b-instruct"],
        vec!["--mode", "local", "--model", "qwen", "--port", "11500"],
        vec![
            "--host",
            "cc",
            "--session",
            "s1",
            "--mode",
            "local",
            "--model",
            "qwen",
        ],
    ] {
        let start = Instant::now();
        let o = run(&hs, &extra);
        assert_eq!(o.status.code(), Some(1), "{extra:?}: {}", stderr(&o));
        assert!(
            stderr(&o).starts_with("phrone: extract: "),
            "{extra:?}: {}",
            stderr(&o)
        );
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{extra:?}: at once"
        );
    }
}

// ---------------------------------------------------------------- R2 deadline

/// specs/E1b R2, decision 071 §6: in mode local the CLI waits up to 15
/// minutes; in mode none E1a's 30 s stays.
#[test]
fn e1b_r2_deadline_by_mode() {
    assert_eq!(phrone_cli::extract::DEADLINE, Duration::from_secs(30));
    assert_eq!(
        phrone_cli::extract::LOCAL_DEADLINE,
        Duration::from_secs(15 * 60)
    );
    assert_eq!(
        phrone_cli::extract::deadline(Mode::None),
        Duration::from_secs(30)
    );
    assert_eq!(
        phrone_cli::extract::deadline(Mode::Local),
        Duration::from_secs(15 * 60)
    );
}

// ---------------------------------------------------------------- R2 → R1 body

/// specs/E1b R2 with R1: the flags become the request body; mode none
/// sends no `model` or `port` (E1a's body), mode local sends both given.
#[test]
fn e1b_r2_request_body() {
    use phrone_cli::extract::request_body;
    let b = request_body(None, None, Mode::None, None, None);
    assert!(b.get("model").is_none() && b.get("port").is_none(), "{b}");
    assert!(
        b.get("mode").is_none() || b["mode"] == json!("none"),
        "mode none: {b}"
    );
    let b = request_body(Some("cc"), Some("s1"), Mode::None, None, None);
    assert_eq!(b["host"], json!("cc"));
    assert_eq!(b["session_id"], json!("s1"));
    assert_eq!(
        request_body(None, None, Mode::Local, Some("qwen"), None),
        json!({"mode": "local", "model": "qwen"})
    );
    assert_eq!(
        request_body(Some("cc"), None, Mode::Local, Some("qwen"), Some(11500)),
        json!({"host": "cc", "mode": "local", "model": "qwen", "port": 11500})
    );
}
