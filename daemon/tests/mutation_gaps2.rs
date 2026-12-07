//! specs/D1 mutation run 2 (`specs/D1/mutation.md`, "Run 2", rows G):
//! daemon behaviour no test checked before. Q2 (the executable hash cache),
//! review M1 (`registry-missing`), R17 (registration of the daemon's own
//! stores), review L4 (a failed registry save is reported), review M2 (a
//! registered path that is not a regular file), Q8 A (turns for registered
//! projects), R4 (a malformed `Content-Length`).
//!
//! No socket is bound: connections are `UnixStream::pair()` (Q11).

mod common;

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use common::*;
use phrone_core::registry::Registry;
use phrone_core::store::Store;
use phroned::Daemon;
use phroned::peer::ExeHasher;
use serde_json::json;

const T: Duration = Duration::from_secs(5);

/// A connection served on a detached thread (never joined), so a broken
/// daemon fails the test through the read and write timeouts.
fn detached(fx: &Fx) -> UnixStream {
    let (client, server) = UnixStream::pair().expect("socket pair");
    client.set_read_timeout(Some(T)).expect("read timeout");
    client.set_write_timeout(Some(T)).expect("write timeout");
    let r = std::sync::Arc::clone(fx.running.as_ref().expect("running"));
    std::thread::spawn(move || r.serve_stream(server));
    client
}

fn send(s: &mut UnixStream, bytes: &[u8]) -> Resp {
    s.write_all(bytes).expect("write request");
    read_response(s).unwrap_or_else(|e| panic!("reading response: {e}"))
}

fn post_turn(seq: u64, body: &serde_json::Value) -> Vec<u8> {
    request(
        "POST",
        "/v0/turns",
        &[("Phrone-Seq", seq.to_string())],
        Some(body),
    )
}

/// Remove `name` and its SQLite side files (`-wal`, `-shm`, `-journal`).
fn remove_store(home: &Path, name: &str) {
    for entry in std::fs::read_dir(home).expect("read home") {
        let p = entry.expect("entry").path();
        if p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == name || n.starts_with(&format!("{name}-")))
        {
            std::fs::remove_file(&p).unwrap_or_else(|e| panic!("remove {}: {e}", p.display()));
        }
    }
}

// ---------------------------------------------------------------- Q2

/// G `peer.rs:248`: a cache that is not full keeps every entry: A, B, then A
/// again reads two files, not three.
#[test]
fn exe_cache_keeps_earlier_entries() {
    let dir = tempfile::tempdir().expect("temp dir");
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    std::fs::write(&a, b"binary a").expect("a");
    std::fs::write(&b, b"binary b").expect("b");
    let mut h = ExeHasher::new();
    let ha = h.hash(&a).expect("hash a");
    let hb = h.hash(&b).expect("hash b");
    assert_eq!(h.reads(), 2);
    assert_eq!(h.hash(&a).expect("hash a again"), ha);
    assert_eq!(
        h.reads(),
        2,
        "A was evicted by B: the cache holds one entry"
    );
    assert_eq!(h.hash(&b).expect("hash b again"), hb);
    assert_eq!(h.reads(), 2);
    assert_eq!(ha, sha256(b"binary a"));
}

// ---------------------------------------------------------------- review M1

/// G `writer.rs:127`: with no `projects.toml`, one of `global.db` and
/// `turns.db` existing is enough for `registry-missing`; no new
/// `projects.toml` is written.
#[test]
fn registry_missing_when_only_one_store_exists() {
    for keep in ["global.db", "turns.db"] {
        let gone = if keep == "global.db" {
            "turns.db"
        } else {
            "global.db"
        };
        let mut fx = Fx::new();
        fx.stop();
        std::fs::remove_file(fx.path("projects.toml")).expect("remove projects.toml");
        remove_store(&fx.home, gone);
        assert!(fx.path(keep).exists() && !fx.path(gone).exists());
        fx.start();
        let err = fx
            .health()
            .registry_error
            .unwrap_or_else(|| panic!("only {keep}: no registry error"));
        assert!(err.contains("registry-missing"), "only {keep}: {err:?}");
        fx.stop();
        assert!(
            !fx.path("projects.toml").exists(),
            "only {keep}: a new projects.toml was written"
        );
    }
}

