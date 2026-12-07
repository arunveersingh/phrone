//! Regression tests for the independent review of wp/D1 (a318a78):
//! H1 (caller exe identity), M1 (missing projects.toml), M2 (registered
//! paths that are not project stores), L4 (registry save failure reported
//! and cleared), L6 (stop with the socket file removed), L8 (problem types
//! are `/problems/<name>` URI references, api-v0 §2, RFC 9457 §3.1.1).
//! specs/D1 R3, R9, R17, R19, R4; design §6; decision 052 Q2, Q7.

mod common;

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use common::*;
use phrone_core::registry::StoreCheck;
use phroned::Peer;
use phroned::peer::ExeHasher;

/// Run `f` on its own thread; panic if it does not finish within `d`. On a
/// timeout the thread is left behind (it holds whatever it blocked on), so
/// a hang fails this test instead of hanging the run.
fn bounded<T: Send + 'static>(
    d: Duration,
    what: &str,
    f: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    match rx.recv_timeout(d) {
        Ok(v) => v,
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("{what}: did not finish within {d:?}"),
        Err(mpsc::RecvTimeoutError::Disconnected) => panic!("{what}: panicked (see above)"),
    }
}

fn mkfifo(p: &Path) {
    let _spawn = common::spawn_guard();
    let st = std::process::Command::new("mkfifo")
        .arg(p)
        .status()
        .expect("run mkfifo");
    assert!(st.success(), "mkfifo {}", p.display());
}

const FIFO_PID: u32 = 7001;
const DIR_PID: u32 = 7002;
const DEV_PID: u32 = 7003;

fn peer(pid: u32) -> Option<Peer> {
    Some(Peer {
        uid: own_uid(),
        pid,
    })
}

// ---------------------------------------------------------------- H1

#[test]
fn h1_fifo_exe_does_not_block_another_connection() {
    bounded(
        Duration::from_secs(10),
        "identify with a FIFO as the exe",
        || {
            let mut fx = Fx::new();
            let fifo = fx.dir.path().join("fifo-exe");
            mkfifo(&fifo);
            fx.peers.set_exe(FIFO_PID, &fifo);
            // First connection: its "binary" is a FIFO nobody writes to.
            let mut a = fx.conn_as(peer(FIFO_PID));
            std::thread::sleep(Duration::from_millis(200));
            // A second connection, from the genuine shim, is not held up.
            let mut b = fx.conn();
            assert_eq!(b.get("/v0/health").status, 200);
            assert_eq!(
                b.stored(&turn_body("b1", "cc", "s1", "owner", "x"))["standing"],
                "human_observed"
            );
            b.close();
            // The FIFO caller is served too, as unverified.
            assert_eq!(
                a.stored(&turn_body("a1", "cc", "s1", "owner", "x"))["standing"],
                "unverified"
            );
            a.close();
            fx.stop();
        },
    );
}

#[test]
fn h1_non_regular_files_are_never_hashed() {
    let dir = tempfile::tempdir().expect("dir");
    let fifo = dir.path().join("fifo");
    mkfifo(&fifo);
    let sub = dir.path().join("a-directory");
    std::fs::create_dir(&sub).expect("mkdir");
    let paths: Vec<PathBuf> = vec![fifo, sub, PathBuf::from("/dev/null")];
    let reads = bounded(
        Duration::from_secs(5),
        "ExeHasher on non-regular files",
        move || {
            let mut h = ExeHasher::new();
            for p in &paths {
                let r = h.hash(p);
                assert!(r.is_err(), "{} hashed as {r:?}", p.display());
            }
            h.reads()
        },
    );
    assert_eq!(reads, 0, "a non-regular file was read and hashed");
}

#[test]
fn h1_non_regular_exe_is_unverified() {
    // /dev/null reads as zero bytes: with the expected hash set to that of
    // an empty file, only "never hash a non-regular file" keeps it
    // unverified.
    bounded(Duration::from_secs(10), "non-regular exe", || {
        let mut fx = Fx::bare();
        let dir_exe = fx.dir.path().join("exe-dir");
        std::fs::create_dir(&dir_exe).expect("mkdir");
        fx.peers.set_exe(DIR_PID, &dir_exe);
        fx.peers.set_exe(DEV_PID, Path::new("/dev/null"));
        let mut cfg = fx.config();
        cfg.expected_shim = Some(sha256(b""));
        fx.running = Some(std::sync::Arc::new(
            phroned::Daemon::start_unbound(cfg).expect("start"),
        ));
        for (pid, id) in [(DEV_PID, "dev"), (DIR_PID, "dir")] {
            let mut c = fx.conn_as(peer(pid));
            let r = c.stored(&turn_body(id, "cc", "s1", "owner", "x"));
            assert_eq!(r["standing"], "unverified", "{id}: {r}");
            c.close();
        }
        let ts = fx.stored_turns();
        assert!(ts.iter().all(|t| t.caller["verified"] == false));
        assert!(
            ts.iter().all(|t| t.caller["exe_sha256"].is_null()),
            "a non-regular file has a recorded hash: {:?}",
            ts.iter().map(|t| &t.caller).collect::<Vec<_>>()
        );
    });
}

