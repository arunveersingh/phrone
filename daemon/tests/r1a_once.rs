//! specs/R1a R8 (decision 062 §2; C2d R2; E1a R13): every extracted
//! `decision.proposed` carries `once: "hmac-sha256:…"` in clear; the
//! once-index reads `once` first and the encrypted source only for
//! candidates written before R1a. A forgotten candidate is never proposed
//! again.
//!
//! Written by the test author from the spec only (tests first, tier 1).
//! The daemon runs unbound (`Daemon::start_unbound`) over socket pairs,
//! with the fake peer source of `common` (the shim is pid `SHIM_PID`),
//! as `extract.rs` does.
//!
//! Assumed: `once` is a field of the event body (`predicate.body.once`),
//! "in clear" (R8). The exact HMAC input (principal, item encoding) is not
//! recomputed here: only its form and that it differs per candidate.

mod common;

use std::path::{Path, PathBuf};

use common::*;
use phrone_core::keys::KeyRing;
use phrone_core::ledger::{Ledger, Write as LWrite};
use phrone_core::registry::Registry;
use phrone_core::store::{Store, SystemClock, UuidV7Ids};
use serde_json::{Value, json};

// ---------------------------------------------------------------- helpers

fn extract_ok(c: &mut Conn, body: &Value) -> Value {
    let r = c.send(&request("POST", "/v0/extract", &[], Some(body)));
    assert_eq!(r.status, 200, "extract refused: {}", r.text());
    r.json()
}

fn answer(
    sessions: u64,
    proposals: u64,
    approved: u64,
    ao: u64,
    already: u64,
    waiting: u64,
) -> Value {
    json!({
        "sessions": sessions,
        "proposals": proposals,
        "approved": approved,
        "assistant_only": ao,
        "already": already,
        "waiting": waiting,
    })
}

/// cc/s1 approved ("yes"), cc/s2 rejected ("no"), kiro/s3 waiting.
fn three_sessions(c: &mut Conn) {
    c.stored(&turn_body(
        "t1",
        "cc",
        "s1",
        "agent",
        "I recommend using zebra-ledger for the store.",
    ));
    c.stored(&turn_body("t2", "cc", "s1", "owner", "yes"));
    c.stored(&turn_body(
        "t3",
        "cc",
        "s2",
        "agent",
        "I suggest caching the index.",
    ));
    c.stored(&turn_body("t4", "cc", "s2", "owner", "no"));
    c.stored(&turn_body(
        "t5",
        "kiro",
        "s3",
        "agent",
        "I propose sharding by tenant.",
    ));
}

fn global(fx: &Fx) -> PathBuf {
    fx.path("global.db")
}

fn open_ledger(fx: &Fx, db: &Path) -> Ledger {
    let keys = KeyRing::open(&fx.home.join("keys.db"), master()).expect("keys.db");
    let store = Store::open_with_keys(db, Box::new(SystemClock), Box::new(UuidV7Ids), keys)
        .unwrap_or_else(|e| panic!("open {}: {e:?}", db.display()));
    Ledger::open(store).unwrap_or_else(|e| panic!("ledger: {e:?}"))
}

/// Move the registry head of `db` over what the test wrote behind the
/// stopped daemon (when `db` is registered).
fn rebaseline(fx: &Fx, db: &Path) {
    let toml = fx.path("projects.toml");
    if !toml.exists() {
        return;
    }
    let mut r = Registry::load(&toml).expect("load registry");
    if r.entry(db).is_none() {
        return;
    }
    let s = Store::open(db).expect("open");
    r.record_head(db, &s).expect("record_head");
    r.save().expect("save registry");
}

/// `(object_id, body, decrypted content)` of every `decision.proposed` in
/// `db` (daemon stopped).
fn proposals(fx: &Fx, db: &Path) -> Vec<(String, Value, Value)> {
    let keys = KeyRing::open(&fx.home.join("keys.db"), master()).expect("keys.db");
    let store =
        Store::open_with_keys(db, Box::new(SystemClock), Box::new(UuidV7Ids), keys).expect("open");
    rows(db)
        .into_iter()
        .filter_map(|(seq, b)| {
            let v: Value = serde_json::from_slice(&b).expect("json");
            let p = &v["predicate"];
            if p["header"]["kind"] != json!("decision.proposed") {
                return None;
            }
            let c = store
                .content(u64::try_from(seq).expect("seq"))
                .ok()
                .flatten()
                .unwrap_or(Value::Null);
            Some((
                p["body"]["object_id"].as_str().unwrap_or("").to_string(),
                p["body"].clone(),
                c,
            ))
        })
        .collect()
}

