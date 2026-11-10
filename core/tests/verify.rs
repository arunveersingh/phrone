//! specs/C1 R5: `Store::verify` detects every tamper kind, made by editing the
//! db file through a second rusqlite connection after dropping the
//! append-only triggers (design.md "Failure modes"). Decision 038: hashes
//! are over stored bytes; `prev` lives inside each event; genesis `prev` is null.
//!
//! Where a tamper is repaired "around" (hash column, subject digest), the
//! test does so on purpose, so that exactly one defect remains and verify
//! must find that one.

mod common;

use common::*;
use phrone_core::store::{ChainError, Head, Store};
use serde_json::{Value, json};

/// Open the tampered file (deterministic clock and ids) and return the error.
fn verify_err(p: &std::path::Path) -> ChainError {
    let s = det_store(p);
    match s.verify() {
        Ok(h) => panic!(
            "verify passed on a tampered store (count {}, last {:?})",
            h.count,
            h.last_hash.map(|x: [u8; 32]| hex(&x))
        ),
        Err(e) => {
            assert!(!e.reason.is_empty(), "ChainError must give a reason");
            e
        }
    }
}

fn verify_ok(s: &Store) -> Head {
    match s.verify() {
        Ok(h) => h,
        Err(e) => panic!("verify failed: {e:?}"),
    }
}

/// A 3-event store and a raw connection with the triggers dropped.
fn tamperable(n: u64) -> (tempfile::TempDir, std::path::PathBuf, rusqlite::Connection) {
    let (d, p) = temp_db();
    store_with(&p, n);
    let conn = raw(&p);
    drop_triggers(&conn);
    (d, p, conn)
}

// ---------------------------------------------------------------------------
// Baselines.
// ---------------------------------------------------------------------------

#[test]
fn r5_untampered_store_verifies() {
    let (_d, p) = temp_db();
    let mut s = det_store(&p);
    for i in 1..=5 {
        let last = s.append(event(i)).expect("append").hash;
        let h = verify_ok(&s);
        assert_eq!(h.count, i);
        assert_eq!(h.last_hash, Some(last));
    }
}

#[test]
fn r5_empty_store_head() {
    let (_d, p) = temp_db();
    let s = det_store(&p);
    let h = verify_ok(&s);
    assert_eq!(h.count, 0);
    assert_eq!(h.last_hash, None);
}

#[test]
fn r5_dropping_triggers_alone_is_not_tampering() {
    let (_d, p, conn) = tamperable(3);
    drop(conn);
    let s = det_store(&p);
    assert_eq!(verify_ok(&s).count, 3);
}

// ---------------------------------------------------------------------------
// Tamper: an edited byte.
// ---------------------------------------------------------------------------

fn replace_once(bytes: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let pos = bytes
        .windows(from.len())
        .position(|w| w == from)
        .expect("pattern present in stored bytes");
    let mut out = bytes.to_vec();
    out[pos..pos + to.len()].copy_from_slice(to);
    out
}

#[test]
fn r5_edited_byte_in_middle_event() {
    // "hello-2" -> "jello-2": still canonical JSON, hash column fixed up, so
    // only the subject digest (and the next event's prev) can reveal it.
    let (_d, p, conn) = tamperable(3);
    let b = replace_once(&raw_bytes(&conn, 2), b"hello-2", b"jello-2");
    put_bytes(&conn, 2, &b);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 2);
}

#[test]
fn r5_edited_byte_in_last_event() {
    let (_d, p, conn) = tamperable(3);
    let b = replace_once(&raw_bytes(&conn, 3), b"hello-3", b"hellO-3");
    put_bytes(&conn, 3, &b);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 3);
}

#[test]
fn r5_edited_byte_in_genesis_event() {
    let (_d, p, conn) = tamperable(3);
    let b = replace_once(&raw_bytes(&conn, 1), b"\"n\":1", b"\"n\":9");
    put_bytes(&conn, 1, &b);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 1);
}

