//! specs/C2 R2 (encrypt before storing), R3 (read), R4 (forget, crash
//! safety), R5 (no plaintext in files). Decisions 005, 038, 039, 041;
//! invariant I6; record spec §3–4; threats T9, T10, T11.

// Rust 1.97 clippy prefers `is_multiple_of`; the assertion text stays as the
// test author wrote it (changing an assertion line needs the owner trailer).
#![allow(clippy::manual_is_multiple_of)]

mod common;

use common::*;
use phrone_core::store::{NewEvent, Store, StoreError};
use serde_json::{Value, json};

fn parse(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).expect("stored bytes are JSON")
}

fn stored_statement(s: &Store, seq: u64) -> Value {
    let all = s.stored().expect("stored");
    let (_, b) = all
        .iter()
        .find(|(n, _)| *n == seq)
        .unwrap_or_else(|| panic!("no seq {seq}"));
    parse(b)
}

fn verify_ok(s: &Store) {
    if let Err(e) = s.verify() {
        panic!("verify failed at seq {}: {}", e.seq, e.reason);
    }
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
        kind: "anything.else".to_string(), // overridden to content.forgotten
        actor: actor(),
        provenance: "human_explicit".to_string(),
        occurred_at: None,
        body: json!({}),
    }
}

const SECRET: &str = "phrone-secret-plaintext-\u{00e9}\u{20ac}-42";

fn secret_content(tag: &str) -> Value {
    json!({"text": format!("{SECRET}-{tag}"), "nested": {"list": [1, 2.5, {"k": "v"}]}})
}

// ---------------------------------------------------------------------------
// R2: the stored shape.
// ---------------------------------------------------------------------------

#[test]
fn r2_append_content_stores_ciphertext_shape() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    let a = s
        .append_content(event(1), "dec-1", &secret_content("x"))
        .expect("append_content");
    let st = stored_statement(&s, a.seq);
    let c = &st["predicate"]["body"]["content"];
    let obj = c.as_object().expect("body.content is an object");
    let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["ct", "key_id", "nonce"]);

    let key_id = c["key_id"].as_str().expect("key_id string");
    assert!(key_id.starts_with("key_") && is_lower_hex(&key_id[4..], 16));
    let nonce = c["nonce"].as_str().expect("nonce string");
    assert!(is_lower_hex(nonce, 24), "nonce is 24 bytes lowercase hex");
    let ct = c["ct"].as_str().expect("ct string");
    assert!(ct.len() >= 2 * 16 && ct.len() % 2 == 0, "ct has a tag");
    assert!(is_lower_hex(ct, ct.len() / 2), "ct is lowercase hex");

    assert_eq!(st["predicate"]["header"]["payload_key_id"], json!(key_id));
    assert_eq!(
        st["predicate"]["header"]["kind"],
        json!("decision_point.opened")
    );
    verify_ok(&s);
}

#[test]
fn r2_key_id_matches_key_ring() {
    let (_d, p) = temp_db();
    let a = {
        let mut s = keyed_store(&p, "a");
        s.append_content(event(1), "dec-1", &secret_content("x"))
            .expect("append_content")
    };
    let st = parse(&raw_bytes(&raw(&p), a.seq as i64));
    let mut kr = keyring(&keys_path(&p), 7);
    let (kid, _) = kr.key_for("dec-1").expect("key_for");
    assert_eq!(st["predicate"]["body"]["content"]["key_id"], json!(kid));
}

#[test]
fn r2_same_subject_same_key_fresh_nonce_other_subject_other_key() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    let c = secret_content("same");
    let a1 = s.append_content(event(1), "dec-1", &c).expect("1");
    let a2 = s.append_content(event(2), "dec-1", &c).expect("2");
    let a3 = s.append_content(event(3), "dec-2", &c).expect("3");
    let c1 = stored_statement(&s, a1.seq)["predicate"]["body"]["content"].clone();
    let c2 = stored_statement(&s, a2.seq)["predicate"]["body"]["content"].clone();
    let c3 = stored_statement(&s, a3.seq)["predicate"]["body"]["content"].clone();
    assert_eq!(c1["key_id"], c2["key_id"]);
    assert_ne!(c1["nonce"], c2["nonce"], "nonce must be fresh per event");
    assert_ne!(c1["ct"], c2["ct"]);
    assert_ne!(c1["key_id"], c3["key_id"]);
}

