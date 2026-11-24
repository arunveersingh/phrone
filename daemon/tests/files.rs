//! specs/D1 R2 (files under `$PHRONE_HOME`; decision 036 §1, api-v0 §2):
//! `run/` 0700, socket 0600, wider `run/` refused, long socket path refused.

mod common;

use std::os::unix::fs::PermissionsExt;

use common::*;
use phroned::{Daemon, StartError};

fn mode(p: &std::path::Path) -> u32 {
    std::fs::metadata(p).expect("metadata").permissions().mode() & 0o777
}

#[test]
fn creates_the_d1_files() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    c.stored(&turn_body("t1", "cc", "s1", "owner", "x"));
    c.close();
    for f in ["global.db", "keys.db", "turns.db", "projects.toml"] {
        assert!(fx.path(f).exists(), "{f} missing under $PHRONE_HOME");
    }
    assert_eq!(mode(&fx.path("run")), 0o700, "run/ mode");
    fx.stop();
}

#[test]
#[ignore = "pending(owner-run: needs socket bind)"]
fn run_dir_0700_socket_0600() {
    let fx = Fx::bare();
    let r = Daemon::start(fx.config()).expect("start");
    assert_eq!(mode(&fx.path("run")), 0o700, "run/ mode");
    let sock = fx.path("run").join("phrone.sock");
    assert_eq!(mode(&sock), 0o600, "socket mode");
    r.stop();
}

#[test]
fn wider_run_dir_refused_unsafe_permissions() {
    for wide in [0o755, 0o750, 0o701, 0o777] {
        let fx = Fx::bare();
        let run = fx.path("run");
        std::fs::create_dir_all(&run).expect("run");
        std::fs::set_permissions(&run, std::fs::Permissions::from_mode(wide)).expect("chmod");
        match fx.try_start() {
            Err(StartError::UnsafePermissions { path }) => {
                assert_eq!(
                    std::fs::canonicalize(&path).expect("path"),
                    std::fs::canonicalize(&run).expect("run"),
                    "names run/"
                );
            }
            Err(e) => panic!("{wide:o}: expected UnsafePermissions, got {e:?}"),
            Ok(_) => panic!("{wide:o}: started with a wide run/"),
        }
        // Refused at start: no store was created.
        for f in ["global.db", "turns.db", "keys.db"] {
            assert!(!fx.path(f).exists(), "{wide:o}: {f} created");
        }
        assert_eq!(mode(&run), wide, "the daemon must not fix the mode itself");
    }
}

#[test]
fn long_socket_path_refused() {
    let mut fx = Fx::bare();
    // Longer than sun_path on every supported platform (104 macOS, 108 Linux).
    fx.home = fx.dir.path().join("h".repeat(120));
    std::fs::create_dir_all(&fx.home).expect("home");
    let sock = fx.home.join("run").join("phrone.sock");
    assert!(sock.as_os_str().len() > 108);
    match fx.try_start() {
        Err(StartError::SocketPathTooLong { path }) => assert_eq!(path, sock, "names the path"),
        Err(e) => panic!("expected SocketPathTooLong, got {e:?}"),
        Ok(_) => panic!(
            "started with a socket path of {} bytes",
            sock.as_os_str().len()
        ),
    }
    for f in ["global.db", "turns.db", "keys.db"] {
        assert!(!fx.home.join(f).exists(), "{f} created");
    }
}