/// Linux: the hash is of the program the process runs, read through
/// `/proc/<pid>/exe` itself, even when its path was unlinked and another
/// file was put at the "(deleted)" path, or replaced by a rename.
#[cfg(target_os = "linux")]
#[test]
fn h1_linux_hash_is_of_running_executable_not_path() {
    use phroned::peer::exe_identity;
    use std::os::unix::fs::PermissionsExt;
    for replace in ["unlink", "rename"] {
        let dir = tempfile::tempdir().expect("dir");
        let prog = dir.path().join("prog");
        std::fs::copy("/bin/sleep", &prog).expect("copy sleep");
        std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let real = std::fs::read(&prog).expect("read");
        let mut child = std::process::Command::new(&prog)
            .arg("30")
            .spawn()
            .expect("spawn");
        std::thread::sleep(Duration::from_millis(200));
        match replace {
            "unlink" => {
                std::fs::remove_file(&prog).expect("unlink");
                std::fs::write(dir.path().join("prog (deleted)"), b"impostor").expect("impostor");
            }
            _ => {
                let other = dir.path().join("other");
                std::fs::write(&other, b"impostor").expect("impostor");
                std::fs::rename(&other, &prog).expect("rename over");
            }
        }
        let got = exe_identity(&mut ExeHasher::new(), child.id());
        let _ = child.kill();
        let _ = child.wait();
        let (_, h) = got.unwrap_or_else(|e| panic!("{replace}: exe_identity: {e}"));
        assert_eq!(
            h,
            sha256(&real),
            "{replace}: hashed the path, not the running program"
        );
    }
}

// ---------------------------------------------------------------- M1

#[test]
fn m1_missing_registry_with_existing_stores_is_not_rebaselined() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    c.stored(&turn_body("t1", "cc", "s1", "owner", "x"));
    c.stored(&turn_body("t2", "cc", "s1", "owner", "y"));
    c.close();
    fx.stop();
    let p = project_db(&fx, "p1", 1);
    fx.start();
    fx.stop();
    std::fs::remove_file(fx.path("projects.toml")).expect("delete projects.toml");

    fx.start();
    let h = fx.health();
    // spec question: the spec names no class for this; the test author
    // reads it as a registry problem whose text says the file is missing
    // (the reviewer suggested `registry-missing`).
    let err = h
        .registry_error
        .clone()
        .unwrap_or_else(|| panic!("no registry problem reported: {h:?}"));
    assert!(
        err.to_lowercase().contains("missing"),
        "registry_error {err:?}"
    );
    for f in ["turns.db", "global.db"] {
        let s = store_health(&h, &fx.path(f));
        assert_ne!(
            s.check,
            Some(StoreCheck::Ok),
            "{f} shown ok against a registry that was just re-created"
        );
    }
    // The project the registry knew is not silently forgotten: it is not
    // shown as a healthy store, and the problem stays reported.
    assert!(
        !h.stores
            .iter()
            .any(|s| s.path == p && s.check == Some(StoreCheck::Ok)),
        "{h:?}"
    );
    // Nothing is blocked.
    let mut c = fx.conn();
    c.stored(&turn_body("t3", "cc", "s1", "owner", "z"));
    c.close();
    assert!(
        fx.health().registry_error.is_some(),
        "the problem was cleared by a write"
    );
    fx.stop();
    // spec question: "never moves the recorded head or id on its own" is
    // read as: the daemon does not write a fresh projects.toml baselined on
    // the current stores.
    assert!(
        !fx.path("projects.toml").exists(),
        "a fresh projects.toml was written from the current stores: {}",
        std::fs::read_to_string(fx.path("projects.toml")).unwrap_or_default()
    );
}