#[test]
fn r2_plain_append_has_null_payload_key_id() {
    let (_d, p) = temp_db();
    // Both with and without a key ring.
    let mut s = det_store(&p);
    s.append(event(1)).expect("append");
    let st = parse(&s.stored().expect("stored")[0].1);
    assert_eq!(
        st["predicate"]["header"].get("payload_key_id"),
        Some(&Value::Null)
    );
    drop(s);

    let (_d2, p2) = temp_db();
    let mut s = keyed_store(&p2, "a");
    s.append(event(1)).expect("append");
    let st = parse(&s.stored().expect("stored")[0].1);
    assert_eq!(
        st["predicate"]["header"].get("payload_key_id"),
        Some(&Value::Null)
    );
}

#[test]
fn r2_plaintext_not_in_stored_or_files() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    for i in 1..=3 {
        s.append_content(
            event(i),
            &format!("dec-{i}"),
            &secret_content(&i.to_string()),
        )
        .expect("append_content");
    }
    for (seq, b) in s.stored().expect("stored") {
        assert!(
            !contains_bytes(&b, SECRET.as_bytes()),
            "plaintext in stored bytes of seq {seq}"
        );
    }
    verify_ok(&s);
    let check = |when: &str| {
        for f in [p.clone(), keys_path(&p)] {
            if let Some(hit) = file_holding(&f, SECRET.as_bytes()) {
                panic!("plaintext in {} ({when})", hit.display());
            }
        }
    };
    check("store open");
    assert!(!s.plaintext_in_files(SECRET).expect("scan"));
    drop(s);
    check("store closed");
}

#[test]
fn r2_append_content_rejects_non_object_body() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    let mut ev = event(1);
    ev.body = json!([1, 2]);
    expect_invalid(
        s.append_content(ev, "dec-1", &json!({"x": 1})),
        "array body",
    );
    assert!(s.stored().expect("stored").is_empty());
}

// ---------------------------------------------------------------------------
// R3: read back.
// ---------------------------------------------------------------------------

#[test]
fn r3_content_roundtrips() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    let cases = [
        json!({"text": "plain"}),
        json!({"z": {"y": [1, {"x": null, "w": true}], "v": -3.25}, "a": "\u{1F600} \u{00fc} \u{4e2d}\u{6587}"}),
        json!("a bare string \u{20ac}"),
        json!([1, "two", {"three": 3}]),
    ];
    let mut seqs = Vec::new();
    for (i, c) in cases.iter().enumerate() {
        let a = s
            .append_content(event(i as u64 + 1), "dec-1", c)
            .expect("append_content");
        seqs.push(a.seq);
    }
    for (seq, c) in seqs.iter().zip(cases.iter()) {
        assert_eq!(
            s.content(*seq).expect("content").as_ref(),
            Some(c),
            "seq {seq}"
        );
    }
    drop(s);
    // After reopen (keys persist).
    let s = keyed_store(&p, "b");
    for (seq, c) in seqs.iter().zip(cases.iter()) {
        assert_eq!(
            s.content(*seq).expect("content").as_ref(),
            Some(c),
            "reopened seq {seq}"
        );
    }
}

#[test]
fn r3_content_none_for_plain_events() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    let a = s.append(event(1)).expect("append");
    let b = s
        .append_content(event(2), "dec-1", &json!({"x": 1}))
        .expect("append_content");
    assert_eq!(s.content(a.seq).expect("content"), None);
    assert_eq!(s.content(b.seq).expect("content"), Some(json!({"x": 1})));
}