#[test]
fn r5_edited_byte_without_fixing_hash_column() {
    let (_d, p, conn) = tamperable(3);
    let b = replace_once(&raw_bytes(&conn, 2), b"hello-2", b"jello-2");
    conn.execute(
        "UPDATE events SET bytes = ?1 WHERE seq = 2",
        rusqlite::params![b],
    )
    .expect("edit");
    drop(conn);
    assert_eq!(verify_err(&p).seq, 2);
}

#[test]
fn r5_edited_byte_making_invalid_json() {
    // A flipped byte that breaks the JSON must be an error at that seq, not a panic.
    let (_d, p, conn) = tamperable(3);
    let mut b = raw_bytes(&conn, 2);
    b[0] = b'[';
    put_bytes(&conn, 2, &b);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 2);
}

#[test]
fn r5_edited_byte_making_invalid_utf8() {
    let (_d, p, conn) = tamperable(3);
    let b = replace_once(&raw_bytes(&conn, 2), b"hello-2", b"hell\xff-2");
    put_bytes(&conn, 2, &b);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 2);
}

// ---------------------------------------------------------------------------
// Tamper: a deleted event (seq gap).
// ---------------------------------------------------------------------------

#[test]
fn r5_deleted_middle_event() {
    // Rows left: 1, 3. The defect shows at the gap: seq 2 is missing and the
    // row at seq 3 links to a hash that is not its predecessor's. The spec
    // does not pin which of the two seqs is named, so either is accepted.
    let (_d, p, conn) = tamperable(3);
    assert_eq!(
        conn.execute("DELETE FROM events WHERE seq = 2", [])
            .expect("delete"),
        1
    );
    drop(conn);
    let e = verify_err(&p);
    assert!(e.seq == 2 || e.seq == 3, "seq {} ({})", e.seq, e.reason);
}

#[test]
fn r5_deleted_genesis_event() {
    // Rows left: 2, 3. Seq 1 is missing; row 2's prev is not null.
    let (_d, p, conn) = tamperable(3);
    conn.execute("DELETE FROM events WHERE seq = 1", [])
        .expect("delete");
    drop(conn);
    let e = verify_err(&p);
    assert!(e.seq == 1 || e.seq == 2, "seq {} ({})", e.seq, e.reason);
}

#[test]
fn r5_seq_gap_with_relinked_chain() {
    // Delete seq 2, then make seq 3's content a valid successor of seq 1
    // (prev, digest, hash column all consistent). Only the seq gap remains.
    let (_d, p, conn) = tamperable(3);
    let h1 = sha256(&raw_bytes(&conn, 1));
    let mut st = statement(&conn, 3);
    st["predicate"]["header"]["prev"] = json!(hex(&h1));
    conn.execute("DELETE FROM events WHERE seq = 2", [])
        .expect("delete");
    put_statement_with_fresh_digest(&conn, 3, st);
    drop(conn);
    let e = verify_err(&p);
    assert!(e.seq == 2 || e.seq == 3, "seq {} ({})", e.seq, e.reason);
}

// ---------------------------------------------------------------------------
// Tamper: two events swapped.
// ---------------------------------------------------------------------------

#[test]
fn r5_two_events_swapped() {
    // Swap the rows at seq 2 and 3 (bytes, ids and hash columns move together).
    let (_d, p, conn) = tamperable(3);
    conn.execute_batch(
        "UPDATE events SET seq = 100 WHERE seq = 2;
         UPDATE events SET seq = 2 WHERE seq = 3;
         UPDATE events SET seq = 3 WHERE seq = 100;",
    )
    .expect("swap");
    drop(conn);
    assert_eq!(verify_err(&p).seq, 2);
}

#[test]
fn r5_genesis_swapped_with_second() {
    let (_d, p, conn) = tamperable(3);
    conn.execute_batch(
        "UPDATE events SET seq = 100 WHERE seq = 1;
         UPDATE events SET seq = 1 WHERE seq = 2;
         UPDATE events SET seq = 2 WHERE seq = 100;",
    )
    .expect("swap");
    drop(conn);
    assert_eq!(verify_err(&p).seq, 1);
}

