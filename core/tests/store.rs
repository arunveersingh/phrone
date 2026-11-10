//! specs/C1 R2 (envelope), R3 (append), R4 (append-only), R6 (determinism),
//! R7 (files). Decisions 005, 006, 036, 038; record spec §2–3.

mod common;

use common::*;
use phrone_core::jcs::{canonical, is_canonical};
use phrone_core::store::testing::{FixedClock, SeqIds};
use phrone_core::store::{
    Clock, IdSource, NewEvent, SCHEMA_VERSION, Store, StoreError, SystemClock, UuidV7Ids,
};
use proptest::prelude::*;
use serde_json::{Value, json};

fn parse(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).expect("stored bytes are JSON")
}

fn verify_ok(s: &Store) -> phrone_core::store::Head {
    match s.verify() {
        Ok(h) => h,
        Err(e) => panic!("verify failed: {e:?}"),
    }
}

// ---------------------------------------------------------------------------
// R2: statement envelope.
// ---------------------------------------------------------------------------

#[test]
fn r2_envelope_is_in_toto_statement_v1() {
    let (_d, p) = temp_db();
    let mut s = det_store(&p);
    let a = s.append(event(1)).expect("append");
    let stored = s.stored().expect("stored");
    assert_eq!(stored.len(), 1);
    let st = parse(&stored[0].1);

    assert_eq!(st["_type"], json!("https://in-toto.io/Statement/v1"));
    assert_eq!(
        st["predicateType"],
        json!("https://reasonfrom.com/decision-record/v0")
    );
    let subject = st["subject"].as_array().expect("subject is an array");
    assert_eq!(subject.len(), 1);
    assert_eq!(subject[0]["name"], json!(a.event_id));

    // Independent digest: hex(sha256(JCS(predicate))).
    let want = hex(&sha256(&canonical(&st["predicate"])));
    assert_eq!(subject[0]["digest"]["sha256"], json!(want));
    assert_eq!(want.len(), 64);

    // Exactly the four top-level members.
    let mut keys: Vec<&str> = st
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["_type", "predicate", "predicateType", "subject"]);
}

#[test]
fn r2_predicate_has_header_and_body() {
    let (_d, p) = temp_db();
    let mut s = det_store(&p);
    s.append(event(7)).expect("append");
    let st = parse(&s.stored().expect("stored")[0].1);
    assert!(st["predicate"]["header"].is_object());
    assert_eq!(st["predicate"]["body"], json!({"n": 7, "text": "hello-7"}));
}

#[test]
fn r2_header_fields_present() {
    let (_d, p) = temp_db();
    let mut s = det_store(&p);
    let a = s.append(event(1)).expect("append");
    let st = parse(&s.stored().expect("stored")[0].1);
    let h = &st["predicate"]["header"];

    assert_eq!(h["event_id"], json!(a.event_id));
    assert_eq!(h["event_id"], json!("evt_a1"));
    assert_eq!(h["kind"], json!("decision_point.opened"));
    assert_eq!(h["schema_version"], json!("0.1.0"));
    // occurred_at: None means clock.now().
    assert_eq!(h["occurred_at"], json!(T0));
    assert_eq!(h["recorded_at"], json!(T0));
    assert!(
        h.get("prev").is_some(),
        "prev must be present (null at genesis)"
    );
    assert_eq!(h["actor"], actor());
    assert_eq!(h["provenance"], json!("human_explicit"));
}

#[test]
fn r2_occurred_at_given_is_kept_recorded_at_from_clock() {
    let (_d, p) = temp_db();
    let mut s = det_store(&p);
    let mut ev = event(1);
    ev.occurred_at = Some("2025-01-02T03:04:05.006Z".to_string());
    s.append(ev).expect("append");
    let st = parse(&s.stored().expect("stored")[0].1);
    let h = &st["predicate"]["header"];
    assert_eq!(h["occurred_at"], json!("2025-01-02T03:04:05.006Z"));
    assert_eq!(h["recorded_at"], json!(T0));
}

