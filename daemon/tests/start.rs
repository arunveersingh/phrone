//! specs/D1 R3 (start-up; C2b R3, C3 R11b): a wrong master is refused
//! before any write; a store that fails to open or verify is kept closed,
//! reported in health, and never written; the daemon still starts.

mod common;

use common::*;
use phrone_core::keys::testing::FixedMasterKey;
use phroned::{Config, Daemon, StartError};

#[test]
fn wrong_master_refused_before_any_write() {
    let mut fx = Fx::new();
    fx.stop();
    let p = project_db(&fx, "p1", 1);
    fx.start();
    {
        let mut c = fx.conn();
        c.stored(&turn_body("t1", "cc", "s1", "owner", "x"));
        c.close();
    }
    fx.stop();
    let files = ["global.db", "turns.db", "keys.db", "projects.toml"];
    let bytes = |fx: &Fx| -> Vec<Vec<u8>> {
        files
            .iter()
            .map(|f| std::fs::read(fx.path(f)).expect("read"))
            .chain(std::iter::once(std::fs::read(&p).expect("project")))
            .collect()
    };
    let before = bytes(&fx);
    let cfg = Config {
        home: fx.home.clone(),
        master: Box::new(FixedMasterKey([MASTER ^ 0xff; 32])),
        peers: Box::new(fx.peers.clone()),
        expected_shim: Some(fx.shim_hash),
        cap: CAP,
        anchor: None,
    };
    match Daemon::start_unbound(cfg) {
        Err(StartError::WrongMaster) => {}
        Err(e) => panic!("expected WrongMaster, got {e:?}"),
        Ok(_) => panic!("started with the wrong master key"),
    }
    assert_eq!(bytes(&fx), before, "a file changed under the wrong master");
    // The lock was released: the right master starts again.
    fx.start();
}

#[test]
fn unverifiable_store_closed_reported_never_written() {
    let mut fx = Fx::bare();
    // Create the home with a first start, register a project, then break
    // its chain.
    fx.start();
    fx.stop();
    let good = project_db(&fx, "good", 2);
    let bad = project_db(&fx, "bad", 3);
    {
        let c = rusqlite::Connection::open(&bad).expect("raw");
        let names: Vec<String> = {
            let mut st = c
                .prepare(
                    "SELECT name FROM sqlite_master WHERE type = 'trigger' AND tbl_name = 'events'",
                )
                .expect("prepare");
            st.query_map([], |r| r.get(0))
                .expect("query")
                .map(|r| r.expect("row"))
                .collect()
        };
        for n in names {
            c.execute_batch(&format!("DROP TRIGGER \"{n}\";"))
                .expect("drop trigger");
        }
        let b: Vec<u8> = c
            .query_row("SELECT bytes FROM events WHERE seq = 2", [], |r| r.get(0))
            .expect("bytes");
        let mut v: serde_json::Value = serde_json::from_slice(&b).expect("json");
        v["predicate"]["header"]["occurred_at"] = serde_json::json!("1999-01-01T00:00:00.000Z");
        let nb = phrone_core::jcs::canonical(&v);
        let h = sha256(&nb).to_vec();
        c.execute(
            "UPDATE events SET bytes = ?1, hash = ?2 WHERE seq = 2",
            rusqlite::params![nb, h],
        )
        .expect("tamper");
    }
    let bad_rows = rows(&bad);
    let good_rows = rows(&good);

    fx.start();
    let h = fx.health();
    let b = store_health(&h, &bad);
    assert!(!b.open, "an unverifiable store is open: {b:?}");
    assert!(
        b.error.as_deref().is_some_and(|e| !e.is_empty()),
        "no error reported for the closed store: {b:?}"
    );
    let g = store_health(&h, &good);
    assert!(g.open, "the good store is closed: {g:?}");
    assert_eq!(g.error, None);
    // The daemon serves anyway.
    let mut c = fx.conn();
    c.stored(&turn_body("t1", "cc", "s1", "owner", "still serving"));
    let r = c.get("/v0/health");
    assert_eq!(r.status, 200);
    c.close();
    fx.stop();
    assert_eq!(rows(&bad), bad_rows, "the closed store was written");
    assert_eq!(
        rows(&good),
        good_rows,
        "a project db was written over the socket"
    );
}

#[test]
fn unopenable_store_closed_reported() {
    let mut fx = Fx::bare();
    fx.start();
    fx.stop();
    let p = project_db(&fx, "junk", 1);
    std::fs::write(&p, b"this is not a sqlite file at all, just junk bytes....").expect("junk");
    fx.start();
    let h = fx.health();
    let s = store_health(&h, &p);
    assert!(!s.open, "{s:?}");
    assert!(s.error.is_some(), "{s:?}");
    fx.stop();
    assert_eq!(
        std::fs::read(&p).expect("read"),
        b"this is not a sqlite file at all, just junk bytes....".to_vec(),
        "the daemon wrote to an unopenable store"
    );
}
