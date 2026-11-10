//! Regression tests for the C2 review findings (specs/C2 R2–R5).
//! F1 reserved kind, F2 forget before any key, F3 failed destroy in the same
//! session, F5 unknown key id, F6 unreadable files, F7 key id mismatch.

mod common;

use common::*;
use phrone_core::store::{NewEvent, Store, StoreError};
use serde_json::{Value, json};

fn parse(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).expect("stored bytes are JSON")
}

fn expect_invalid<T>(r: Result<T, StoreError>, what: &str) {
    match r {
        Err(StoreError::Invalid(_)) => {}
        Err(e) => panic!("{what}: expected StoreError::Invalid, got {e:?}"),
        Ok(_) => panic!("{what}: expected StoreError::Invalid, got Ok"),
    }
}

fn forget_event() -> NewEvent {
    NewEvent {
        kind: "anything.else".to_string(),
        actor: actor(),
        provenance: "human_explicit".to_string(),
        occurred_at: None,
        body: json!({}),
    }
}

fn reserved(body: Value) -> NewEvent {
    NewEvent {
        kind: "content.forgotten".to_string(),
        actor: actor(),
        provenance: "human_explicit".to_string(),
        occurred_at: None,
        body,
    }
}

fn key_id_of(s: &Store, seq: u64) -> String {
    let all = s.stored().expect("stored");
    let (_, b) = all.iter().find(|(n, _)| *n == seq).expect("seq");
    parse(b)["predicate"]["body"]["content"]["key_id"]
        .as_str()
        .expect("key_id")
        .to_string()
}

// ---------------------------------------------------------------------------
// F1: `content.forgotten` is reserved for `forget`.
// ---------------------------------------------------------------------------

#[test]
fn f1_append_refuses_reserved_kind() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    let a = s
        .append_content(event(1), "dec-1", &json!({"x": 1}))
        .expect("append_content");
    let kid = key_id_of(&s, a.seq);
    expect_invalid(
        s.append(reserved(json!({"subject": "dec-1", "key_id": kid}))),
        "append of content.forgotten",
    );
    assert_eq!(s.stored().expect("stored").len(), 1, "nothing appended");
    // The key is untouched and the content still readable.
    assert_eq!(s.content(a.seq).expect("content"), Some(json!({"x": 1})));
}

#[test]
fn f1_append_refuses_reserved_kind_without_key_ring() {
    let (_d, p) = temp_db();
    let mut s = det_store(&p);
    expect_invalid(
        s.append(reserved(json!({"subject": "dec-1", "key_id": "key_0"}))),
        "append of content.forgotten (no keys)",
    );
    assert!(s.stored().expect("stored").is_empty());
}

#[test]
fn f1_append_content_refuses_reserved_kind() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    expect_invalid(
        s.append_content(reserved(json!({})), "dec-1", &json!({"x": 1})),
        "append_content of content.forgotten",
    );
    assert!(s.stored().expect("stored").is_empty(), "nothing appended");
    // forget itself still works afterwards.
    s.append_content(event(1), "dec-1", &json!({"x": 1}))
        .expect("append_content");
    assert!(s.forget("dec-1", forget_event()).expect("forget").is_some());
}