#[test]
fn r2_stored_bytes_are_canonical() {
    let (_d, p) = temp_db();
    let mut s = det_store(&p);
    for i in 1..=3 {
        let mut ev = event(i);
        // Unsorted keys, non-ASCII and a float in the body.
        ev.body = json!({"z": 1.50, "\u{20ac}": "e\u{1}", "a": [3, {"y": 1, "x": 2}]});
        s.append(ev).expect("append");
    }
    for (seq, bytes) in s.stored().expect("stored") {
        assert!(is_canonical(&bytes), "seq {seq} not canonical");
        assert_eq!(canonical(&parse(&bytes)), bytes, "seq {seq}");
    }
}

// ---------------------------------------------------------------------------
// R3: append, chain links (decision 038).
// ---------------------------------------------------------------------------

#[test]
fn r3_seq_numbers_and_returned_hash() {
    let (_d, p) = temp_db();
    let mut s = det_store(&p);
    let mut appended = Vec::new();
    for i in 1..=3 {
        appended.push(s.append(event(i)).expect("append"));
    }
    let stored = s.stored().expect("stored");
    assert_eq!(stored.len(), 3);
    for (i, a) in appended.iter().enumerate() {
        let n = i as u64 + 1;
        assert_eq!(a.seq, n);
        assert_eq!(a.event_id, format!("evt_a{n}"));
        assert_eq!(stored[i].0, n);
        assert_eq!(
            a.hash,
            sha256(&stored[i].1),
            "Appended.hash = sha256(stored bytes)"
        );
    }
}

#[test]
fn r3_genesis_prev_is_json_null() {
    let (_d, p) = temp_db();
    let mut s = det_store(&p);
    s.append(event(1)).expect("append");
    let st = parse(&s.stored().expect("stored")[0].1);
    assert_eq!(st["predicate"]["header"].get("prev"), Some(&Value::Null));
}

#[test]
fn r3_prev_is_hex_hash_of_previous_stored_bytes() {
    let (_d, p) = temp_db();
    let mut s = det_store(&p);
    for i in 1..=3 {
        s.append(event(i)).expect("append");
    }
    let stored = s.stored().expect("stored");
    for w in stored.windows(2) {
        let prev_hex = hex(&sha256(&w[0].1));
        let st = parse(&w[1].1);
        assert_eq!(
            st["predicate"]["header"]["prev"],
            json!(prev_hex),
            "prev of seq {}",
            w[1].0
        );
    }
}

