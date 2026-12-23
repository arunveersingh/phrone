//! specs/E1b R2 with R1 ("`port`: an integer 1–65535"): the edges of
//! `--port` a mutation run found unpinned by `e1b_flags.rs`. The binary
//! runs with temp homes and no daemon: a usage error exits 2 before the
//! daemon is called, a valid command line reaches the (absent) daemon and
//! exits 1.

use std::process::{Command, Output, Stdio};

const EXE: &str = env!("CARGO_BIN_EXE_phrone");

fn home() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("pxg-")
        .tempdir()
        .expect("temp dir")
}

/// `phrone extract --mode local --model qwen --port <port> --home <home>`.
fn run_port(port: &str) -> Output {
    let h = home();
    let scratch = home();
    Command::new(EXE)
        .args([
            "extract",
            "--mode",
            "local",
            "--model",
            "qwen",
            "--port",
            port,
            "--home",
            &h.path().to_string_lossy(),
        ])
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

/// specs/E1b R2, R1: `--port 0` is outside 1–65535: a usage error (exit 2)
/// before the daemon is called. Kills `cli/src/main.rs:250:26` guard
/// `n > 0` -> `true` and `cli/src/main.rs:250:28` `>` -> `>=`.
#[test]
fn e1b_r2_port_zero_is_usage() {
    for p in ["0", "00"] {
        let o = run_port(p);
        assert_eq!(o.status.code(), Some(2), "--port {p}: {}", stderr(&o));
        assert!(
            stderr(&o).starts_with("phrone: usage:"),
            "--port {p}: {}",
            stderr(&o)
        );
        assert!(o.stdout.is_empty(), "--port {p}: stdout");
    }
}

/// specs/E1b R2, R1: `--port 1` and `--port 65535` are the range's ends:
/// valid, so the CLI reaches for the (absent) daemon and exits 1, not 2;
/// `--port 65536` is a usage error.
#[test]
fn e1b_r2_port_range_ends_are_valid() {
    for p in ["1", "65535"] {
        let o = run_port(p);
        assert_eq!(o.status.code(), Some(1), "--port {p}: {}", stderr(&o));
        assert!(
            stderr(&o).starts_with("phrone: extract: "),
            "--port {p}: {}",
            stderr(&o)
        );
    }
    let o = run_port("65536");
    assert_eq!(o.status.code(), Some(2), "--port 65536: {}", stderr(&o));
}
