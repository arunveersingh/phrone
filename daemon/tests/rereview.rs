//! Regression tests for the re-review of wp/D1 (d3206e1), daemon part:
//! N2a (a stale `pending` must not outlive its write), M2 leftovers (hard
//! links to own files; a foreign SQLite file in WAL mode) and the L2 wiring
//! (pending recorded before the turns.db append, head moved after).
//! specs/D1 R17, R3, design §6; decision 051 §5; review L2, M2.

mod common;

use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};

use common::*;
use phrone_core::keys::MasterKey;
use phrone_core::registry::{Registry, StoreCheck};
use phrone_core::turnlog::{NewTurn, Role, Standing};
use phroned::writer::{Job, SharedMaster, TurnJob, Writer};
use serde_json::json;

fn new_turn(id: &str) -> NewTurn {
    NewTurn {
        turn_id: id.to_string(),
        host: "cc".into(),
        session_id: "s1".into(),
        project: "/work/p1".into(),
        role: Role::Owner,
        text: format!("{id} text"),
        // The writer decides the standing; this value is replaced.
        standing: Standing::HumanObserved,
        caller: json!({"uid": 0, "pid": 0, "exe": null, "exe_sha256": null, "verified": false, "conn_id": 0, "conn_seq": 0}),
    }
}

/// Append one turn to `turns.db` behind the daemon's back (stopped).
fn append_behind(home: &Path, id: &str) {
    let mut tl = open_turnlog(home);
    let mut t = new_turn(id);
    t.standing = Standing::Unverified;
    tl.append(t).expect("append behind the daemon");
}

/// The `turns.db` block of projects.toml as text.
fn turns_block(home: &Path) -> String {
    let text = std::fs::read_to_string(home.join("projects.toml")).expect("projects.toml");
    let want = format!(
        "path = \"{}\"",
        home.join("turns.db").to_str().expect("utf-8")
    );
    text.split("[[store]]")
        .find(|b| b.lines().any(|l| l == want))
        .unwrap_or_else(|| panic!("no turns.db block in:\n{text}"))
        .to_string()
}

fn turns_check(fx: &Fx) -> Option<StoreCheck> {
    store_health(&fx.health(), &fx.path("turns.db"))
        .check
        .clone()
}

// ---------------------------------------------------------------- N2a

#[test]
fn n2a_failed_append_resets_pending() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    c.stored(&turn_body("t1", "cc", "s1", "owner", "x"));
    // Another connection holds the write lock: the daemon's append fails
    // after it has recorded the write as pending.
    let lock = rusqlite::Connection::open(fx.path("turns.db")).expect("raw");
    lock.execute_batch("BEGIN IMMEDIATE;")
        .expect("take the write lock");
    let r = c.turn(&turn_body("t2", "cc", "s1", "owner", "y"));
    assert_ne!(r.status, 201, "the append should have failed: {}", r.text());
    lock.execute_batch("ROLLBACK;").expect("release");
    drop(lock);
    let block = turns_block(&fx.home);
    assert!(
        !block.contains("pending"),
        "a pending write outlived its failed append:\n{block}"
    );
    c.close();
    // The consequence: an event written behind the daemon while it is
    // stopped must be reported, not absorbed as the daemon's own.
    fx.stop();
    append_behind(&fx.home, "agent-1");
    fx.start();
    assert_eq!(turns_check(&fx), Some(StoreCheck::Ahead { unrecorded: 1 }));
}

#[test]
fn n2a_stale_pending_reset_at_start_when_store_is_at_recorded_count() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    c.stored(&turn_body("t1", "cc", "s1", "owner", "x"));
    c.close();
    fx.stop();
    // Killed after recording the write as pending, before appending it.
    let mut r = Registry::load(&fx.path("projects.toml")).expect("load");
    r.record_pending(&fx.path("turns.db"), 1)
        .expect("record_pending");
    assert!(turns_block(&fx.home).contains("pending"), "precondition");
    // The next start finds turns.db exactly at its recorded count.
    fx.start();
    assert_eq!(turns_check(&fx), Some(StoreCheck::Ok));
    fx.stop();
    let block = turns_block(&fx.home);
    assert!(
        !block.contains("pending"),
        "a stale pending survived a start with turns.db at its recorded count:\n{block}"
    );
    // So one event written behind the stopped daemon is reported.
    append_behind(&fx.home, "agent-1");
    fx.start();
    assert_eq!(turns_check(&fx), Some(StoreCheck::Ahead { unrecorded: 1 }));
}

// ---------------------------------------------------------------- M2 leftovers