#[test]
fn r3_hash_column_matches_stored_bytes() {
    let (_d, p) = temp_db();
    store_with(&p, 3);
    let conn = raw(&p);
    let mut stmt = conn
        .prepare("SELECT seq, event_id, bytes, hash FROM events ORDER BY seq")
        .expect("prepare");
    let rows: Vec<(i64, String, Vec<u8>, Vec<u8>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .expect("query")
        .map(|r| r.expect("row"))
        .collect();
    assert_eq!(rows.len(), 3);
    for (i, (seq, id, bytes, hash)) in rows.iter().enumerate() {
        assert_eq!(*seq, i as i64 + 1);
        assert_eq!(id, &format!("evt_a{}", i + 1));
        assert_eq!(hash.as_slice(), sha256(bytes).as_slice());
    }
}

#[test]
fn r3_head_after_appends() {
    let (_d, p) = temp_db();
    let mut s = det_store(&p);
    let mut last = None;
    for i in 1..=3 {
        last = Some(s.append(event(i)).expect("append").hash);
    }
    let h = verify_ok(&s);
    assert_eq!(h.count, 3);
    assert_eq!(h.last_hash, last);
}

/// Returns the listed ids in order, then repeats the last one.
struct ListIds(Vec<String>, usize);
impl IdSource for ListIds {
    fn next_id(&mut self) -> String {
        let i = self.1.min(self.0.len() - 1);
        self.1 += 1;
        self.0[i].clone()
    }
}

#[test]
fn r3_failed_append_leaves_store_unchanged() {
    // The second append reuses an event_id (UNIQUE), so it must fail; the
    // store must be exactly as before and the chain must continue cleanly.
    let (_d, p) = temp_db();
    let ids = ListIds(vec!["evt_x".into(), "evt_x".into(), "evt_y".into()], 0);
    let mut s = Store::open_with(&p, fixed_clock(), Box::new(ids)).expect("open");
    let a1 = s.append(event(1)).expect("first append");
    let before = s.stored().expect("stored");

    assert!(s.append(event(2)).is_err(), "duplicate event_id must fail");
    assert_eq!(s.stored().expect("stored"), before, "store unchanged");
    let h = verify_ok(&s);
    assert_eq!(h.count, 1);
    assert_eq!(h.last_hash, Some(a1.hash));

    let a2 = s.append(event(3)).expect("append after failure");
    assert_eq!(a2.seq, 2, "no seq gap after a failed append");
    let st = parse(&s.stored().expect("stored")[1].1);
    assert_eq!(st["predicate"]["header"]["prev"], json!(hex(&a1.hash)));
    verify_ok(&s);
}

// ---------------------------------------------------------------------------
// R4: append-only at the schema level.
// ---------------------------------------------------------------------------

#[test]
fn r4_raw_update_is_rejected_by_trigger() {
    let (_d, p) = temp_db();
    store_with(&p, 2);
    let conn = raw(&p);
    let before = raw_bytes(&conn, 1);
    let err = conn
        .execute("UPDATE events SET bytes = x'00' WHERE seq = 1", [])
        .expect_err("UPDATE must fail");
    assert!(err.to_string().contains("append-only"), "got: {err}");
    let err = conn
        .execute("UPDATE events SET hash = zeroblob(32)", [])
        .expect_err("UPDATE must fail");
    assert!(err.to_string().contains("append-only"), "got: {err}");
    assert_eq!(raw_bytes(&conn, 1), before);
}

#[test]
fn r4_raw_delete_is_rejected_by_trigger() {
    let (_d, p) = temp_db();
    store_with(&p, 2);
    let conn = raw(&p);
    let err = conn
        .execute("DELETE FROM events WHERE seq = 2", [])
        .expect_err("DELETE must fail");
    assert!(err.to_string().contains("append-only"), "got: {err}");
    let err = conn
        .execute("DELETE FROM events", [])
        .expect_err("DELETE must fail");
    assert!(err.to_string().contains("append-only"), "got: {err}");
    let n: i64 = conn
        .query_row("SELECT count(*) FROM events", [], |r| r.get(0))
        .expect("count");
    assert_eq!(n, 2);
}

#[test]
fn r4_triggers_are_what_blocks_the_change() {
    // Control: once the triggers are dropped, the same UPDATE succeeds, so the
    // failures above come from the triggers, not from locking.
    let (_d, p) = temp_db();
    store_with(&p, 1);
    let conn = raw(&p);
    drop_triggers(&conn);
    let n = conn
        .execute("UPDATE events SET bytes = bytes WHERE seq = 1", [])
        .expect("UPDATE without triggers");
    assert_eq!(n, 1);
}

#[test]
fn r4_append_only_holds_while_store_is_open() {
    let (_d, p) = temp_db();
    let mut s = det_store(&p);
    s.append(event(1)).expect("append");
    let conn = raw(&p);
    assert!(conn.execute("DELETE FROM events", []).is_err());
    assert!(
        conn.execute("UPDATE events SET event_id = 'evt_z'", [])
            .is_err()
    );
    drop(conn);
    s.append(event(2)).expect("append still works");
    assert_eq!(verify_ok(&s).count, 2);
}

// ---------------------------------------------------------------------------
// R6: determinism and reopen.
// ---------------------------------------------------------------------------

#[test]
fn r6_two_stores_same_inputs_identical_bytes_and_heads() {
    let (_d1, p1) = temp_db();
    let (_d2, p2) = temp_db();
    let mut a = det_store(&p1);
    let mut b = det_store(&p2);
    for i in 1..=5 {
        let ha = a.append(event(i)).expect("append a");
        let hb = b.append(event(i)).expect("append b");
        assert_eq!(ha.hash, hb.hash);
        assert_eq!(ha.event_id, hb.event_id);
    }
    assert_eq!(a.stored().expect("a"), b.stored().expect("b"));
    let (ha, hb) = (verify_ok(&a), verify_ok(&b));
    assert_eq!(ha.count, hb.count);
    assert_eq!(ha.last_hash, hb.last_hash);
}

#[test]
fn r6_different_inputs_give_different_heads() {
    // Guard against a head that ignores content.
    let (_d1, p1) = temp_db();
    let (_d2, p2) = temp_db();
    let mut a = det_store(&p1);
    let mut b = det_store(&p2);
    a.append(event(1)).expect("a");
    b.append(event(2)).expect("b");
    assert_ne!(verify_ok(&a).last_hash, verify_ok(&b).last_hash);
}

#[test]
fn r6_reopen_keeps_head_and_verifies() {
    let (_d, p) = temp_db();
    let (head_before, stored_before) = {
        let mut s = det_store(&p);
        for i in 1..=4 {
            s.append(event(i)).expect("append");
        }
        let h = verify_ok(&s);
        (h, s.stored().expect("stored"))
    };
    let s = det_store(&p);
    let h = verify_ok(&s);
    assert_eq!(h.count, head_before.count);
    assert_eq!(h.last_hash, head_before.last_hash);
    assert_eq!(s.stored().expect("stored"), stored_before);

    // Plain open (production defaults) sees the same chain.
    drop(s);
    let s = Store::open(&p).expect("open");
    let h = verify_ok(&s);
    assert_eq!(h.count, 4);
    assert_eq!(h.last_hash, head_before.last_hash);
}

#[test]
fn r6_append_after_reopen_continues_chain() {
    let (_d, p) = temp_db();
    let last = {
        let mut s = det_store(&p);
        s.append(event(1)).expect("append");
        s.append(event(2)).expect("append").hash
    };
    let mut s = Store::open_with(&p, fixed_clock(), seq_ids("a", 3)).expect("reopen");
    let a3 = s.append(event(3)).expect("append after reopen");
    assert_eq!(a3.seq, 3);
    assert_eq!(a3.event_id, "evt_a3");
    let st = parse(&s.stored().expect("stored")[2].1);
    assert_eq!(st["predicate"]["header"]["prev"], json!(hex(&last)));
    let h = verify_ok(&s);
    assert_eq!(h.count, 3);
    assert_eq!(h.last_hash, Some(a3.hash));
}

#[test]
fn r6_test_helpers_behave_as_specified() {
    let mut c = FixedClock(T0.to_string());
    assert_eq!(c.now(), T0);
    assert_eq!(c.now(), T0);
    let mut ids = SeqIds {
        prefix: "p".to_string(),
        next: 7,
    };
    assert_eq!(ids.next_id(), "evt_p7");
    assert_eq!(ids.next_id(), "evt_p8");
    assert_eq!(ids.next, 9);
}

fn is_rfc3339_utc_millis(s: &str) -> bool {
    // YYYY-MM-DDTHH:MM:SS.mmmZ
    let b = s.as_bytes();
    if b.len() != 24 {
        return false;
    }
    let digits = [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18, 20, 21, 22];
    digits.iter().all(|&i| b[i].is_ascii_digit())
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && b[13] == b':'
        && b[16] == b':'
        && b[19] == b'.'
        && b[23] == b'Z'
}

#[test]
fn r6_rfc3339_checker_self_test() {
    assert!(is_rfc3339_utc_millis(T0));
    assert!(!is_rfc3339_utc_millis("2026-11-09T10:15:30Z"));
    assert!(!is_rfc3339_utc_millis("2026-11-09T10:15:30.123+00:00"));
    assert!(!is_rfc3339_utc_millis("2026-11-09 10:15:30.123Z"));
}

#[test]
fn r6_production_defaults() {
    let mut c = SystemClock;
    let now = c.now();
    assert!(is_rfc3339_utc_millis(&now), "SystemClock: {now}");
    assert!(
        now.as_str() >= "2026-01-01T00:00:00.000Z",
        "SystemClock is the real time: {now}"
    );

    let mut ids = UuidV7Ids;
    let (i1, i2) = (ids.next_id(), ids.next_id());
    assert!(i1.starts_with("evt_") && i1.len() > 4, "{i1}");
    assert_ne!(i1, i2);

    let (_d, p) = temp_db();
    let mut s = Store::open(&p).expect("open");
    let a = s.append(event(1)).expect("append");
    let b = s.append(event(2)).expect("append");
    assert!(a.event_id.starts_with("evt_"), "{}", a.event_id);
    assert_ne!(a.event_id, b.event_id);
    let st = parse(&s.stored().expect("stored")[0].1);
    let h = &st["predicate"]["header"];
    assert_eq!(h["event_id"], json!(a.event_id));
    let rec = h["recorded_at"].as_str().expect("recorded_at string");
    assert!(is_rfc3339_utc_millis(rec), "recorded_at: {rec}");
    let occ = h["occurred_at"].as_str().expect("occurred_at string");
    assert!(is_rfc3339_utc_millis(occ), "occurred_at: {occ}");
    verify_ok(&s);
}

// ---------------------------------------------------------------------------
// R7: files and schema version.
// ---------------------------------------------------------------------------

#[test]
fn r7_open_creates_file_and_schema() {
    let (_d, p) = temp_db();
    assert!(!p.exists());
    let s = Store::open(&p).expect("open");
    assert!(p.exists(), "open creates the db file");
    let h = verify_ok(&s);
    assert_eq!(h.count, 0);
    assert_eq!(h.last_hash, None);
    assert!(s.stored().expect("stored").is_empty());

    let conn = raw(&p);
    let v: String = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'schema_version'",
            [],
            |r| r.get(0),
        )
        .expect("meta.schema_version");
    assert_eq!(v, SCHEMA_VERSION.to_string());
    assert_eq!(SCHEMA_VERSION, 1);
}