// ---------------------------------------------------------------------------
// Tamper: a wrong prev.
// ---------------------------------------------------------------------------

#[test]
fn r5_wrong_prev() {
    // prev of seq 2 set to another valid-looking hash; digest and hash column
    // recomputed so the link is the only defect at seq 2.
    let (_d, p, conn) = tamperable(3);
    let mut st = statement(&conn, 2);
    st["predicate"]["header"]["prev"] = json!(hex(&[0u8; 32]));
    put_statement_with_fresh_digest(&conn, 2, st);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 2);
}

#[test]
fn r5_wrong_prev_in_last_event() {
    let (_d, p, conn) = tamperable(3);
    let mut st = statement(&conn, 3);
    // The hash of seq 1 instead of seq 2: a real hash, wrong position.
    let h1 = sha256(&raw_bytes(&conn, 1));
    st["predicate"]["header"]["prev"] = json!(hex(&h1));
    put_statement_with_fresh_digest(&conn, 3, st);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 3);
}

#[test]
fn r5_prev_null_after_genesis() {
    let (_d, p, conn) = tamperable(3);
    let mut st = statement(&conn, 3);
    st["predicate"]["header"]["prev"] = Value::Null;
    put_statement_with_fresh_digest(&conn, 3, st);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 3);
}

#[test]
fn r5_prev_uppercase_hex_is_wrong() {
    // decision 038 / R3: prev is LOWERCASE hex.
    let (_d, p, conn) = tamperable(3);
    let mut st = statement(&conn, 3);
    let h2 = sha256(&raw_bytes(&conn, 2));
    st["predicate"]["header"]["prev"] = json!(hex(&h2).to_uppercase());
    put_statement_with_fresh_digest(&conn, 3, st);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 3);
}

// ---------------------------------------------------------------------------
// Tamper: a wrong subject digest.
// ---------------------------------------------------------------------------

#[test]
fn r5_wrong_subject_digest() {
    let (_d, p, conn) = tamperable(3);
    let mut st = statement(&conn, 3);
    st["subject"][0]["digest"]["sha256"] = json!(hex(&[0u8; 32]));
    put_bytes(&conn, 3, &phrone_core::jcs::canonical(&st));
    drop(conn);
    assert_eq!(verify_err(&p).seq, 3);
}

#[test]
fn r5_wrong_subject_digest_in_middle() {
    let (_d, p, conn) = tamperable(3);
    let mut st = statement(&conn, 2);
    // Digest over the predicate's non-canonical (pretty) form: plausible, wrong.
    let pretty = serde_json::to_vec_pretty(&st["predicate"]).expect("pretty");
    st["subject"][0]["digest"]["sha256"] = json!(hex(&sha256(&pretty)));
    put_bytes(&conn, 2, &phrone_core::jcs::canonical(&st));
    drop(conn);
    assert_eq!(verify_err(&p).seq, 2);
}

// ---------------------------------------------------------------------------
// Tamper: non-canonical stored bytes.
// ---------------------------------------------------------------------------

#[test]
fn r5_non_canonical_stored_bytes_whitespace() {
    // Same value, pretty-printed: digest and prev still match semantically,
    // hash column matches the new bytes. Only canonical form is violated.
    let (_d, p, conn) = tamperable(3);
    let st = statement(&conn, 3);
    let pretty = serde_json::to_vec_pretty(&st).expect("pretty");
    put_bytes(&conn, 3, &pretty);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 3);
}

#[test]
fn r5_non_canonical_stored_bytes_trailing_newline() {
    let (_d, p, conn) = tamperable(3);
    let mut b = raw_bytes(&conn, 3);
    b.push(b'\n');
    put_bytes(&conn, 3, &b);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 3);
}