#[test]
fn r3_tampered_ciphertext_is_an_error() {
    let (_d, p) = temp_db();
    let seq = {
        let mut s = keyed_store(&p, "a");
        s.append_content(event(1), "dec-1", &secret_content("t"))
            .expect("append_content")
            .seq
    };
    {
        let conn = raw(&p);
        drop_triggers(&conn);
        let mut st = statement(&conn, seq as i64);
        let ct = st["predicate"]["body"]["content"]["ct"]
            .as_str()
            .expect("ct")
            .to_string();
        // Flip the first hex digit (stays lowercase hex).
        let first = if ct.starts_with('0') { "1" } else { "0" };
        let tampered = format!("{first}{}", &ct[1..]);
        st["predicate"]["body"]["content"]["ct"] = json!(tampered);
        put_statement_with_fresh_digest(&conn, seq as i64, st);
    }
    let s = keyed_store(&p, "b");
    // The single event is the head, so the chain itself still verifies;
    // only decryption can catch the change.
    verify_ok(&s);
    let r = s.content(seq);
    assert!(r.is_err(), "tampered ciphertext: content gave {r:?}");
}

#[test]
fn r3_tampered_nonce_is_an_error() {
    let (_d, p) = temp_db();
    let seq = {
        let mut s = keyed_store(&p, "a");
        s.append_content(event(1), "dec-1", &secret_content("t"))
            .expect("append_content")
            .seq
    };
    {
        let conn = raw(&p);
        drop_triggers(&conn);
        let mut st = statement(&conn, seq as i64);
        let nonce = st["predicate"]["body"]["content"]["nonce"]
            .as_str()
            .expect("nonce")
            .to_string();
        let first = if nonce.starts_with('0') { "1" } else { "0" };
        st["predicate"]["body"]["content"]["nonce"] = json!(format!("{first}{}", &nonce[1..]));
        put_statement_with_fresh_digest(&conn, seq as i64, st);
    }
    let s = keyed_store(&p, "b");
    assert!(s.content(seq).is_err());
}

#[test]
fn r3_ciphertext_moved_to_other_subject_is_an_error() {
    // AAD binds key_id and subject: a ciphertext copied into an event that
    // names another key must not decrypt.
    let (_d, p) = temp_db();
    let (s1, s2) = {
        let mut s = keyed_store(&p, "a");
        let a = s
            .append_content(event(1), "dec-1", &secret_content("1"))
            .expect("1");
        let b = s
            .append_content(event(2), "dec-2", &secret_content("2"))
            .expect("2");
        (a.seq, b.seq)
    };
    {
        let conn = raw(&p);
        drop_triggers(&conn);
        let c1 = statement(&conn, s1 as i64)["predicate"]["body"]["content"].clone();
        let mut st2 = statement(&conn, s2 as i64);
        st2["predicate"]["body"]["content"]["nonce"] = c1["nonce"].clone();
        st2["predicate"]["body"]["content"]["ct"] = c1["ct"].clone();
        put_statement_with_fresh_digest(&conn, s2 as i64, st2);
    }
    let s = keyed_store(&p, "b");
    assert!(s.content(s2).is_err());
    assert!(s.content(s1).expect("untouched").is_some());
}

// ---------------------------------------------------------------------------
// R4: forget.
// ---------------------------------------------------------------------------

#[test]
fn r4_forget_appends_event_and_shreds_subject() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    let a1 = s
        .append_content(event(1), "dec-1", &secret_content("1a"))
        .expect("1a");
    let b1 = s
        .append_content(event(2), "dec-2", &secret_content("2a"))
        .expect("2a");
    let a2 = s
        .append_content(event(3), "dec-1", &secret_content("1b"))
        .expect("1b");
    let kid = stored_statement(&s, a1.seq)["predicate"]["body"]["content"]["key_id"].clone();

    let f = s
        .forget("dec-1", forget_event())
        .expect("forget")
        .expect("first forget appends");
    assert_eq!(f.seq, 4);
    let st = stored_statement(&s, f.seq);
    assert_eq!(
        st["predicate"]["header"]["kind"],
        json!("content.forgotten")
    );
    assert_eq!(st["predicate"]["body"]["subject"], json!("dec-1"));
    assert_eq!(st["predicate"]["body"]["key_id"], kid);

    assert_eq!(s.content(a1.seq).expect("a1"), None);
    assert_eq!(s.content(a2.seq).expect("a2"), None);
    assert_eq!(s.content(b1.seq).expect("b1"), Some(secret_content("2a")));
    verify_ok(&s);
    assert_eq!(s.verify().expect("verify").count, 4);
}

