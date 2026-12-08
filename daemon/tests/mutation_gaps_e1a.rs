//! Mutation run 2 gaps for specs/E1a, daemon part (written by the
//! implementer from the mutants, after the independent review):
//! - R12 / design §3: a store whose index cannot be read is skipped,
//!   even while it is open (`Writer::extract`'s skip test);
//! - R10 / D1 R17: a candidate write is recorded as pending in the
//!   registry before the append, and a failed write clears it
//!   (`Writer::write_ledger`), as for `turns.db`.

mod common;

use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};

use common::*;
use phrone_core::keys::MasterKey;
use phrone_core::registry::{Registry, StoreCheck};
use phroned::writer::{ExtractFilter, ExtractReply, Job, SharedMaster, Writer};
use serde_json::{Value, json};

fn extract(c: &mut Conn) -> Resp {
    c.send(&request("POST", "/v0/extract", &[], Some(&json!({}))))
}

/// One session the owner approves (one candidate).
fn approved_session(c: &mut Conn) {
    c.stored(&turn_body(
        "t1",
        "cc",
        "s1",
        "agent",
        "I recommend using WAL mode.",
    ));
    c.stored(&turn_body("t2", "cc", "s1", "owner", "yes"));
}

/// The block of projects.toml for the store at `db`, as text.
fn block(home: &Path, db: &Path) -> String {
    let text = std::fs::read_to_string(home.join("projects.toml")).expect("projects.toml");
    let want = format!("path = \"{}\"", db.to_str().expect("utf-8"));
    text.split("[[store]]")
        .find(|b| b.lines().any(|l| l == want))
        .unwrap_or_else(|| panic!("no block for {} in:\n{text}", db.display()))
        .to_string()
}

fn proposed(db: &Path) -> usize {
    statements(db)
        .iter()
        .filter(|v| v["predicate"]["header"]["kind"] == json!("decision.proposed"))
        .count()
}

fn health_extract(c: &mut Conn) -> Value {
    let r = c.get("/v0/health");
    assert_eq!(r.status, 200, "{}", r.text());
    r.json()["extract"].clone()
}

/// An open `global.db` that cannot be read (another connection holds it
/// exclusively) is skipped like a closed one: counted, nothing written,
/// written on a later run.
#[test]
fn unreadable_index_of_an_open_store_skips_the_session() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    approved_session(&mut c);
    let db = fx.path("global.db");
    let lock = rusqlite::Connection::open(&db).expect("raw");
    lock.execute_batch("PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE;")
        .expect("take the store exclusively");
    let r = extract(&mut c);
    assert_eq!(r.status, 200, "{}", r.text());
    let a = r.json();
    assert_eq!(a["sessions"], json!(0), "the session is skipped: {a}");
    assert_eq!(a["approved"], json!(0), "{a}");
    let h = health_extract(&mut c);
    assert_eq!(h["skipped_sessions"], json!(1), "{h}");
    assert_eq!(h["candidates"], json!(0), "{h}");
    lock.execute_batch("ROLLBACK;").expect("release");
    drop(lock);
    // Readable again: the next run writes it.
    let a = extract(&mut c).json();
    assert_eq!(a["approved"], json!(1), "{a}");
    c.close();
    fx.stop();
    assert_eq!(proposed(&db), 1);
}

/// A candidate write that fails leaves no pending write in the registry,
/// so an event written behind the stopped daemon is still reported.
#[test]
fn failed_candidate_write_clears_pending() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    approved_session(&mut c);
    let db = fx.path("global.db");
    // Reads go on; the daemon's write fails.
    let lock = rusqlite::Connection::open(&db).expect("raw");
    lock.execute_batch("BEGIN IMMEDIATE;")
        .expect("take the write lock");
    let r = extract(&mut c);
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.json()["approved"], json!(0), "{}", r.text());
    lock.execute_batch("ROLLBACK;").expect("release");
    drop(lock);
    let b = block(&fx.home, &db);
    assert!(
        !b.contains("pending"),
        "a pending write outlived its failed append:\n{b}"
    );
    c.close();
    fx.stop();
    assert_eq!(proposed(&db), 0);
    fx.start();
    assert_eq!(store_health(&fx.health(), &db).check, Some(StoreCheck::Ok));
}

/// Killed right after a candidate append: the candidate is in global.db,
/// with no head left over it.
fn killed_after_candidate_append(fx: &mut Fx) -> (std::path::PathBuf, u64) {
    let mut c = fx.conn();
    approved_session(&mut c);
    c.close();
    fx.stop();
    let db = fx.path("global.db");
    let head = Registry::load(&fx.path("projects.toml"))
        .expect("load")
        .entry(&db)
        .expect("entry")
        .count;
    let master: Box<dyn MasterKey> = master();
    let shared = SharedMaster(Arc::new(Mutex::new(master)));
    let mut w = Writer::open(&fx.home, shared, CAP);
    w.stop_after_next_append();
    let (tx, rx) = mpsc::channel();
    let (rtx, _rrx) = mpsc::channel::<ExtractReply>();
    tx.send(Job::Extract {
        filter: ExtractFilter {
            host: None,
            session_id: None,
        },
        reply: rtx,
    })
    .expect("send");
    tx.send(Job::Stop).expect("send");
    drop(tx);
    w.run(rx);
    assert_eq!(proposed(&db), 1, "the candidate was appended");
    (db, head)
}