#[test]
fn r7_open_existing_store_is_not_reinitialised() {
    let (_d, p) = temp_db();
    store_with(&p, 2);
    let s = Store::open(&p).expect("reopen");
    assert_eq!(s.stored().expect("stored").len(), 2);
}

#[test]
fn r7_unknown_schema_version_is_an_error() {
    let (_d, p) = temp_db();
    store_with(&p, 1);
    {
        let conn = raw(&p);
        let n = conn
            .execute(
                "UPDATE meta SET value = '999' WHERE key = 'schema_version'",
                [],
            )
            .expect("edit meta");
        assert_eq!(n, 1);
    }
    match Store::open(&p) {
        Err(StoreError::Schema(_)) => {}
        Err(e) => panic!("expected StoreError::Schema, got {e:?}"),
        Ok(_) => panic!("unknown schema version must not open"),
    }
    match Store::open_with(&p, fixed_clock(), seq_ids("a", 2)) {
        Err(StoreError::Schema(_)) => {}
        Err(e) => panic!("expected StoreError::Schema, got {e:?}"),
        Ok(_) => panic!("unknown schema version must not open"),
    }
    // Never a silent migration: the value is left as it was.
    let v: String = raw(&p)
        .query_row(
            "SELECT value FROM meta WHERE key = 'schema_version'",
            [],
            |r| r.get(0),
        )
        .expect("meta");
    assert_eq!(v, "999");
}