#[test]
fn r4_after_forget_append_content_refused() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    s.append_content(event(1), "dec-1", &json!({"x": 1}))
        .expect("append_content");
    s.forget("dec-1", forget_event()).expect("forget");
    let before = s.stored().expect("stored").len();
    expect_invalid(
        s.append_content(event(9), "dec-1", &json!({"x": 2})),
        "append_content after forget",
    );
    assert_eq!(
        s.stored().expect("stored").len(),
        before,
        "nothing appended"
    );
    // Other subjects still accepted.
    s.append_content(event(10), "dec-2", &json!({"y": 1}))
        .expect("other subject");
    verify_ok(&s);
}

#[test]
fn r4_second_forget_is_noop() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    s.append_content(event(1), "dec-1", &json!({"x": 1}))
        .expect("append_content");
    assert!(s.forget("dec-1", forget_event()).expect("1st").is_some());
    let n = s.stored().expect("stored").len();
    assert!(s.forget("dec-1", forget_event()).expect("2nd").is_none());
    assert_eq!(s.stored().expect("stored").len(), n, "no second event");
}

#[test]
fn r4_forget_persists_across_reopen() {
    let (_d, p) = temp_db();
    let seq = {
        let mut s = keyed_store(&p, "a");
        let a = s
            .append_content(event(1), "dec-1", &secret_content("p"))
            .expect("append_content");
        s.forget("dec-1", forget_event()).expect("forget");
        a.seq
    };
    let mut s = keyed_store(&p, "b");
    verify_ok(&s);
    assert_eq!(s.content(seq).expect("content"), None);
    expect_invalid(
        s.append_content(event(5), "dec-1", &json!({})),
        "append_content after reopen",
    );
    assert!(s.forget("dec-1", forget_event()).expect("again").is_none());
}

#[test]
fn r4_crash_between_event_and_destroy_is_reconciled_on_open() {
    // Review F1: plain `append` can no longer write `content.forgotten`, so
    // the crash is induced by a read-only key ring: the forget event lands,
    // destroying the key fails.
    let d = tempfile::tempdir().expect("dir");
    let (db, kp) = split_paths(d.path());
    let mut s = keyed_store_at(&db, &kp, "a");
    let a = s
        .append_content(event(1), "dec-1", &secret_content("c"))
        .expect("append_content");
    let kid = stored_statement(&s, a.seq)["predicate"]["body"]["content"]["key_id"]
        .as_str()
        .expect("key_id")
        .to_string();
    let wrapped = wrapped_of(&kp, "dec-1");

    let mut ro = ReadOnlyKeys::new(&kp);
    let r = s.forget("dec-1", forget_event());
    assert!(r.is_err(), "forget with a read-only key ring must fail");
    // The event is in the log.
    let all = s.stored().expect("stored");
    let last = parse(&all.last().expect("events").1);
    assert_eq!(
        last["predicate"]["header"]["kind"],
        json!("content.forgotten")
    );
    assert_eq!(last["predicate"]["body"]["subject"], json!("dec-1"));
    assert_eq!(last["predicate"]["body"]["key_id"], json!(kid));
    drop(s);
    ro.restore();

    // The key still exists in keys.db at this point.
    assert!(
        keyring(&kp, 7)
            .key_by_id(&kid)
            .expect("key_by_id")
            .is_some(),
        "precondition: key not yet destroyed"
    );

    let s = keyed_store_at(&db, &kp, "b");
    assert_eq!(s.content(a.seq).expect("content"), None);
    verify_ok(&s);
    drop(s);

    let mut kr = keyring(&kp, 7);
    assert!(kr.is_forgotten("dec-1").expect("is_forgotten"));
    assert_eq!(kr.key_by_id(&kid).expect("key_by_id"), None);
    assert!(matches!(
        kr.key_for("dec-1"),
        Err(phrone_core::keys::KeyError::Destroyed(_))
    ));
    drop(kr);
    if let Some(f) = file_holding(&kp, &wrapped) {
        panic!("reconciled key's wrapped bytes still in {}", f.display());
    }
}