#[test]
fn f1_reconcile_ignores_forgotten_event_with_wrong_key_id() {
    // Not constructible through the public API (append refuses the kind,
    // forget always writes the live key id), so the event is crafted in the
    // raw file with a valid chain link.
    let (_d, p) = temp_db();
    let (s1, s2, k1) = {
        let mut s = keyed_store(&p, "a");
        let a = s
            .append_content(event(1), "dec-1", &json!({"one": 1}))
            .expect("1");
        let b = s
            .append_content(event(2), "dec-2", &json!({"two": 2}))
            .expect("2");
        (a.seq, b.seq, key_id_of(&s, a.seq))
    };
    {
        let conn = raw(&p);
        // Subject dec-2 with an unknown key id.
        insert_crafted(
            &conn,
            "evt_crafted1",
            "content.forgotten",
            json!({"subject": "dec-2", "key_id": "key_00000000000000000000000000000000"}),
        );
        // Subject dec-2 with dec-1's key id: matches neither subject's key.
        insert_crafted(
            &conn,
            "evt_crafted2",
            "content.forgotten",
            json!({"subject": "dec-2", "key_id": k1}),
        );
    }
    let s = keyed_store(&p, "b");
    if let Err(e) = s.verify() {
        panic!("crafted log should verify: seq {} {}", e.seq, e.reason);
    }
    assert_eq!(s.content(s1).expect("dec-1"), Some(json!({"one": 1})));
    assert_eq!(s.content(s2).expect("dec-2"), Some(json!({"two": 2})));
    drop(s);
    let kr = keyring(&keys_path(&p), 7);
    assert!(!kr.is_forgotten("dec-1").expect("dec-1"));
    assert!(!kr.is_forgotten("dec-2").expect("dec-2"));
}

// ---------------------------------------------------------------------------
// F2: forgetting a subject that has no key yet.
// ---------------------------------------------------------------------------

#[test]
fn f2_forget_subject_without_key_appends_and_blocks_later_content() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    let f = s
        .forget("never-written", forget_event())
        .expect("forget")
        .expect("an event is appended");
    let st = parse(&s.stored().expect("stored")[0].1);
    assert_eq!(f.seq, 1);
    assert_eq!(
        st["predicate"]["header"]["kind"],
        json!("content.forgotten")
    );
    assert_eq!(st["predicate"]["body"]["subject"], json!("never-written"));
    expect_invalid(
        s.append_content(event(2), "never-written", &json!({"x": 1})),
        "append_content after forget of an unkeyed subject",
    );
    assert_eq!(s.stored().expect("stored").len(), 1);
    // Also after reopen.
    drop(s);
    let mut s = keyed_store(&p, "b");
    expect_invalid(
        s.append_content(event(3), "never-written", &json!({"x": 1})),
        "append_content after reopen",
    );
}

// ---------------------------------------------------------------------------
// F3: a failed destroy still forgets within the same session.
// ---------------------------------------------------------------------------

#[test]
fn f3_failed_destroy_blocks_content_in_same_session() {
    let d = tempfile::tempdir().expect("dir");
    let (db, kp) = split_paths(d.path());
    let mut s = keyed_store_at(&db, &kp, "a");
    let a1 = s
        .append_content(event(1), "dec-1", &json!({"x": 1}))
        .expect("1");
    let a2 = s
        .append_content(event(2), "dec-1", &json!({"x": 2}))
        .expect("2");
    let b = s
        .append_content(event(3), "dec-2", &json!({"y": 1}))
        .expect("3");

    let mut ro = ReadOnlyKeys::new(&kp);
    assert!(
        s.forget("dec-1", forget_event()).is_err(),
        "forget with a read-only key ring must fail"
    );
    // Before any reopen:
    expect_invalid(
        s.append_content(event(4), "dec-1", &json!({"x": 3})),
        "append_content after failed destroy",
    );
    assert_eq!(s.content(a1.seq).expect("content a1"), None);
    assert_eq!(s.content(a2.seq).expect("content a2"), None);
    // Other subjects stay readable.
    assert_eq!(s.content(b.seq).expect("content b"), Some(json!({"y": 1})));
    drop(s);
    ro.restore();
}

// ---------------------------------------------------------------------------
// F5: a key id the ring does not know is an error, not "forgotten".
// ---------------------------------------------------------------------------

#[test]
fn f5_unknown_key_id_is_an_error() {
    let d = tempfile::tempdir().expect("dir");
    let db = d.path().join("project.db");
    let seq = {
        let mut s = keyed_store_at(&db, &d.path().join("keys.db"), "a");
        s.append_content(event(1), "dec-1", &json!({"x": 1}))
            .expect("append_content")
            .seq
    };
    let s = keyed_store_at(&db, &d.path().join("other-keys.db"), "b");
    let r = s.content(seq);
    assert!(r.is_err(), "unknown key id: content gave {r:?}");
}