/// The candidate write is recorded as pending before the append and the
/// head moves only after it: killed in between, the registry shows the
/// old head with `pending = 1` (as for turns.db, D1 R17).
#[test]
fn candidate_write_pending_before_append_head_after() {
    let mut fx = Fx::new();
    let (db, head) = killed_after_candidate_append(&mut fx);
    let r = Registry::load(&fx.path("projects.toml")).expect("load");
    assert_eq!(r.entry(&db).expect("entry").count, head, "old head kept");
    let b = block(&fx.home, &db);
    assert!(
        b.contains("pending = 1"),
        "the write was not recorded as pending before the append:\n{b}"
    );
}

/// After that kill, the next start takes the candidate as the daemon's own
/// write (decision 063, Y28): global.db is `Ok`, its head moves over the
/// candidate and the pending mark is cleared.
#[test]
fn candidate_write_killed_before_head_is_own_at_next_start() {
    let mut fx = Fx::new();
    let (db, head) = killed_after_candidate_append(&mut fx);
    fx.start();
    assert_eq!(store_health(&fx.health(), &db).check, Some(StoreCheck::Ok));
    fx.stop();
    let r = Registry::load(&fx.path("projects.toml")).expect("load");
    assert_eq!(
        r.entry(&db).expect("entry").count,
        head + 1,
        "head moved on"
    );
    let b = block(&fx.home, &db);
    assert!(!b.contains("pending"), "pending cleared at start:\n{b}");
}

/// Decision 063 with re-review N2a: a pending mark on global.db whose write
/// never happened is cleared at start, so a later event written behind the
/// stopped daemon is still reported.
#[test]
fn stale_pending_on_global_db_cleared_at_start() {
    let mut fx = Fx::new();
    fx.stop();
    let db = fx.path("global.db");
    let mut r = Registry::load(&fx.path("projects.toml")).expect("load");
    r.record_pending(&db, 1).expect("record_pending");
    assert!(block(&fx.home, &db).contains("pending"), "precondition");
    fx.start();
    assert_eq!(store_health(&fx.health(), &db).check, Some(StoreCheck::Ok));
    fx.stop();
    let b = block(&fx.home, &db);
    assert!(
        !b.contains("pending"),
        "a stale pending survived a start:\n{b}"
    );
}

// ---------------------------------------------------------------- review round 2

/// Decision 064 (R14b, R16): a session whose content cannot be decrypted
/// is left out; the other session is extracted; health counts the turns
/// left out by the last run (the same 2 again on a second run, not 4).
#[test]
fn review2_f1_unreadable_turns_left_out_and_counted() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    approved_session(&mut c);
    c.stored(&turn_body(
        "u1",
        "cc",
        "s2",
        "agent",
        "I recommend nightly backups.",
    ));
    c.stored(&turn_body("u2", "cc", "s2", "owner", "yes"));
    c.close();
    fx.stop();
    let raw = rusqlite::Connection::open(fx.path("keys.db")).expect("keys.db");
    let n = raw
        .execute(
            "UPDATE keys SET wrapped = randomblob(60) WHERE subject = ?1",
            [phrone_core::turnlog::subject("cc", "s2")],
        )
        .expect("damage the key of cc/s2");
    assert_eq!(n, 1, "precondition: one key row for cc/s2");
    drop(raw);
    fx.start();
    let mut c = fx.conn();
    for run in 1..=2 {
        let r = extract(&mut c);
        assert_eq!(r.status, 200, "run {run}: {}", r.text());
        let a = r.json();
        assert_eq!(a["sessions"], json!(1), "run {run}: {a}");
        let h = health_extract(&mut c);
        assert_eq!(h["unreadable_turns"], json!(2), "run {run}: {h}");
    }
    c.close();
    fx.stop();
    assert_eq!(proposed(&fx.path("global.db")), 1, "only cc/s1's candidate");
}

/// Review round 2, finding 2: the seam stops like a kill. After the first
/// candidate append nothing more is written, not in this session's other
/// items, nor in the next sessions, nor by later jobs.
#[test]
fn review2_f2_seam_stops_everything_after_the_first_append() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    approved_session(&mut c);
    for s in ["s2", "s3"] {
        c.stored(&turn_body(
            &format!("{s}-p"),
            "cc",
            s,
            "agent",
            "- I recommend A\n- I recommend B",
        ));
        c.stored(&turn_body(&format!("{s}-r"), "cc", s, "owner", "yes"));
    }
    c.close();
    fx.stop();
    let db = fx.path("global.db");
    let master: Box<dyn MasterKey> = master();
    let shared = SharedMaster(Arc::new(Mutex::new(master)));
    let mut w = Writer::open(&fx.home, shared, CAP);
    w.stop_after_next_append();
    let (tx, rx) = mpsc::channel();
    for _ in 0..2 {
        let (rtx, _rrx) = mpsc::channel::<ExtractReply>();
        tx.send(Job::Extract {
            filter: ExtractFilter {
                host: None,
                session_id: None,
            },
            reply: rtx,
        })
        .expect("send");
    }
    tx.send(Job::Stop).expect("send");
    drop(tx);
    w.run(rx);
    assert_eq!(proposed(&db), 1, "one append, then stopped as if killed");
}