#[test]
fn r7_unknown_schema_version_writes_nothing() {
    // Review finding F3: open must read the version first and write nothing
    // to a file it does not understand. With the triggers dropped, any
    // CREATE TRIGGER from open would reappear in sqlite_master.
    let (_d, p) = temp_db();
    store_with(&p, 1);
    {
        let conn = raw(&p);
        drop_triggers(&conn);
        conn.execute(
            "UPDATE meta SET value = '999' WHERE key = 'schema_version'",
            [],
        )
        .expect("edit meta");
    }
    let objects_before: Vec<(String, String)> = schema_objects(&p);
    match Store::open(&p) {
        Err(StoreError::Schema(_)) => {}
        Err(e) => panic!("expected StoreError::Schema, got {e:?}"),
        Ok(_) => panic!("unknown schema version must not open"),
    }
    let triggers: i64 = raw(&p)
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND tbl_name = 'events'",
            [],
            |r| r.get(0),
        )
        .expect("count triggers");
    assert_eq!(
        triggers, 0,
        "open wrote triggers into an unknown-version file"
    );
    assert_eq!(
        schema_objects(&p),
        objects_before,
        "open changed the schema"
    );
    let v: String = raw(&p)
        .query_row(
            "SELECT value FROM meta WHERE key = 'schema_version'",
            [],
            |r| r.get(0),
        )
        .expect("meta");
    assert_eq!(v, "999");
}

fn schema_objects(p: &std::path::Path) -> Vec<(String, String)> {
    let conn = raw(p);
    let mut stmt = conn
        .prepare("SELECT type, name FROM sqlite_master ORDER BY type, name")
        .expect("prepare");
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .expect("query")
        .map(|r| r.expect("row"))
        .collect()
}

// ---------------------------------------------------------------------------
// R3 / review finding F1: integers outside the exact f64 range (|n| > 2^53-1)
// in body or actor are rejected, never silently rewritten by JCS.
// ---------------------------------------------------------------------------