#[test]
fn r5_non_canonical_stored_bytes_in_middle() {
    // Non-canonical seq 2 whose successor is relinked to the new bytes, so
    // seq 3 is consistent and seq 2 is the only defect.
    let (_d, p, conn) = tamperable(3);
    let pretty = serde_json::to_vec_pretty(&statement(&conn, 2)).expect("pretty");
    put_bytes(&conn, 2, &pretty);
    let mut st3 = statement(&conn, 3);
    st3["predicate"]["header"]["prev"] = json!(hex(&sha256(&pretty)));
    put_statement_with_fresh_digest(&conn, 3, st3);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 2);
}

// ---------------------------------------------------------------------------
// Tamper: genesis prev not null.
// ---------------------------------------------------------------------------

#[test]
fn r5_genesis_prev_not_null() {
    let (_d, p, conn) = tamperable(1);
    let mut st = statement(&conn, 1);
    st["predicate"]["header"]["prev"] = json!(hex(&[0u8; 32]));
    put_statement_with_fresh_digest(&conn, 1, st);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 1);
}

#[test]
fn r5_genesis_prev_missing() {
    // prev must be present and JSON null, not absent.
    let (_d, p, conn) = tamperable(1);
    let mut st = statement(&conn, 1);
    st["predicate"]["header"]
        .as_object_mut()
        .expect("header")
        .remove("prev");
    put_statement_with_fresh_digest(&conn, 1, st);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 1);
}

#[test]
fn r5_genesis_prev_not_null_with_relinked_successors() {
    // Genesis prev changed AND every later event relinked, so only the
    // genesis rule is broken.
    let (_d, p, conn) = tamperable(3);
    let mut st = statement(&conn, 1);
    st["predicate"]["header"]["prev"] = json!("");
    put_statement_with_fresh_digest(&conn, 1, st);
    for seq in 2..=3 {
        let prev = sha256(&raw_bytes(&conn, seq - 1));
        let mut s = statement(&conn, seq);
        s["predicate"]["header"]["prev"] = json!(hex(&prev));
        put_statement_with_fresh_digest(&conn, seq, s);
    }
    drop(conn);
    assert_eq!(verify_err(&p).seq, 1);
}

// ---------------------------------------------------------------------------
// Tamper: the hash column does not match.
// ---------------------------------------------------------------------------

#[test]
fn r5_hash_column_mismatch() {
    let (_d, p, conn) = tamperable(3);
    conn.execute("UPDATE events SET hash = zeroblob(32) WHERE seq = 2", [])
        .expect("edit hash");
    drop(conn);
    assert_eq!(verify_err(&p).seq, 2);
}

#[test]
fn r5_hash_column_mismatch_in_last_event() {
    // The head must never be taken from the cached column unchecked.
    let (_d, p, conn) = tamperable(3);
    let other = sha256(&raw_bytes(&conn, 1)).to_vec();
    conn.execute(
        "UPDATE events SET hash = ?1 WHERE seq = 3",
        rusqlite::params![other],
    )
    .expect("edit hash");
    drop(conn);
    assert_eq!(verify_err(&p).seq, 3);
}

// ---------------------------------------------------------------------------
// Tamper: subject must hold exactly one entry (R2). The predicate is not
// touched, so its digest stays valid; the hash column is fixed up.
// ---------------------------------------------------------------------------

#[test]
fn r5_subject_with_two_entries() {
    let (_d, p, conn) = tamperable(3);
    let mut st = statement(&conn, 3);
    let first = st["subject"][0].clone();
    let mut extra = first.clone();
    extra["name"] = json!("evt_extra");
    st["subject"] = json!([first, extra]);
    put_bytes(&conn, 3, &phrone_core::jcs::canonical(&st));
    drop(conn);
    assert_eq!(verify_err(&p).seq, 3);
}

#[test]
fn r5_subject_with_two_entries_in_middle() {
    // Same defect at seq 2, with seq 3 relinked so seq 2 is the only defect.
    let (_d, p, conn) = tamperable(3);
    let mut st = statement(&conn, 2);
    let first = st["subject"][0].clone();
    st["subject"] = json!([first.clone(), first]);
    let b = phrone_core::jcs::canonical(&st);
    put_bytes(&conn, 2, &b);
    let mut st3 = statement(&conn, 3);
    st3["predicate"]["header"]["prev"] = json!(hex(&sha256(&b)));
    put_statement_with_fresh_digest(&conn, 3, st3);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 2);
}