fn register_raw(fx: &Fx, path: &Path, store_id: &str) {
    let toml = fx.path("projects.toml");
    let mut text = std::fs::read_to_string(&toml).expect("projects.toml");
    if !text.is_empty() {
        text.push('\n');
    }
    text.push_str(&format!(
        "[[store]]\npath = \"{}\"\nstore_id = \"{store_id}\"\ncount = 0\n",
        path.to_str().expect("utf-8")
    ));
    std::fs::write(&toml, text).expect("write projects.toml");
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
fn m2_hard_link_to_own_file_not_opened_as_project_store() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    c.stored(&turn_body("t1", "cc", "s1", "owner", "x"));
    c.close();
    fx.stop();
    let links: Vec<(String, std::path::PathBuf)> = ["global.db", "turns.db", "keys.db"]
        .iter()
        .map(|f| {
            let l = fx.dir.path().join(format!("hard-{f}"));
            std::fs::hard_link(fx.path(f), &l).expect("hard link");
            (f.to_string(), l)
        })
        .collect();
    for (f, l) in &links {
        register_raw(&fx, l, &format!("st_hard_{f}"));
    }
    fx.start();
    let h = fx.health();
    for (f, l) in &links {
        // Same device and inode as an own file: never a project store.
        if let Some(s) = h.stores.iter().find(|s| s.path == *l) {
            assert!(
                !s.open,
                "a hard link to {f} was opened as a project store: {s:?}"
            );
            assert!(s.error.is_some(), "hard link to {f}: no error: {s:?}");
        }
    }
    let mut c = fx.conn();
    c.stored(&turn_body("t2", "cc", "s1", "owner", "y"));
    c.close();
    fx.stop();
    assert!(!table_names(&fx.path("keys.db")).contains(&"events".to_string()));
    let tl = open_turnlog(&fx.home);
    assert_eq!(tl.store().verify().expect("turns.db verifies").count, 2);
}

#[test]
fn m2_foreign_wal_database_gets_no_side_files() {
    let mut fx = Fx::new();
    fx.stop();
    let other = fx.dir.path().join("wal-app.db");
    {
        let c = rusqlite::Connection::open(&other).expect("sqlite");
        let mode: String = c
            .query_row("PRAGMA journal_mode=WAL;", [], |r| r.get(0))
            .expect("wal");
        assert_eq!(mode.to_lowercase(), "wal");
        c.execute_batch("CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT); INSERT INTO notes (body) VALUES ('keep me');")
            .expect("create");
    }
    let side = |s: &str| {
        let mut p = other.clone().into_os_string();
        p.push(s);
        std::path::PathBuf::from(p)
    };
    assert!(
        !side("-wal").exists() && !side("-shm").exists(),
        "precondition: closed cleanly"
    );
    let bytes = std::fs::read(&other).expect("read");
    register_raw(&fx, &other, "st_wal");

    fx.start();
    let s = store_health(&fx.health(), &other).clone();
    assert!(!s.open, "{s:?}");
    // While the daemon runs too (side files vanish on the last close).
    assert!(
        !side("-wal").exists(),
        "a -wal file exists while the daemon runs"
    );
    assert!(
        !side("-shm").exists(),
        "a -shm file exists while the daemon runs"
    );
    fx.stop();
    assert!(
        !side("-wal").exists(),
        "a -wal file was created next to a foreign db"
    );
    assert!(
        !side("-shm").exists(),
        "a -shm file was created next to a foreign db"
    );
    assert_eq!(
        std::fs::read(&other).expect("read"),
        bytes,
        "the foreign db changed"
    );
}

// ---------------------------------------------------------------- L2 wiring

#[test]
fn l2_wiring_pending_recorded_before_append_head_moved_after() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    c.stored(&turn_body("t1", "cc", "s1", "owner", "x"));
    c.close();
    fx.stop();
    // The writer on its own, killed right after its next turns.db append.
    let master: Box<dyn MasterKey> = master();
    let shared = SharedMaster(Arc::new(Mutex::new(master)));
    let mut w = Writer::open(&fx.home, shared, CAP);
    w.stop_after_next_append();
    let (tx, rx) = mpsc::channel();
    let (rtx, _rrx) = mpsc::channel();
    tx.send(Job::Turn(
        TurnJob {
            turn: new_turn("t2"),
            occurred_at: None,
            verified: true,
        },
        rtx,
    ))
    .expect("send");
    tx.send(Job::Stop).expect("send");
    drop(tx);
    w.run(rx);
    // As if killed: the event is in turns.db, the registry still records the
    // old head, with the write recorded as pending before it was made.
    assert_eq!(
        open_turnlog(&fx.home)
            .store()
            .verify()
            .expect("verify")
            .count,
        2
    );
    let r = Registry::load(&fx.path("projects.toml")).expect("load");
    assert_eq!(r.entry(&fx.path("turns.db")).expect("entry").count, 1);
    assert!(
        turns_block(&fx.home).contains("pending = 1"),
        "the write was not recorded as pending before the append:\n{}",
        turns_block(&fx.home)
    );
    // Next start: the daemon's own write is not reported, and the head
    // moves on.
    fx.start();
    assert_eq!(turns_check(&fx), Some(StoreCheck::Ok));
    let mut c = fx.conn();
    c.stored(&turn_body("t3", "cc", "s1", "owner", "z"));
    c.close();
    fx.stop();
    let r = Registry::load(&fx.path("projects.toml")).expect("load");
    assert_eq!(r.entry(&fx.path("turns.db")).expect("entry").count, 3);
    assert!(!turns_block(&fx.home).contains("pending"));
}