const MAX_SAFE: i64 = 9_007_199_254_740_991;

fn with_body(body: Value) -> NewEvent {
    let mut ev = event(1);
    ev.body = body;
    ev
}

/// Appends `bad` after one good event and checks it is rejected with
/// `Invalid`, that nothing changed, and that the chain continues at seq 2.
fn assert_rejected(bad: NewEvent, what: &str) {
    let (_d, p) = temp_db();
    let mut s = det_store(&p);
    let a1 = s.append(event(1)).expect("good append");
    let before = s.stored().expect("stored");
    match s.append(bad) {
        Err(StoreError::Invalid(_)) => {}
        Err(e) => panic!("{what}: expected StoreError::Invalid, got {e:?}"),
        Ok(a) => panic!("{what}: accepted as seq {}", a.seq),
    }
    assert_eq!(s.stored().expect("stored"), before, "{what}: store changed");
    let h = verify_ok(&s);
    assert_eq!(h.count, 1, "{what}");
    assert_eq!(h.last_hash, Some(a1.hash), "{what}");
    let a2 = s.append(event(2)).expect("good append after rejection");
    assert_eq!(a2.seq, 2, "{what}: next good append gets the next seq");
    let st = parse(&s.stored().expect("stored")[1].1);
    assert_eq!(st["predicate"]["header"]["prev"], json!(hex(&a1.hash)));
    verify_ok(&s);
}

#[test]
fn f1_rejects_u64_max_in_body() {
    assert_rejected(with_body(json!({"n": u64::MAX})), "u64::MAX");
}

#[test]
fn f1_rejects_two_pow_53_in_body() {
    assert_rejected(with_body(json!({"n": 9_007_199_254_740_992_u64})), "2^53");
    assert_rejected(
        with_body(json!({"n": 9_007_199_254_740_992_i64})),
        "2^53 as i64",
    );
}

#[test]
fn f1_rejects_i64_min_in_body() {
    assert_rejected(with_body(json!({"n": i64::MIN})), "i64::MIN");
}

#[test]
fn f1_rejects_minus_two_pow_53_in_body() {
    assert_rejected(with_body(json!({"n": -9_007_199_254_740_992_i64})), "-2^53");
}

#[test]
fn f1_rejects_nested_big_integer_in_body() {
    assert_rejected(
        with_body(json!({"x": [{"y": 1_u64 << 60}]})),
        "nested in array/object",
    );
    assert_rejected(with_body(json!({"a": [[1, 2, [u64::MAX]]]})), "deep array");
}

#[test]
fn f1_rejects_big_integer_in_flat_array() {
    assert_rejected(with_body(json!({"list": [1, 1_u64 << 54]})), "flat array");
}

#[test]
fn f1_rejects_big_integer_in_actor() {
    let mut ev = event(1);
    ev.actor = json!({"type": "cli", "id": "x", "n": 1_u64 << 60});
    assert_rejected(ev, "actor");
    let mut ev = event(1);
    ev.actor = json!({"type": "cli", "id": "x", "meta": [{"n": i64::MIN}]});
    assert_rejected(ev, "nested in actor");
}

#[test]
fn f1_accepts_max_safe_integers_exactly() {
    let (_d, p) = temp_db();
    let mut s = det_store(&p);
    let body = json!({"pos": MAX_SAFE, "neg": -MAX_SAFE, "arr": [MAX_SAFE, -MAX_SAFE]});
    s.append(with_body(body.clone()))
        .expect("2^53-1 is accepted");
    let bytes = &s.stored().expect("stored")[0].1;
    let text = std::str::from_utf8(bytes).expect("utf8");
    assert!(text.contains("9007199254740991"), "{text}");
    assert!(text.contains("-9007199254740991"), "{text}");
    let st = parse(bytes);
    assert_eq!(st["predicate"]["body"]["pos"].as_i64(), Some(MAX_SAFE));
    assert_eq!(st["predicate"]["body"]["neg"].as_i64(), Some(-MAX_SAFE));
    assert_eq!(st["predicate"]["body"]["arr"], json!([MAX_SAFE, -MAX_SAFE]));
    verify_ok(&s);
}

