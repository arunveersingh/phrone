//! specs/D1 R1 (one daemon, one writer; decisions 034 §1, 036 §1):
//! the lock at `$PHRONE_HOME/run/phroned.lock` and the stale socket.

mod common;

use std::os::unix::net::{UnixListener, UnixStream};

use common::*;
use phroned::{Daemon, StartError};

#[test]
fn second_daemon_refuses_with_already_running() {
    let mut fx = Fx::new();
    fx.stop();
    let p = project_db(&fx, "p1", 2);
    fx.start();
    {
        let mut c = fx.conn();
        c.stored(&turn_body("t1", "cc", "s1", "owner", "first"));
        c.close();
    }
    let snap = |fx: &Fx| -> (Vec<Rows>, Vec<u8>) {
        (
            vec![
                rows(&fx.path("global.db")),
                rows(&fx.path("turns.db")),
                rows(&p),
            ],
            std::fs::read(fx.path("keys.db")).expect("keys.db"),
        )
    };
    let before = snap(&fx);
    let toml_before = std::fs::read(fx.path("projects.toml")).expect("projects.toml");
    assert!(
        fx.path("run").join("phroned.lock").exists(),
        "lock file at run/phroned.lock"
    );

    // Unbound and bound starts both refuse while the first holds the lock.
    match fx.try_start() {
        Err(StartError::AlreadyRunning) => {}
        Err(e) => panic!("expected AlreadyRunning, got {e:?}"),
        Ok(_) => panic!("a second daemon started on the same home"),
    }
    match Daemon::start(fx.config()) {
        Err(StartError::AlreadyRunning) => {}
        Err(e) => panic!("expected AlreadyRunning from start, got {e:?}"),
        Ok(_) => panic!("a second daemon started on the same home"),
    }
    assert_eq!(snap(&fx), before, "the second daemon wrote to a store");
    assert_eq!(
        std::fs::read(fx.path("projects.toml")).expect("projects.toml"),
        toml_before,
        "the second daemon wrote projects.toml"
    );

    // The first one is unaffected.
    let mut c = fx.conn();
    c.stored(&turn_body("t2", "cc", "s1", "owner", "second"));
    c.close();
    // After it stops, the lock is free again.
    fx.restart();
}

/// Bind needed (Q11): a stale socket file is replaced under the lock, and a
/// daemon that does not get the lock never removes the live one.
#[test]
#[ignore = "pending(owner-run: needs socket bind)"]
fn stale_socket_replaced_only_under_lock() {
    let fx = Fx::bare();
    let run = fx.path("run");
    std::fs::create_dir_all(&run).expect("run");
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    }
    let sock = run.join("phrone.sock");
    // A stale socket file: bound once, listener gone.
    drop(UnixListener::bind(&sock).expect("bind stale"));
    assert!(sock.exists());
    assert!(UnixStream::connect(&sock).is_err(), "stale socket answers");

    let first = Daemon::start(fx.config()).expect("start replaces the stale socket");
    let mut c = UnixStream::connect(&sock).expect("connect to the new socket");
    std::io::Write::write_all(&mut c, &request("GET", "/v0/health", &[], None)).expect("write");
    assert_eq!(read_response(&mut c).expect("response").status, 200);
    drop(c);

    // A second daemon does not get the lock: the socket stays and still works.
    let ino = {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(&sock).expect("meta").ino()
    };
    match Daemon::start(fx.config()) {
        Err(StartError::AlreadyRunning) => {}
        Err(e) => panic!("expected AlreadyRunning, got {e:?}"),
        Ok(_) => panic!("second daemon started"),
    }
    {
        use std::os::unix::fs::MetadataExt;
        assert_eq!(
            std::fs::metadata(&sock).expect("socket still there").ino(),
            ino,
            "the socket file was replaced without the lock"
        );
    }
    let mut c = UnixStream::connect(&sock).expect("first daemon still reachable");
    std::io::Write::write_all(&mut c, &request("GET", "/v0/health", &[], None)).expect("write");
    assert_eq!(read_response(&mut c).expect("response").status, 200);
    drop(c);
    first.stop();
}