#[test]
fn m1_true_first_start_still_works() {
    let mut fx = Fx::new();
    assert_eq!(fx.health().registry_error, None);
    let mut c = fx.conn();
    c.stored(&turn_body("t1", "cc", "s1", "owner", "x"));
    c.close();
    let h = fx.health();
    assert_eq!(h.registry_error, None);
    assert_eq!(
        store_health(&h, &fx.path("turns.db")).check,
        Some(StoreCheck::Ok)
    );
    fx.stop();
    assert!(fx.path("projects.toml").exists());
}

// ---------------------------------------------------------------- M2

/// Append a hand-written entry to the daemon's `projects.toml`.
fn register_raw(fx: &Fx, path: &Path, store_id: &str) {
    let toml = fx.path("projects.toml");
    let mut text = std::fs::read_to_string(&toml).expect("projects.toml");
    if !text.is_empty() && !text.ends_with("\n\n") {
        text.push('\n');
    }
    text.push_str(&format!(
        "[[store]]\npath = \"{}\"\nstore_id = \"{store_id}\"\ncount = 0\n",
        path.to_str().expect("utf-8")
    ));
    std::fs::write(&toml, text).expect("write projects.toml");
}

/// The health entry whose path is exactly `path` (no canonicalisation).
fn exact<'a>(h: &'a phroned::Health, path: &Path) -> Option<&'a phroned::StoreHealth> {
    h.stores.iter().find(|s| s.path == path)
}

fn table_names(p: &Path) -> Vec<String> {
    let c = rusqlite::Connection::open_with_flags(p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open");
    let mut st = c
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .expect("prepare");
    st.query_map([], |r| r.get(0))
        .expect("query")
        .map(|r| r.expect("row"))
        .collect()
}

#[test]
fn m2_non_phrone_files_left_unchanged_and_reported_closed() {
    let mut fx = Fx::new();
    fx.stop();
    let other = fx.dir.path().join("someones-app.db");
    {
        let c = rusqlite::Connection::open(&other).expect("sqlite");
        c.execute_batch("CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT); INSERT INTO notes (body) VALUES ('keep me');")
            .expect("create");
    }
    let empty = fx.dir.path().join("empty.db");
    std::fs::write(&empty, b"").expect("0-byte file");
    register_raw(&fx, &other, "st_other");
    register_raw(&fx, &empty, "st_empty");
    let other_bytes = std::fs::read(&other).expect("read");

    fx.start();
    let h = fx.health();
    for p in [&other, &empty] {
        let s = store_health(&h, p);
        assert!(!s.open, "{} opened as a project store: {s:?}", p.display());
        assert!(
            s.error.is_some(),
            "{}: no error reported: {s:?}",
            p.display()
        );
    }
    fx.stop();
    assert_eq!(
        std::fs::read(&other).expect("read"),
        other_bytes,
        "a foreign SQLite file was written"
    );
    assert_eq!(table_names(&other), vec!["notes".to_string()]);
    assert_eq!(
        std::fs::read(&empty).expect("read"),
        Vec::<u8>::new(),
        "a 0-byte file was written"
    );
}

#[test]
fn m2_alias_of_own_file_not_opened_as_project_store() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    c.stored(&turn_body("t1", "cc", "s1", "owner", "x"));
    c.close();
    fx.stop();
    std::fs::create_dir_all(fx.path("x")).expect("x/");
    let dotdot = fx.home.join("x").join("..").join("turns.db");
    let link = fx.dir.path().join("keys-alias.db");
    std::os::unix::fs::symlink(fx.path("keys.db"), &link).expect("symlink");
    register_raw(&fx, &dotdot, "st_alias1");
    register_raw(&fx, &link, "st_alias2");
    assert!(
        !table_names(&fx.path("keys.db")).contains(&"events".to_string()),
        "precondition"
    );

    fx.start();
    let h = fx.health();
    for p in [&dotdot, &link] {
        if let Some(s) = exact(&h, p) {
            assert!(
                !s.open,
                "alias {} opened as a project store: {s:?}",
                p.display()
            );
            assert!(s.error.is_some(), "alias {}: no error: {s:?}", p.display());
        }
    }
    let mut c = fx.conn();
    c.stored(&turn_body("t2", "cc", "s1", "owner", "y"));
    c.close();
    fx.stop();
    assert!(
        !table_names(&fx.path("keys.db")).contains(&"events".to_string()),
        "keys.db was opened as an event store through a symlink"
    );
    let tl = open_turnlog(&fx.home);
    assert_eq!(tl.store().verify().expect("turns.db verifies").count, 2);
}

// ---------------------------------------------------------------- L4

