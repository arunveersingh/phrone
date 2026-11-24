//! specs/D1 R9 (the caller's binary; decisions 026, 051 §4, 052 Q2) and
//! R10 (identity on every write).

mod common;

use std::time::Duration;

use common::*;
use phrone_core::turnlog::Standing;
use phroned::peer::ExeHasher;

#[test]
fn expected_hash_verified_other_unverified_stored() {
    let mut fx = Fx::new();
    let mut a = fx.conn();
    let ra = a.stored(&turn_body("t1", "cc", "s1", "owner", "from the shim"));
    assert_eq!(ra["standing"], "human_observed");
    a.close();
    let mut b = fx.conn_other();
    let rb = b.stored(&turn_body("t2", "cc", "s1", "owner", "from another binary"));
    assert_eq!(rb["standing"], "unverified");
    b.close();
    let mut c = fx.conn_gone();
    let rc = c.stored(&turn_body("t3", "cc", "s1", "owner", "exe unreadable"));
    assert_eq!(rc["standing"], "unverified");
    c.close();
    let h = fx.health();
    assert_eq!(h.turns.human_observed, 1);
    assert_eq!(h.turns.unverified, 2, "unverified turns counted in health");

    let ts = fx.stored_turns();
    let got: Vec<(&str, Standing, &str)> = ts
        .iter()
        .map(|t| (t.turn_id.as_str(), t.standing, t.text.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("t1", Standing::HumanObserved, "from the shim"),
            ("t2", Standing::Unverified, "from another binary"),
            ("t3", Standing::Unverified, "exe unreadable"),
        ],
        "unverified turns are stored, never dropped"
    );
    assert_eq!(ts[0].caller["verified"], true);
    assert_eq!(ts[1].caller["verified"], false);
    assert_eq!(ts[2].caller["verified"], false);
    // Never human_observed in the store either.
    let st = statements(&fx.path("turns.db"));
    assert_eq!(st[0]["predicate"]["header"]["provenance"], "human_observed");
    assert_eq!(st[1]["predicate"]["header"]["provenance"], "platform");
    assert_eq!(st[2]["predicate"]["header"]["provenance"], "platform");
}

#[test]
fn no_expected_shim_means_unverified() {
    let mut fx = Fx::bare();
    let mut cfg = fx.config();
    cfg.expected_shim = None;
    fx.running = Some(std::sync::Arc::new(
        phroned::Daemon::start_unbound(cfg).expect("start"),
    ));
    let mut c = fx.conn();
    assert_eq!(
        c.stored(&turn_body("t1", "cc", "s1", "owner", "x"))["standing"],
        "unverified"
    );
    c.close();
}

#[test]
fn exe_cache_rehashes_after_file_change() {
    let dir = tempfile::tempdir().expect("dir");
    let f = dir.path().join("phrone");
    std::fs::write(&f, b"version one").expect("write");
    let mut h = ExeHasher::new();
    assert_eq!(h.hash(&f).expect("hash"), sha256(b"version one"));
    assert_eq!(h.hash(&f).expect("hash"), sha256(b"version one"));
    assert_eq!(h.reads(), 1, "an unchanged file was read again");
    // Different size.
    std::fs::write(&f, b"version two, longer").expect("write");
    assert_eq!(h.hash(&f).expect("hash"), sha256(b"version two, longer"));
    assert_eq!(h.reads(), 2);
    // Same size, new content: mtime / ctime change.
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&f, b"version TWO, longer").expect("write");
    assert_eq!(h.hash(&f).expect("hash"), sha256(b"version TWO, longer"));
    assert_eq!(h.reads(), 3);
    // Replaced by another file (new inode) of the same size and content
    // length: re-hashed.
    let g = dir.path().join("other");
    std::fs::write(&g, b"version 2wo, longer").expect("write");
    std::fs::rename(&g, &f).expect("rename");
    assert_eq!(h.hash(&f).expect("hash"), sha256(b"version 2wo, longer"));
    assert_eq!(h.reads(), 4);
    // A missing file is an error, not a stale hash.
    std::fs::remove_file(&f).expect("rm");
    assert!(h.hash(&f).is_err());
}

#[test]
fn caller_recorded_on_every_turn() {
    let mut fx = Fx::new();
    let mut a = fx.conn();
    a.stored(&turn_body("a1", "cc", "s1", "owner", "x"));
    a.stored(&turn_body("a2", "cc", "s1", "agent", "x"));
    a.close();
    let mut b = fx.conn_other();
    b.stored(&turn_body("b1", "cc", "s1", "owner", "x"));
    b.stored(&turn_body("b2", "cc", "s1", "owner", "x"));
    b.stored(&turn_body("b3", "cc", "s1", "owner", "x"));
    b.close();
    let ts = fx.stored_turns();
    assert_eq!(ts.len(), 5);
    let uid = own_uid();
    let key = |c: &serde_json::Value| c["conn_id"].as_u64().expect("conn_id");
    for t in &ts {
        let c = &t.caller;
        for k in [
            "uid",
            "pid",
            "exe",
            "exe_sha256",
            "verified",
            "conn_id",
            "conn_seq",
        ] {
            assert!(c.get(k).is_some(), "{}: caller has no {k}: {c}", t.turn_id);
        }
        assert_eq!(c["uid"], uid);
    }
    let (a1, a2, b1, b2, b3) = (
        &ts[0].caller,
        &ts[1].caller,
        &ts[2].caller,
        &ts[3].caller,
        &ts[4].caller,
    );
    assert_eq!(a1["pid"], SHIM_PID);
    assert_eq!(b1["pid"], OTHER_PID);
    assert_eq!(a1["exe"], fx.shim.to_string_lossy().as_ref());
    assert_eq!(b1["exe"], fx.other.to_string_lossy().as_ref());
    // spec question: the stored form of the hash is not stated; lowercase
    // hex, as the store writes every other hash.
    assert_eq!(a1["exe_sha256"], hex(&fx.shim_hash));
    assert_eq!(
        b1["exe_sha256"],
        hex(&sha256(&std::fs::read(&fx.other).expect("read")))
    );
    assert_eq!(a1["verified"], true);
    assert_eq!(b1["verified"], false);
    // One connection id per connection, sequence numbers as sent.
    assert_eq!(key(a1), key(a2));
    assert_eq!(key(b1), key(b2));
    assert_eq!(key(b2), key(b3));
    assert_ne!(key(a1), key(b1));
    let seqs: Vec<u64> = [a1, a2, b1, b2, b3]
        .iter()
        .map(|c| c["conn_seq"].as_u64().expect("conn_seq"))
        .collect();
    assert_eq!(seqs, vec![1, 2, 1, 2, 3]);
}