// ---------------------------------------------------------------- R17

/// G `writer.rs:196`: `global.db` already registered, `turns.db` new: start
/// registers `turns.db` and saves `projects.toml` (no turn is posted, so no
/// later save could add it).
#[test]
fn new_turns_db_is_registered_when_global_already_is() {
    let mut fx = Fx::new();
    fx.stop();
    let toml = fx.path("projects.toml");
    let global = fx.path("global.db");
    {
        let mut r = Registry::empty(&toml);
        r.add(&global, &Store::open(&global).expect("open global.db"))
            .expect("add global.db");
        r.save().expect("save");
    }
    remove_store(&fx.home, "turns.db");
    let before = Registry::load(&toml).expect("load");
    assert!(before.entry(&fx.path("turns.db")).is_none());
    assert!(before.entry(&global).is_some());

    fx.start();
    assert_eq!(fx.health().registry_error, None);
    fx.stop();
    let after = Registry::load(&toml).expect("load after start");
    assert!(
        after.entry(&fx.path("turns.db")).is_some(),
        "turns.db not registered in projects.toml: {:?}",
        std::fs::read_to_string(&toml)
    );
    assert!(after.entry(&global).is_some());
}

/// G `writer.rs:184` (the mirror of `writer.rs:196`): `turns.db` already
/// registered, `global.db` new: start registers `global.db` and saves
/// `projects.toml`. No turn is posted: with `turns.db` registered and `Ok`,
/// the global registration is the only reason for a save at start.
#[test]
fn new_global_db_is_registered_when_turns_already_is() {
    let mut fx = Fx::new();
    fx.stop();
    let toml = fx.path("projects.toml");
    let global = fx.path("global.db");
    let turns = fx.path("turns.db");
    {
        let mut r = Registry::empty(&toml);
        r.add(&turns, &Store::open(&turns).expect("open turns.db"))
            .expect("add turns.db");
        r.save().expect("save");
    }
    remove_store(&fx.home, "global.db");
    let before = Registry::load(&toml).expect("load");
    assert!(before.entry(&global).is_none());
    assert!(before.entry(&turns).is_some());

    fx.start();
    assert_eq!(fx.health().registry_error, None);
    fx.stop();
    let after = Registry::load(&toml).expect("load after start");
    assert!(
        after.entry(&global).is_some(),
        "global.db not registered in projects.toml: {:?}",
        std::fs::read_to_string(&toml)
    );
    assert!(after.entry(&turns).is_some());
}

// ---------------------------------------------------------------- review L4

/// G `writer.rs:291`: `projects.toml` cannot be saved (a non-empty
/// directory stands at its name, so the atomic rename fails): the turn is
/// still stored, and health carries the save error itself.
#[test]
fn failed_registry_save_is_in_health_and_turns_are_stored() {
    let fx = Fx::new();
    assert_eq!(fx.health().registry_error, None);
    let toml = fx.path("projects.toml");
    std::fs::remove_file(&toml).expect("remove projects.toml");
    std::fs::create_dir(&toml).expect("dir at projects.toml");
    std::fs::write(toml.join("keep"), b"x").expect("file inside");

    let mut s = detached(&fx);
    let r = send(
        &mut s,
        &post_turn(1, &turn_body("ls-1", "h", "s", "agent", "x")),
    );
    assert_eq!(r.status, 201, "{}", r.text());

    let h = fx.health();
    assert_eq!(h.turns.agent, 1);
    assert_eq!(store_health(&h, &fx.path("turns.db")).count, 1);
    let err = h.registry_error.expect("a registry save error in health");
    assert!(err.contains("cannot save projects.toml"), "{err:?}");
}

// ---------------------------------------------------------------- review M2