// ---------------------------------------------------------------------------
// F6: an unreadable store file is an error, not "not found".
// ---------------------------------------------------------------------------

#[test]
fn f6_plaintext_in_files_errs_on_unreadable_db() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    s.append(event(1)).expect("append");
    let _guard = Unreadable::new(&p);
    let r = s.plaintext_in_files("hello-1");
    assert!(r.is_err(), "unreadable db: plaintext_in_files gave {r:?}");
}

#[test]
fn f6_plaintext_in_files_errs_on_unreadable_keys_db() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    s.append_content(event(1), "dec-1", &json!({"x": 1}))
        .expect("append_content");
    let _guard = Unreadable::new(&keys_path(&p));
    let r = s.plaintext_in_files("anything");
    assert!(
        r.is_err(),
        "unreadable keys.db: plaintext_in_files gave {r:?}"
    );
}

// ---------------------------------------------------------------------------
// F7: body.content.key_id must match header.payload_key_id.
// ---------------------------------------------------------------------------

fn tamper_key_ids(edit: impl Fn(&mut Value, &str)) {
    let (_d, p) = temp_db();
    let (s1, k2) = {
        let mut s = keyed_store(&p, "a");
        let b = s
            .append_content(event(1), "dec-2", &json!({"other": 1}))
            .expect("dec-2");
        let a = s
            .append_content(event(2), "dec-1", &json!({"x": 1}))
            .expect("dec-1");
        (a.seq, key_id_of(&s, b.seq))
    };
    {
        let conn = raw(&p);
        drop_triggers(&conn);
        let mut st = statement(&conn, s1 as i64);
        edit(&mut st, &k2);
        put_statement_with_fresh_digest(&conn, s1 as i64, st);
    }
    let s = keyed_store(&p, "b");
    if let Err(e) = s.verify() {
        panic!(
            "tampered head should still verify: seq {} {}",
            e.seq, e.reason
        );
    }
    let r = s.content(s1);
    assert!(r.is_err(), "key id mismatch: content gave {r:?}");
}

#[test]
fn f7_header_payload_key_id_differs_from_body() {
    tamper_key_ids(|st, other| {
        st["predicate"]["header"]["payload_key_id"] = json!(other);
    });
}

#[test]
fn f7_header_payload_key_id_null_with_content() {
    tamper_key_ids(|st, _| {
        st["predicate"]["header"]["payload_key_id"] = Value::Null;
    });
}

#[test]
fn f7_body_key_id_differs_from_header() {
    tamper_key_ids(|st, other| {
        st["predicate"]["body"]["content"]["key_id"] = json!(other);
    });
}

// ---------------------------------------------------------------------------
// Mutation gaps (after the review fixes).
// ---------------------------------------------------------------------------

fn last_statement(s: &Store) -> Value {
    parse(&s.stored().expect("stored").last().expect("events").1)
}

#[test]
fn m1_crash_while_forgetting_unkeyed_subject_is_reconciled() {
    let d = tempfile::tempdir().expect("dir");
    let (db, kp) = split_paths(d.path());
    let mut s = keyed_store_at(&db, &kp, "a");
    // Make sure keys.db exists with a row, so the read-only switch bites.
    s.append_content(event(1), "dec-1", &json!({"x": 1}))
        .expect("append_content");

    let mut ro = ReadOnlyKeys::new(&kp);
    assert!(
        s.forget("never-written", forget_event()).is_err(),
        "forget with a read-only key ring must fail"
    );
    let st = last_statement(&s);
    assert_eq!(
        st["predicate"]["header"]["kind"],
        json!("content.forgotten")
    );
    assert_eq!(st["predicate"]["body"]["subject"], json!("never-written"));
    expect_invalid(
        s.append_content(event(2), "never-written", &json!({"x": 2})),
        "append_content in the same session",
    );
    drop(s);
    ro.restore();

    let mut s = keyed_store_at(&db, &kp, "b");
    expect_invalid(
        s.append_content(event(3), "never-written", &json!({"x": 3})),
        "append_content after reopen",
    );
    drop(s);
    let kr = keyring(&kp, 7);
    assert!(kr.is_forgotten("never-written").expect("is_forgotten"));
    assert!(!kr.is_forgotten("dec-1").expect("dec-1 untouched"));
}