#[test]
fn f1_accepts_floats() {
    // Floats are f64 already; JCS writes them exactly (RFC 8785 §3.2.2.3),
    // including 1e21, whose magnitude exceeds 2^53.
    let (_d, p) = temp_db();
    let mut s = det_store(&p);
    let body: Value =
        serde_json::from_str(r#"{"a":0.1,"b":1e21,"c":-2.5e300,"d":1.5}"#).expect("json");
    s.append(with_body(body)).expect("floats are accepted");
    let text = String::from_utf8(s.stored().expect("stored")[0].1.clone()).expect("utf8");
    assert!(text.contains("\"a\":0.1"), "{text}");
    assert!(text.contains("\"b\":1e+21"), "{text}");
    assert_eq!(verify_ok(&s).count, 1);
}

// ---------------------------------------------------------------------------
// R6 property: random appends, reopen, verify, head = last Appended.hash.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Spec {
    kind: &'static str,
    provenance: &'static str,
    occurred_at: Option<String>,
    body: Value,
}

fn arb_body() -> impl Strategy<Value = Value> {
    let text = prop::collection::vec(any::<char>(), 0..10)
        .prop_map(|cs| cs.into_iter().collect::<String>());
    let num = prop_oneof![
        // Valid inputs only: integers within +-(2^53 - 1) (R3 / F1). Rejection
        // of larger ones is covered by the f1_* tests.
        prop_oneof![
            (-MAX_SAFE..=MAX_SAFE).prop_map(Value::from),
            Just(Value::from(MAX_SAFE)),
            Just(Value::from(-MAX_SAFE)),
        ],
        (prop::num::f64::POSITIVE
            | prop::num::f64::NEGATIVE
            | prop::num::f64::NORMAL
            | prop::num::f64::SUBNORMAL
            | prop::num::f64::ZERO)
            .prop_map(Value::from),
    ];
    (
        text.clone(),
        num,
        any::<bool>(),
        prop::collection::vec(text, 0..3),
    )
        .prop_map(|(t, n, b, tags)| json!({"text": t, "n": n, "flag": b, "tags": tags}))
}

fn arb_spec() -> impl Strategy<Value = Spec> {
    (
        prop::sample::select(vec![
            "decision_point.opened",
            "decision.made",
            "harness.event",
        ]),
        prop::sample::select(vec!["human_explicit", "engine", "backfill"]),
        prop::option::of(Just("2024-02-29T23:59:59.999Z".to_string())),
        arb_body(),
    )
        .prop_map(|(kind, provenance, occurred_at, body)| Spec {
            kind,
            provenance,
            occurred_at,
            body,
        })
}

fn to_new_event(s: &Spec) -> NewEvent {
    NewEvent {
        kind: s.kind.to_string(),
        actor: actor(),
        provenance: s.provenance.to_string(),
        occurred_at: s.occurred_at.clone(),
        body: s.body.clone(),
    }
}

proptest! {
    #![proptest_config(common::proptest_config(32))]

    #[test]
    fn r6_prop_random_appends_reopen_verify(specs in prop::collection::vec(arb_spec(), 0..12)) {
        let (_d, p) = temp_db();
        let mut last = None;
        {
            let mut s = det_store(&p);
            for (i, sp) in specs.iter().enumerate() {
                let a = s.append(to_new_event(sp))
                    .map_err(|e| TestCaseError::fail(format!("append #{i}: {e:?}")))?;
                prop_assert_eq!(a.seq, i as u64 + 1);
                last = Some(a.hash);
            }
        }
        let s = det_store(&p);
        let h = s.verify().map_err(|e| TestCaseError::fail(format!("verify: {e:?}")))?;
        prop_assert_eq!(h.count, specs.len() as u64);
        prop_assert_eq!(h.last_hash, last);

        // Bodies survive as given (content is stored as given in C1).
        let stored = s.stored().map_err(|e| TestCaseError::fail(format!("{e:?}")))?;
        for ((_, bytes), sp) in stored.iter().zip(&specs) {
            let st: Value = serde_json::from_slice(bytes)
                .map_err(|e| TestCaseError::fail(format!("{e}")))?;
            prop_assert_eq!(canonical(&st["predicate"]["body"]), canonical(&sp.body));
            prop_assert_eq!(&st["predicate"]["header"]["kind"], &json!(sp.kind));
        }
    }
}