fn is_lower_hex(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

// ---------------------------------------------------------------- R8

/// specs/R1a R8: every `decision.proposed` the extractor writes carries
/// in clear `once: "hmac-sha256:<64 hex>"`; candidates of different
/// `(proposal_turn, item)` get different values; no turn id is in it.
#[test]
fn r8_extracted_proposal_carries_once_in_clear() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    three_sessions(&mut c);
    assert_eq!(extract_ok(&mut c, &json!({})), answer(3, 3, 1, 1, 0, 1));
    c.close();
    fx.stop();
    let got = proposals(&fx, &global(&fx));
    let rules: Vec<&(String, Value, Value)> = got
        .iter()
        .filter(|(_, _, c)| c["extractor"] == json!("rules-v1"))
        .collect();
    assert_eq!(rules.len(), 2, "{got:?}");
    let mut onces = Vec::new();
    for (id, body, _) in &rules {
        let once = body["once"]
            .as_str()
            .unwrap_or_else(|| panic!("{id}: no `once` in the clear body: {body}"));
        let hex = once
            .strip_prefix("hmac-sha256:")
            .unwrap_or_else(|| panic!("{id}: once {once:?}"));
        assert!(is_lower_hex(hex, 64), "{id}: once {once:?}");
        for turn in ["t1", "t3"] {
            assert!(!once.contains(turn), "no turn id in clear: {once}");
        }
        onces.push(once.to_string());
    }
    assert_ne!(onces[0], onces[1], "one fingerprint per candidate");
}

/// specs/R1a R8 (062 §2): forget a candidate, restart, extract: it is not
/// proposed again (it counts as already proposed).
#[test]
fn r8_forgotten_candidate_not_proposed_again() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    three_sessions(&mut c);
    assert_eq!(extract_ok(&mut c, &json!({})), answer(3, 3, 1, 1, 0, 1));
    c.close();
    fx.stop();

    // The owner forgets the approved candidate of cc/s1.
    let db = global(&fx);
    let s1 = proposals(&fx, &db)
        .into_iter()
        .find(|(_, _, c)| c["source"]["session_id"] == json!("s1"))
        .expect("the s1 candidate")
        .0;
    {
        let mut l = open_ledger(&fx, &db);
        l.write(
            LWrite::DecisionForgotten { id: s1.clone() },
            json!({"type": "human", "id": "owner"}),
            "human_explicit",
        )
        .unwrap_or_else(|e| panic!("forget: {e:?}"));
    }
    rebaseline(&fx, &db);
    let before = proposals(&fx, &db).len();

    fx.start();
    let mut c = fx.conn();
    assert_eq!(
        extract_ok(&mut c, &json!({})),
        answer(3, 3, 0, 0, 2, 1),
        "the forgotten candidate counts as already proposed"
    );
    c.close();
    fx.stop();
    assert_eq!(proposals(&fx, &db).len(), before, "nothing proposed again");
}

/// specs/R1a R8: a candidate written before R1a (no `once`) still counts
/// in the index: its encrypted source is read.
#[test]
fn r8_pre_r1a_candidate_without_once_still_counts() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    three_sessions(&mut c);
    c.close();
    fx.stop();
    // A rules candidate for cc/s1 (proposal turn t1, item 0), as E1a wrote
    // it: no `once` in the body.
    let db = global(&fx);
    {
        let mut l = open_ledger(&fx, &db);
        l.write(
            LWrite::DecisionProposed {
                content: json!({
                    "statement": "Use zebra-ledger for the store",
                    "approval": {"quote": "yes", "certainty": "clear", "observed": true,
                                 "added_after_approval": []},
                    "source": {"host": "cc", "session_id": "s1", "proposal_turn": "t1",
                               "reply_turn": "t2", "item": 0},
                    "extractor": "rules-v1",
                    "mode": "none",
                }),
                origin: "owner_approved_proposal".into(),
            },
            json!({"type": "service", "id": "phroned@0.0.0"}),
            "engine",
        )
        .unwrap_or_else(|e| panic!("propose: {e:?}"));
    }
    rebaseline(&fx, &db);
    let old = proposals(&fx, &db);
    assert_eq!(old.len(), 1, "precondition");
    assert!(old[0].1.get("once").is_none(), "precondition: no once");

    fx.start();
    let mut c = fx.conn();
    assert_eq!(
        extract_ok(&mut c, &json!({})),
        answer(3, 3, 0, 1, 1, 1),
        "the pre-R1a candidate counts as already proposed"
    );
    c.close();
    fx.stop();
    let after = proposals(&fx, &db);
    assert_eq!(after.len(), 2, "only the s2 candidate is new: {after:?}");
    let s1: Vec<_> = after
        .iter()
        .filter(|(_, _, c)| c["source"]["session_id"] == json!("s1"))
        .collect();
    assert_eq!(s1.len(), 1, "s1 not proposed twice");
}