#[test]
fn m2_tombstone_key_ids_are_distinct_and_well_formed() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    let mut ids = Vec::new();
    for subj in ["ghost-1", "ghost-2"] {
        s.forget(subj, forget_event())
            .expect("forget")
            .expect("an event is appended");
        let st = last_statement(&s);
        assert_eq!(st["predicate"]["body"]["subject"], json!(subj));
        let kid = st["predicate"]["body"]["key_id"]
            .as_str()
            .expect("key_id string")
            .to_string();
        assert!(
            kid.starts_with("key_") && is_lower_hex(&kid["key_".len()..], 16),
            "tombstone key_id format: {kid}"
        );
        ids.push(kid);
    }
    assert_ne!(ids[0], ids[1], "tombstone key ids must differ");
    for subj in ["ghost-1", "ghost-2"] {
        expect_invalid(
            s.append_content(event(9), subj, &json!({})),
            &format!("append_content {subj}"),
        );
    }
    drop(s);
    let mut s = keyed_store(&p, "b");
    for subj in ["ghost-1", "ghost-2"] {
        expect_invalid(
            s.append_content(event(10), subj, &json!({})),
            &format!("append_content {subj} after reopen"),
        );
    }
    drop(s);
    let kr = keyring(&keys_path(&p), 7);
    assert!(kr.is_forgotten("ghost-1").expect("ghost-1"));
    assert!(kr.is_forgotten("ghost-2").expect("ghost-2"));
}

#[test]
fn m3_forget_body_keeps_caller_fields() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    let a = s
        .append_content(event(1), "dec-1", &json!({"x": 1}))
        .expect("append_content");
    let kid = key_id_of(&s, a.seq);
    let mut ev = forget_event();
    ev.body = json!({"reason": "privacy"});
    s.forget("dec-1", ev).expect("forget").expect("appended");
    let body = &last_statement(&s)["predicate"]["body"];
    assert_eq!(
        body,
        &json!({"reason": "privacy", "subject": "dec-1", "key_id": kid})
    );
}

#[test]
fn m4_tampered_destroyed_flag_counts_as_forgotten() {
    let (_d, p) = temp_db();
    let (a1, a2) = {
        let mut s = keyed_store(&p, "a");
        let a1 = s
            .append_content(event(1), "dec-1", &json!({"x": 1}))
            .expect("1");
        let a2 = s
            .append_content(event(2), "dec-1", &json!({"x": 2}))
            .expect("2");
        (a1.seq, a2.seq)
    };
    let n = raw(&keys_path(&p))
        .execute("UPDATE keys SET destroyed = 1 WHERE subject = 'dec-1'", [])
        .expect("tamper");
    assert_eq!(n, 1);
    assert!(
        !wrapped_of(&keys_path(&p), "dec-1").iter().all(|b| *b == 0),
        "precondition: wrapped bytes left in place"
    );

    let s = keyed_store(&p, "b");
    assert_eq!(s.content(a1).expect("content a1"), None);
    assert_eq!(s.content(a2).expect("content a2"), None);
    drop(s);
    let mut kr = keyring(&keys_path(&p), 7);
    assert!(matches!(
        kr.key_for("dec-1"),
        Err(phrone_core::keys::KeyError::Destroyed(_))
    ));
}
