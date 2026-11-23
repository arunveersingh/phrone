//! specs/C3 §8c (after the independent review): R11b (the chain is verified
//! before replay), R2b (the follow-up writes of a forget are the owner's),
//! R9b (crash recovery between a forget event and its `content.forgotten`).

mod common;
mod ledger_common;

use std::path::Path;

use common::{drop_triggers, hex, keyed_store, put_bytes, raw, sha256};
use ledger_common::*;
use phrone_core::ledger::{Ledger, LedgerError, Write};
use phrone_core::objects::LinkType;
use serde_json::{Value, json};

/// The owner's actor for forgets, distinct from `common::actor()`.
fn owner() -> Value {
    json!({"type": "human", "id": "owner-forgets"})
}

/// Phrone's actor for proposals made after a forget.
fn engine() -> Value {
    json!({"type": "system", "id": "phrone-engine"})
}

fn rows(path: &Path) -> i64 {
    raw(path)
        .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
        .expect("count")
}

fn stored(path: &Path, seq: i64) -> Value {
    common::statement(&raw(path), seq)
}

/// Close the ledger of `fx`, keeping its files; returns (dir, db path).
fn close(fx: Fx) -> (tempfile::TempDir, std::path::PathBuf) {
    let (r, dir, path, _) = fx.try_reopen();
    drop(r.expect("the log replays before it is touched"));
    (dir, path)
}

// ---------------------------------------------------------------------------
// R11b: the chain is verified before replay; nothing is written to an
// unverified log.
// ---------------------------------------------------------------------------

/// Three events; event 2's actor is edited (rules R3–R8 still hold).
fn edited_actor(fresh_digest: bool) -> (tempfile::TempDir, std::path::PathBuf) {
    let mut fx = Fx::new();
    let d = fx.decision();
    fx.confirm_decision(&d); // seq 2
    fx.question(); // seq 3
    let (dir, path) = close(fx);
    let conn = raw(&path);
    drop_triggers(&conn);
    let mut st = common::statement(&conn, 2);
    assert_eq!(
        st["predicate"]["header"]["kind"],
        json!("decision.confirmed")
    );
    st["predicate"]["header"]["actor"] = json!({"type": "cli", "id": "tampered"});
    if fresh_digest {
        common::put_statement_with_fresh_digest(&conn, 2, st);
    } else {
        put_bytes(&conn, 2, &phrone_core::jcs::canonical(&st));
    }
    (dir, path)
}

fn expect_replay_at(r: Result<Ledger, LedgerError>, seq: u64, what: &str) {
    match r {
        Err(LedgerError::Replay { seq: s, reason }) => {
            assert_eq!(s, seq, "{what}: must name the first bad event ({reason})");
        }
        Err(e) => panic!("{what}: expected LedgerError::Replay, got {e:?}"),
        Ok(_) => panic!("{what}: an unverified log was replayed as trusted"),
    }
}

#[test]
fn r11b_edited_event_is_named_and_the_log_is_not_trusted() {
    let (_dir, path) = edited_actor(false);
    let before = rows(&path);
    let store = keyed_store(&path, "z");
    assert!(
        store.verify().is_err(),
        "control: the edit breaks the chain"
    );
    expect_replay_at(Ledger::open(store), 2, "subject digest of event 2");
    assert_eq!(rows(&path), before, "nothing appended to an unverified log");
}

/// With a re-sealed digest the edit shows up at the next event's `prev`.
#[test]
fn r11b_resealed_edit_is_named_at_the_first_bad_link() {
    let (_dir, path) = edited_actor(true);
    let before = rows(&path);
    let store = keyed_store(&path, "z");
    let first_bad = match store.verify() {
        Err(e) => e.seq,
        Ok(_) => panic!("control: the edit must break the chain"),
    };
    expect_replay_at(Ledger::open(store), first_bad, "prev of the next event");
    assert_eq!(rows(&path), before);
}

/// An unverified log that would also need crash recovery (R9b) gets no
/// recovery write either.
#[test]
fn r11b_no_recovery_write_on_an_unverified_log() {
    let mut fx = Fx::new();
    let d = fx.active_decision();
    fx.question();
    let (_dir, path) = close(fx);
    // Crash shape: a decision.forgotten without its content.forgotten ...
    let body = json!({"object_id": d, "transition": 8});
    craft_as(&path, "evt_x1", "decision.forgotten", HUMAN, owner(), body);
    // ... and a broken chain before it.
    let conn = raw(&path);
    drop_triggers(&conn);
    let mut st = common::statement(&conn, 2);
    st["predicate"]["header"]["actor"] = json!({"type": "cli", "id": "tampered"});
    put_bytes(&conn, 2, &phrone_core::jcs::canonical(&st));
    drop(conn);
    let before = rows(&path);
    expect_replay_at(Ledger::open(keyed_store(&path, "z")), 2, "broken chain");
    assert_eq!(rows(&path), before, "no content.forgotten appended");
}

