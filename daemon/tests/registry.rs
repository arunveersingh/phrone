//! specs/D1 R17 (registry and store check; decisions 036 §1, 051 §5,
//! 052 Q7, Q8; T3) and R19 against the daemon: a mismatch is reported in
//! health, nothing is blocked, and the daemon never rebaselines it.

mod common;

use common::*;
use phrone_core::registry::{Registry, StoreCheck};

// spec question: R17 also says "and in the daemon log"; the spec names no
// log location or interface, so the log half is not tested here.
#[test]
fn mismatch_reported_in_health_and_log_nothing_blocked() {
    let mut fx = Fx::bare();
    fx.start();
    fx.stop();
    let ok = project_db(&fx, "fine", 2);
    let ahead = project_db(&fx, "ahead", 2);
    let cut = project_db(&fx, "cut", 3);
    let gone = project_db(&fx, "gone", 1);
    let swapped = project_db(&fx, "swapped", 2);
    // Ahead: an event the registry did not record, written outside phroned
    // but claiming phroned as its actor (design §6).
    ledger_propose(&fx, &ahead, "written behind phroned's back");
    // Truncated.
    {
        let c = rusqlite::Connection::open(&cut).expect("raw");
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
                .expect("drop");
        }
        c.execute("DELETE FROM events WHERE seq = 3", [])
            .expect("cut");
    }
    // Missing.
    std::fs::remove_file(&gone).expect("rm");
    // Swapped for another store with another id.
    let recorded_id = Registry::load(&fx.path("projects.toml"))
        .expect("load")
        .entry(&swapped)
        .expect("entry")
        .store_id
        .clone();
    {
        let tmp = fx.dir.path().join("intruder.db");
        drop(phrone_core::store::Store::open(&tmp).expect("new store"));
        std::fs::rename(&tmp, &swapped).expect("swap");
    }
    let toml_before = std::fs::read(fx.path("projects.toml")).expect("toml");

    fx.start();
    let h = fx.health();
    assert_eq!(store_health(&h, &ok).check, Some(StoreCheck::Ok));
    assert_eq!(
        store_health(&h, &ahead).check,
        Some(StoreCheck::Ahead { unrecorded: 1 }),
        "even when the extra event claims to be phroned's"
    );
    assert_eq!(
        store_health(&h, &cut).check,
        Some(StoreCheck::HistoryDiffers { at: 3 })
    );
    assert_eq!(store_health(&h, &gone).check, Some(StoreCheck::Missing));
    match &store_health(&h, &swapped).check {
        Some(StoreCheck::IdDiffers { recorded, found }) => {
            assert_eq!(recorded, &recorded_id);
            assert_ne!(found, &recorded_id);
        }
        other => panic!("swapped store: {other:?}"),
    }
    // Nothing is blocked.
    let mut c = fx.conn();
    c.stored(&turn_body("t1", "cc", "s1", "owner", "still accepted"));
    assert_eq!(c.get("/v0/health").status, 200);
    c.close();
    fx.stop();
    // The daemon did not move the project entries to match.
    let after = Registry::load(&fx.path("projects.toml")).expect("load");
    let before = {
        let tmp = fx.dir.path().join("before.toml");
        std::fs::write(&tmp, &toml_before).expect("write");
        Registry::load(&tmp).expect("load before")
    };
    for p in [&ok, &ahead, &cut, &gone, &swapped] {
        assert_eq!(
            after.entry(p),
            before.entry(p),
            "entry of {} moved",
            p.display()
        );
    }
}

#[test]
fn own_writes_move_recorded_head_store_stays_ok() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    for i in 0..3 {
        c.stored(&turn_body(&format!("t{i}"), "cc", "s1", "owner", "x"));
    }
    c.close();
    let turns = fx.path("turns.db");
    let h = fx.health();
    let s = store_health(&h, &turns);
    assert_eq!(s.count, 3);
    assert_eq!(
        s.check,
        Some(StoreCheck::Ok),
        "after the daemon's own writes"
    );
    assert!(
        s.store_id
            .as_deref()
            .is_some_and(|id| id.starts_with("st_"))
    );
    fx.stop();
    let r = Registry::load(&fx.path("projects.toml")).expect("load");
    let e = r.entry(&turns).expect("turns.db is registered");
    assert_eq!(e.count, 3, "registry head moved after each own write");
    let g = r
        .entry(&fx.path("global.db"))
        .expect("global.db is registered");
    assert_eq!(g.count, 0);
    // Restart: still Ok.
    fx.start();
    assert_eq!(
        store_health(&fx.health(), &turns).check,
        Some(StoreCheck::Ok)
    );
}

#[test]
fn unreadable_registry_reported_never_overwritten() {
    let mut fx = Fx::bare();
    fx.start();
    fx.stop();
    let bad = b"[[store]]\npath = \"/x\" # comment, outside the subset\n".to_vec();
    std::fs::write(fx.path("projects.toml"), &bad).expect("write");
    fx.start();
    let h = fx.health();
    assert!(
        h.registry_error.is_some(),
        "registry-unreadable not reported: {h:?}"
    );
    let mut c = fx.conn();
    c.stored(&turn_body("t1", "cc", "s1", "owner", "x"));
    c.close();
    fx.stop();
    assert_eq!(
        std::fs::read(fx.path("projects.toml")).expect("read"),
        bad,
        "a damaged projects.toml was overwritten"
    );
}