#[test]
fn l4_registry_save_failure_reported_then_cleared() {
    let fx = Fx::new();
    let mut c = fx.conn();
    c.stored(&turn_body("t1", "cc", "s1", "owner", "x"));
    assert_eq!(fx.health().registry_error, None);
    // Make the next save fail whatever temp name it uses: a non-empty
    // directory where projects.toml goes, so the rename cannot land.
    let toml = fx.path("projects.toml");
    std::fs::remove_file(&toml).expect("rm");
    std::fs::create_dir(&toml).expect("dir at projects.toml");
    std::fs::write(toml.join("keep"), b"x").expect("non-empty");
    c.stored(&turn_body("t2", "cc", "s1", "owner", "y"));
    let err = fx.health().registry_error;
    assert!(err.is_some(), "a failed registry save is not reported");
    // Fixed again: the next save succeeds and the problem clears.
    std::fs::remove_dir_all(&toml).expect("rm dir");
    c.stored(&turn_body("t3", "cc", "s1", "owner", "z"));
    let h = fx.health();
    assert_eq!(
        h.registry_error, None,
        "not cleared after a successful save"
    );
    assert_eq!(
        store_health(&h, &fx.path("turns.db")).check,
        Some(StoreCheck::Ok)
    );
    c.close();
    let r = phrone_core::registry::Registry::load(&toml).expect("saved again");
    assert_eq!(r.entry(&fx.path("turns.db")).expect("entry").count, 3);
}

// ---------------------------------------------------------------- L6

#[test]
#[ignore = "pending(owner-run: needs socket bind)"]
fn l6_stop_returns_when_socket_file_was_removed() {
    let fx = Fx::bare();
    let r = phroned::Daemon::start(fx.config()).expect("start");
    let sock = fx.path("run").join("phrone.sock");
    std::fs::remove_file(&sock).expect("remove socket file");
    bounded(
        Duration::from_secs(5),
        "Running::stop without the socket file",
        move || r.stop(),
    );
    drop(fx);
}

// ---------------------------------------------------------------- L8

fn assert_problems_uri(r: &Resp, name: Option<&str>) {
    let t = r.problem_type();
    match name {
        Some(n) => assert_eq!(t, format!("/problems/{n}"), "{}", r.text()),
        None => assert!(
            t.starts_with("/problems/") && t.len() > 10,
            "type {t:?}: {}",
            r.text()
        ),
    }
}

#[test]
fn l8_problem_types_are_problems_uri_references() {
    let fx = Fx::new();
    let mut c = fx.conn();
    assert_problems_uri(&c.get("/v0/nope"), Some("not-in-subset"));
    assert_problems_uri(
        &c.send(&request(
            "POST",
            "/v0/principles",
            &[("Phrone-Seq", "1".into())],
            Some(&serde_json::json!({})),
        )),
        Some("owner-only"),
    );
    assert_problems_uri(
        &c.turn_seq(None, &turn_body("t1", "cc", "s1", "owner", "x")),
        Some("bad-sequence"),
    );
    c.stored(&turn_body("t1", "cc", "s1", "owner", "x"));
    assert_problems_uri(
        &c.turn(&turn_body("t1", "cc", "s1", "owner", "x")),
        Some("duplicate-turn"),
    );
    let mut bad = turn_body("t9", "cc", "s1", "owner", "x");
    bad["provenance"] = serde_json::json!("human_explicit");
    assert_problems_uri(&c.turn(&bad), Some("core-owned-field"));
    c.close();
    // 411 and 413 (types not named in the spec).
    let mut c = fx.conn();
    assert_problems_uri(
        &c.send(b"POST /v0/turns HTTP/1.1\r\nHost: phrone\r\nPhrone-Seq: 1\r\n\r\n"),
        None,
    );
    c.close();
    let mut c = fx.conn();
    let r = c.send(
        format!(
            "POST /v0/turns HTTP/1.1\r\nHost: phrone\r\nPhrone-Seq: 1\r\nContent-Length: {}\r\n\r\n",
            1024 * 1024 + 1
        )
        .as_bytes(),
    );
    assert_eq!(r.status, 413);
    assert_problems_uri(&r, None);
    drop(c);
    let mut w = fx.conn_as(Some(Peer {
        uid: own_uid().wrapping_add(1),
        pid: 1,
    }));
    assert_problems_uri(&w.get("/v0/health"), Some("wrong-user"));
    w.close();
    let mut n = fx.conn_as(None);
    assert_problems_uri(&n.get("/v0/health"), Some("no-peer-credentials"));
    drop(n);
}