// ---------------------------------------------------------------------------
// R2b: every content.forgotten a forget causes carries the forget's actor
// and provenance.
// ---------------------------------------------------------------------------

/// Every `content.forgotten` stored after `from_seq`: (subject, actor, provenance).
fn forgets_after(fx: &Fx, from_seq: u64) -> Vec<(String, Value, String)> {
    fx.l.store()
        .stored()
        .expect("stored")
        .into_iter()
        .filter(|(s, _)| *s > from_seq)
        .map(|(s, _)| statement(&fx.l, s))
        .filter(|v| v["predicate"]["header"]["kind"] == json!("content.forgotten"))
        .map(|v| {
            let h = &v["predicate"]["header"];
            (
                v["predicate"]["body"]["subject"]
                    .as_str()
                    .unwrap_or("")
                    .to_string(),
                h["actor"].clone(),
                h["provenance"].as_str().unwrap_or("").to_string(),
            )
        })
        .collect()
}

fn assert_all_owners(got: &[(String, Value, String)], must_cover: &[&str], what: &str) {
    for s in must_cover {
        assert!(
            got.iter().any(|(subject, _, _)| subject == s),
            "{what}: no content.forgotten for {s}: {got:?}"
        );
    }
    for (subject, actor, prov) in got {
        assert_eq!(actor, &owner(), "{what}: actor of the forget of {subject}");
        assert_eq!(prov, HUMAN, "{what}: provenance of the forget of {subject}");
    }
}

#[test]
fn r2b_decision_forget_follow_ups_are_the_owners() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let f = fx.fact_current();
    let d = fx.active_decision();
    let a = fx.link_quoted(LinkType::Answers, &d, &q, "r2b-a");
    fx.confirm_link(&a.object_id);
    let p = fx.link_quoted(LinkType::Follows, &f, &d, "r2b-p"); // stays proposed
    let w =
        fx.l.write(Write::DecisionForgotten { id: d.clone() }, owner(), HUMAN)
            .expect("forget");
    let got = forgets_after(&fx, w.seq);
    assert_all_owners(
        &got,
        &[&d, &a.object_id, &p.object_id],
        "decision.forgotten",
    );
}

#[test]
fn r2b_wording_forget_follow_ups_are_the_owners() {
    let mut fx = Fx::new();
    let q = fx.question();
    let w = fx.wording();
    let s = fx.link_quoted(LinkType::SameAs, &w, &q, "r2b-s");
    fx.confirm_link(&s.object_id);
    let x =
        fx.l.write(Write::WordingForgotten { id: w.clone() }, owner(), HUMAN)
            .expect("forget");
    let got = forgets_after(&fx, x.seq);
    assert_all_owners(&got, &[&w, &s.object_id], "wording.forgotten");
}

/// A quote of a link proposed later to an already-forgotten end is forgotten
/// at once, as the owner's forget, also when the engine proposes the link.
#[test]
fn r2b_later_link_to_a_forgotten_end_is_forgotten_as_the_owners() {
    for (forget_decision, provenance) in [(true, ENGINE), (false, ENGINE), (true, MINED)] {
        let mut fx = Fx::new();
        let q = fx.question();
        let end = if forget_decision {
            let d = fx.active_decision();
            fx.l.write(Write::DecisionForgotten { id: d.clone() }, owner(), HUMAN)
                .expect("forget decision");
            d
        } else {
            let w = fx.wording();
            fx.l.write(Write::WordingForgotten { id: w.clone() }, owner(), HUMAN)
                .expect("forget wording");
            w
        };
        let l =
            fx.l.write(
                Fx::link_write(LinkType::Follows, &end, &q, Some(secret("r2b-late"))),
                engine(),
                provenance,
            )
            .expect("a link to a forgotten end may be proposed");
        let what = format!("late link (decision end: {forget_decision}, {provenance})");
        assert_eq!(fx.content(l.seq), None, "{what}: quote forgotten at once");
        assert!(
            !fx.in_files(&secret("r2b-late")),
            "{what}: quote in the files"
        );
        let got = forgets_after(&fx, l.seq);
        assert_all_owners(&got, &[&l.object_id], &what);
        // The link's own event stays the engine's.
        let st = statement(&fx.l, l.seq);
        assert_eq!(st["predicate"]["header"]["actor"], engine(), "{what}");
        assert_eq!(st["predicate"]["header"]["provenance"], json!(provenance));
    }
}

// ---------------------------------------------------------------------------
// R9b: crash recovery between the forget event and its content.forgotten.
// ---------------------------------------------------------------------------