#[test]
fn r5_subject_empty() {
    let (_d, p, conn) = tamperable(3);
    let mut st = statement(&conn, 3);
    st["subject"] = json!([]);
    put_bytes(&conn, 3, &phrone_core::jcs::canonical(&st));
    drop(conn);
    assert_eq!(verify_err(&p).seq, 3);
}

// ---------------------------------------------------------------------------
// Tamper: subject name, header.event_id and the event_id column must agree
// (R5, added by the coordinator after mutation testing).
// ---------------------------------------------------------------------------

#[test]
fn r5_subject_name_differs_from_header_event_id() {
    // Only the subject name changes; the predicate (and its digest) is intact.
    let (_d, p, conn) = tamperable(3);
    let mut st = statement(&conn, 3);
    st["subject"][0]["name"] = json!("evt_other");
    put_statement_with_fresh_digest(&conn, 3, st);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 3);
}

#[test]
fn r5_subject_name_differs_in_middle() {
    let (_d, p, conn) = tamperable(3);
    let mut st = statement(&conn, 2);
    st["subject"][0]["name"] = json!("evt_other");
    put_statement_with_fresh_digest(&conn, 2, st);
    let mut st3 = statement(&conn, 3);
    st3["predicate"]["header"]["prev"] = json!(hex(&sha256(&raw_bytes(&conn, 2))));
    put_statement_with_fresh_digest(&conn, 3, st3);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 2);
}

#[test]
fn r5_statement_event_id_differs_from_column() {
    // Subject name and header.event_id agree with each other (digest fresh,
    // hash column fixed) but not with the stored event_id column.
    let (_d, p, conn) = tamperable(3);
    let mut st = statement(&conn, 3);
    st["subject"][0]["name"] = json!("evt_moved");
    st["predicate"]["header"]["event_id"] = json!("evt_moved");
    put_statement_with_fresh_digest(&conn, 3, st);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 3);
}

#[test]
fn r5_event_id_column_differs_from_statement() {
    // Bytes untouched; only the event_id column is changed.
    let (_d, p, conn) = tamperable(3);
    let n = conn
        .execute("UPDATE events SET event_id = 'evt_moved' WHERE seq = 2", [])
        .expect("edit event_id column");
    assert_eq!(n, 1);
    drop(conn);
    assert_eq!(verify_err(&p).seq, 2);
}

#[test]
fn r5_event_id_consistent_rewrite_still_verifies() {
    // Control: rewriting all three ids together in the last event (statement
    // and column) is not a defect verify can see, so it must pass. This shows
    // the tests above fail because of the mismatch, not the rewrite itself.
    let (_d, p, conn) = tamperable(3);
    let mut st = statement(&conn, 3);
    st["subject"][0]["name"] = json!("evt_moved");
    st["predicate"]["header"]["event_id"] = json!("evt_moved");
    put_statement_with_fresh_digest(&conn, 3, st);
    conn.execute("UPDATE events SET event_id = 'evt_moved' WHERE seq = 3", [])
        .expect("edit event_id column");
    drop(conn);
    let s = det_store(&p);
    assert_eq!(verify_ok(&s).count, 3);
}

// ---------------------------------------------------------------------------
// The helpers themselves (so a passing tamper test is not a helper bug).
// ---------------------------------------------------------------------------

#[test]
fn r5_fresh_digest_helper_keeps_untouched_statement_valid() {
    // Re-writing a statement unchanged with the helpers leaves a valid store.
    let (_d, p, conn) = tamperable(3);
    for seq in 1..=3 {
        let st = statement(&conn, seq);
        put_statement_with_fresh_digest(&conn, seq, st);
    }
    drop(conn);
    let s = det_store(&p);
    assert_eq!(verify_ok(&s).count, 3);
}