// ---------------------------------------------------------------------------
// R5: gone from the files.
// ---------------------------------------------------------------------------

#[test]
fn r5_forget_removes_wrapped_key_from_files() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    s.append_content(event(1), "dec-1", &secret_content("w"))
        .expect("append_content");
    s.append_content(event(2), "dec-2", &secret_content("v"))
        .expect("append_content");
    let w1 = wrapped_of(&keys_path(&p), "dec-1");
    let w2 = wrapped_of(&keys_path(&p), "dec-2");
    assert!(
        file_holding(&keys_path(&p), &w1).is_some(),
        "positive control"
    );
    s.forget("dec-1", forget_event()).expect("forget");
    if let Some(f) = file_holding(&keys_path(&p), &w1) {
        panic!("wrapped bytes still in {} (store open)", f.display());
    }
    drop(s);
    if let Some(f) = file_holding(&keys_path(&p), &w1) {
        panic!("wrapped bytes still in {} (store closed)", f.display());
    }
    assert!(file_holding(&keys_path(&p), &w2).is_some());
}

#[test]
fn r5_plaintext_in_files_positive_control_and_encrypted_negative() {
    let (_d, p) = temp_db();
    let mut s = keyed_store(&p, "a");
    let clear = "phrone-clear-needle-77";
    let mut ev = event(1);
    ev.body = json!({"note": clear});
    s.append(ev).expect("plain append");
    assert!(
        s.plaintext_in_files(clear).expect("scan"),
        "positive control: a plain body is in the files"
    );
    assert!(
        !s.plaintext_in_files("phrone-never-written-xyz")
            .expect("scan")
    );

    s.append_content(event(2), "dec-1", &json!({"text": SECRET}))
        .expect("append_content");
    assert!(!s.plaintext_in_files(SECRET).expect("scan before forget"));
    s.forget("dec-1", forget_event()).expect("forget");
    assert!(!s.plaintext_in_files(SECRET).expect("scan after forget"));
    // The positive control still holds after forget.
    assert!(s.plaintext_in_files(clear).expect("scan"));
}

#[test]
fn r5_plaintext_in_files_false_for_in_memory_store() {
    let keys_dir = tempfile::tempdir().expect("dir");
    let kr = keyring(&keys_dir.path().join("keys.db"), 7);
    let mut s = Store::open_with_keys(
        std::path::Path::new(":memory:"),
        fixed_clock(),
        seq_ids("m", 1),
        kr,
    )
    .expect("open in memory");
    let mut ev = event(1);
    ev.body = json!({"note": "phrone-mem-needle"});
    s.append(ev).expect("append");
    s.append_content(event(2), "dec-1", &json!({"t": "phrone-mem-secret"}))
        .expect("append_content");
    assert_eq!(
        s.content(2).expect("content"),
        Some(json!({"t": "phrone-mem-secret"}))
    );
    assert!(!s.plaintext_in_files("phrone-mem-secret").expect("scan"));
}

// ---------------------------------------------------------------------------
// Store without keys.
// ---------------------------------------------------------------------------

#[test]
fn no_key_ring_refuses_content_calls() {
    let (_d, p) = temp_db();
    let mut s = det_store(&p);
    s.append(event(1)).expect("append");
    expect_invalid(
        s.append_content(event(2), "dec-1", &json!({"x": 1})),
        "append_content",
    );
    expect_invalid(s.content(1), "content");
    expect_invalid(s.forget("dec-1", forget_event()), "forget");
    assert_eq!(s.stored().expect("stored").len(), 1, "nothing appended");
    verify_ok(&s);
}