/// Append a crafted, chain-valid statement (as `common::insert_crafted`, with
/// the given provenance and actor). Returns its seq.
fn craft_as(
    path: &Path,
    event_id: &str,
    kind: &str,
    provenance: &str,
    actor: Value,
    body: Value,
) -> u64 {
    let conn = raw(path);
    let (last_seq, last_bytes): (i64, Vec<u8>) = conn
        .query_row(
            "SELECT seq, bytes FROM events ORDER BY seq DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("last row");
    let mut st: Value = serde_json::from_slice(&last_bytes).expect("json");
    let h = &mut st["predicate"]["header"];
    h["event_id"] = json!(event_id);
    h["kind"] = json!(kind);
    h["provenance"] = json!(provenance);
    h["actor"] = actor;
    h["prev"] = json!(hex(&sha256(&last_bytes)));
    h["payload_key_id"] = Value::Null;
    st["predicate"]["body"] = body;
    st["subject"][0]["name"] = json!(event_id);
    let digest = hex(&sha256(&phrone_core::jcs::canonical(&st["predicate"])));
    st["subject"][0]["digest"]["sha256"] = Value::String(digest);
    let bytes = phrone_core::jcs::canonical(&st);
    let seq = last_seq + 1;
    conn.execute(
        "INSERT INTO events (seq, event_id, bytes, hash) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![seq, event_id, bytes, sha256(&bytes).to_vec()],
    )
    .expect("insert crafted");
    u64::try_from(seq).expect("seq")
}

/// The setup before the forget: (fixture, id of the object to forget, seq of
/// its content event).
fn setup(wording: bool) -> (Fx, String, u64) {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let f = fx.fact_current();
    if wording {
        let w = fx.wording_w("r9b-w");
        fx.link(LinkType::Follows, &f, &q);
        (fx, w.object_id, w.seq)
    } else {
        let d = fx.decision_w("r9b-d");
        fx.confirm_decision(&d.object_id);
        fx.link(LinkType::Follows, &f, &q);
        (fx, d.object_id, d.seq)
    }
}

fn forget_write(wording: bool, id: &str) -> Write {
    if wording {
        Write::WordingForgotten { id: id.into() }
    } else {
        Write::DecisionForgotten { id: id.into() }
    }
}

fn r9b_case(wording: bool) {
    let what = if wording {
        "wording.forgotten"
    } else {
        "decision.forgotten"
    };
    let tag = if wording { "r9b-w" } else { "r9b-d" };
    // Normal path.
    let (mut normal, id, _) = setup(wording);
    let fw = normal
        .l
        .write(forget_write(wording, &id), owner(), HUMAN)
        .expect("forget");
    let forget_st = statement(&normal.l, fw.seq);
    assert_eq!(forget_st["predicate"]["header"]["kind"], json!(what));
    let want_objects = normal.l.objects();
    let want_digest = normal.l.state_digest();

    // Crash path: the same log up to the forget event, then the forget event
    // alone (no content.forgotten, key still live).
    let (crash, id2, content_seq) = setup(wording);
    assert_eq!(id2, id, "deterministic ids");
    let (_dir, path) = close(crash);
    let body = forget_st["predicate"]["body"].clone();
    let forget_seq = craft_as(&path, "evt_x1", what, HUMAN, owner(), body);
    let before = rows(&path);
    {
        let store = keyed_store(&path, "c1");
        assert!(store.verify().is_ok(), "the crash log is chain-valid");
        assert!(
            store.content(content_seq).expect("content").is_some(),
            "control: the key is still live before open"
        );
    }

    let l = Ledger::open(keyed_store(&path, "c2"))
        .unwrap_or_else(|e| panic!("{what}: recovery open failed: {e:?}"));
    assert_eq!(
        l.store().content(content_seq).expect("content"),
        None,
        "{what}: key destroyed"
    );
    assert!(
        !l.store().plaintext_in_files(&secret(tag)).expect("scan"),
        "{what}: plaintext in the files"
    );
    let after = rows(&path);
    assert_eq!(after, before + 1, "{what}: exactly one recovery write");
    let rec = stored(&path, after);
    let h = &rec["predicate"]["header"];
    assert_eq!(h["kind"], json!("content.forgotten"), "{what}");
    assert_eq!(rec["predicate"]["body"]["subject"], json!(id), "{what}");
    assert_eq!(
        h["actor"],
        owner(),
        "{what}: actor of the forget event (R2b)"
    );
    assert_eq!(h["provenance"], json!(HUMAN), "{what}");
    assert!(u64::try_from(after).expect("seq") > forget_seq);
    assert_eq!(
        l.objects(),
        want_objects,
        "{what}: same objects as the normal path"
    );
    assert_eq!(l.state_digest(), want_digest, "{what}: same digest");
    drop(l);

    // A second open appends nothing and gives the same state.
    let l = Ledger::open(keyed_store(&path, "c3")).expect("second open");
    assert_eq!(rows(&path), after, "{what}: second open appended");
    assert_eq!(l.objects(), want_objects);
    assert_eq!(l.state_digest(), want_digest);
}

#[test]
fn r9b_decision_forgotten_without_content_forgotten_is_finished_on_open() {
    r9b_case(false);
}

#[test]
fn r9b_wording_forgotten_without_content_forgotten_is_finished_on_open() {
    r9b_case(true);
}