/// G `writer.rs:309`: a registered project path that is a directory is
/// never opened; health says it is not a regular file.
#[test]
fn registered_directory_is_not_opened() {
    let mut fx = Fx::bare();
    let db = project_db(&fx, "pd", 1);
    std::fs::remove_file(&db).expect("remove db");
    std::fs::create_dir(&db).expect("dir at db");
    fx.start();
    let h = fx.health();
    let s = store_health(&h, &db);
    assert!(!s.open);
    let err = s.error.as_deref().unwrap_or("");
    assert!(err.contains("not a regular file"), "{err:?}");
}

/// G `writer.rs:309`: a registered project path that is a FIFO: start does
/// not block on it (guarded: start runs on a thread and must return within
/// a few seconds), and health says it is not a regular file.
#[test]
fn registered_fifo_does_not_block_start() {
    let fx = Fx::bare();
    let db = project_db(&fx, "pf", 1);
    std::fs::remove_file(&db).expect("remove db");
    let _spawn = common::spawn_guard();
    let st = std::process::Command::new("mkfifo")
        .arg(&db)
        .status()
        .expect("run mkfifo");
    assert!(st.success(), "mkfifo failed: {st:?}");

    let cfg = fx.config();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(Daemon::start_unbound(cfg));
    });
    let running = match rx.recv_timeout(Duration::from_secs(3)) {
        Ok(r) => r.unwrap_or_else(|e| panic!("start_unbound: {e:?}")),
        Err(_) => {
            // Release a reader blocked on the FIFO, then fail.
            use std::os::unix::fs::OpenOptionsExt;
            let _ = std::fs::OpenOptions::new()
                .write(true)
                .custom_flags(nix::libc::O_NONBLOCK)
                .open(&db);
            panic!("start blocked on a registered FIFO");
        }
    };
    let h = running.health();
    let s = store_health(&h, &db);
    assert!(!s.open);
    let err = s.error.as_deref().unwrap_or("");
    assert!(err.contains("not a regular file"), "{err:?}");
    running.stop();
}

// ---------------------------------------------------------------- Q8 A

/// G `writer.rs:482`: a turn whose `project` is the directory of a
/// registered `.phrone/phrone.db` is not counted as unregistered; a turn for
/// another directory is, once.
#[test]
fn unregistered_project_turns_counts_only_other_projects() {
    let mut fx = Fx::bare();
    let db = project_db(&fx, "pr", 0);
    fx.start();
    let project_dir = db
        .parent()
        .and_then(Path::parent)
        .expect("project dir")
        .to_path_buf();
    let mut s = detached(&fx);

    let mut body = turn_body("up-1", "h", "s", "agent", "x");
    body["project"] = json!(project_dir.to_str().expect("utf8 path"));
    let r = send(&mut s, &post_turn(1, &body));
    assert_eq!(r.status, 201, "{}", r.text());
    assert_eq!(fx.health().unregistered_project_turns, 0);

    let mut body = turn_body("up-2", "h", "s", "agent", "x");
    let other = fx.dir.path().join("elsewhere");
    body["project"] = json!(other.to_str().expect("utf8 path"));
    let r = send(&mut s, &post_turn(2, &body));
    assert_eq!(r.status, 201, "{}", r.text());
    assert_eq!(fx.health().unregistered_project_turns, 1);
}

// ---------------------------------------------------------------- R4

/// G `http.rs:233`: a `Content-Length` that is not all digits, or empty, is
/// `400 bad-request`, not `413`.
#[test]
fn malformed_content_length_is_bad_request() {
    let fx = Fx::new();
    for (what, value) in [("12a", " 12a"), ("empty", ""), ("a12", " a12")] {
        let mut s = detached(&fx);
        let head =
            format!("POST /v0/turns HTTP/1.1\r\nHost: phrone\r\nContent-Length:{value}\r\n\r\n");
        let r = send(&mut s, head.as_bytes());
        assert_eq!(r.status, 400, "{what}: {}", r.text());
        r.assert_problem(400, "bad-request");
    }
}
