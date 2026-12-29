//! specs/R1a R8 for E1b's model candidates: "The once-index (E1a R13, and
//! E1b's R11 when it lands) reads `once` first and the encrypted source
//! only for candidates written before R1a. A forgotten candidate is then
//! never proposed again."
//!
//! Regression tests written before the fix, when wp/R1a took in main with
//! E1b: model candidates (`extractor: local-v1`) were written without
//! `once`, and their index (E1b R11) was rebuilt from decrypted content,
//! where a forgotten candidate is skipped. After a restart the next local
//! run proposed the forgotten candidate again.
//!
//! The daemon runs unbound over socket pairs, against the fake runtime on
//! loopback (`e1b_fake`), as in `e1b_extract.rs`.

mod common;
mod e1b_fake;

use std::path::{Path, PathBuf};

use common::*;
use e1b_fake::{Fake, Reply, Seen, turn_no};
use phrone_core::keys::KeyRing;
use phrone_core::ledger::{Ledger, Write as LWrite};
use phrone_core::registry::Registry;
use phrone_core::store::testing::FixedClock;
use phrone_core::store::{Store, SystemClock, UuidV7Ids};
use phrone_core::turnlog::{NewTurn, Role, Standing, TurnLog};
use serde_json::{Value, json};

const MODEL: &str = "test-model";
const OLD: &str = "2026-01-01T10:00:00.000Z";
const P1: &str = "/work/p1";

// ---------------------------------------------------------------- helpers

fn extract_ok(c: &mut Conn, body: &Value) -> Value {
    let r = c.send(&request("POST", "/v0/extract", &[], Some(body)));
    assert_eq!(r.status, 200, "extract refused: {}", r.text());
    r.json()
}

fn local(port: u16) -> Value {
    json!({"mode": "local", "model": MODEL, "port": port})
}

fn global(fx: &Fx) -> PathBuf {
    fx.path("global.db")
}

/// Session cc/s1, ended: a1 (no rules marker) approved by a2; a3 (a rules
/// proposal) approved by a4.
fn append_session(fx: &Fx) {
    let turns: [(&str, Role, &str); 4] = [
        (
            "a1",
            Role::Agent,
            "We could use SQLite for the store, since it is simple and local.",
        ),
        ("a2", Role::Owner, "yes"),
        (
            "a3",
            Role::Agent,
            "I recommend caching the index in memory.",
        ),
        ("a4", Role::Owner, "ok"),
    ];
    let keys = KeyRing::open(&fx.home.join("keys.db"), master()).expect("keys.db");
    let store = Store::open_with_keys(
        &fx.home.join("turns.db"),
        Box::new(FixedClock(OLD.into())),
        Box::new(UuidV7Ids),
        keys,
    )
    .expect("turns.db");
    let mut tl = TurnLog::open(store).unwrap_or_else(|e| panic!("TurnLog::open: {e:?}"));
    for (id, role, text) in turns {
        tl.append(NewTurn {
            turn_id: id.to_string(),
            host: "cc".into(),
            session_id: "s1".into(),
            project: P1.into(),
            role,
            text: text.to_string(),
            standing: match role {
                Role::Owner => Standing::HumanObserved,
                Role::Agent => Standing::Agent,
            },
            caller: json!({"verified": true, "test": "r1a-once-model"}),
        })
        .unwrap_or_else(|e| panic!("append {id}: {e:?}"));
    }
}

fn fx_with_session() -> Fx {
    let mut fx = Fx::bare();
    fx.start();
    fx.stop();
    append_session(&fx);
    fx.start();
    fx
}

/// The model approves a1 (the SQLite proposal) for this session's prompt.
fn fake() -> Fake {
    Fake::start(|s: &Seen| {
        let p = s.prompt();
        if !p.contains("We could use SQLite") {
            return Reply::content(&json!({"decisions": []}).to_string());
        }
        let n = |needle: &str| turn_no(&p, needle);
        Reply::content(
            &json!({"decisions": [
                {"statement": "Use SQLite for the store", "proposal_turn": n("We could use SQLite"),
                 "proposal_quote": "use SQLite for the store",
                 "approval_turn": n("yes"), "approval_quote": "yes"},
            ]})
            .to_string(),
        )
    })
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

fn is_once(v: &Value) -> bool {
    v.as_str()
        .and_then(|s| s.strip_prefix("hmac-sha256:"))
        .is_some_and(|h| {
            h.len() == 64
                && h.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

// ---------------------------------------------------------------- tests

/// R8: a model candidate carries `once` in clear, of the R8 form, and it
/// differs from the rules candidate's.
#[test]
fn r8_model_candidate_carries_once_in_clear() {
    let mut fx = fx_with_session();
    let f = fake();
    let mut c = fx.conn();
    let a = extract_ok(&mut c, &local(f.port));
    assert_eq!(a["model_candidates"], json!(1), "{a}");
    c.close();
    fx.stop();
    let all = proposals(&fx, &global(&fx));
    let model: Vec<_> = all
        .iter()
        .filter(|(_, _, c)| c["extractor"] == json!("local-v1"))
        .collect();
    let rules: Vec<_> = all
        .iter()
        .filter(|(_, _, c)| c["extractor"] == json!("rules-v1"))
        .collect();
    assert_eq!((model.len(), rules.len()), (1, 1), "{all:?}");
    let m = &model[0].1["once"];
    assert!(is_once(m), "model candidate once: {m}");
    // `is_once` admits only `hmac-sha256:` and 64 hex digits, so no turn
    // id is in clear (a substring check would fail by chance: "a1" is hex).
    assert_ne!(m, &rules[0].1["once"], "rules and model keys differ");
}

/// R8: forget a model candidate, restart, run local again: it is not
/// proposed again.
#[test]
fn r8_forgotten_model_candidate_not_proposed_again() {
    let mut fx = fx_with_session();
    let f = fake();
    let mut c = fx.conn();
    let a = extract_ok(&mut c, &local(f.port));
    assert_eq!(a["model_candidates"], json!(1), "{a}");
    c.close();
    fx.stop();

    let db = global(&fx);
    let id = proposals(&fx, &db)
        .into_iter()
        .find(|(_, _, c)| c["extractor"] == json!("local-v1"))
        .expect("the model candidate")
        .0;
    {
        let mut l = open_ledger(&fx, &db);
        l.write(
            LWrite::DecisionForgotten { id },
            json!({"type": "human", "id": "owner"}),
            "human_explicit",
        )
        .unwrap_or_else(|e| panic!("forget: {e:?}"));
    }
    rebaseline(&fx, &db);
    let before = proposals(&fx, &db).len();

    fx.start();
    let mut c = fx.conn();
    let b = extract_ok(&mut c, &local(f.port));
    assert_eq!(b["model_candidates"], json!(0), "proposed again: {b}");
    c.close();
    fx.stop();
    assert_eq!(proposals(&fx, &db).len(), before, "nothing proposed again");
}

/// R8: a model candidate written before R1a (no `once`) still counts: its
/// encrypted source is read, so the next local run proposes nothing.
#[test]
fn r8_pre_r1a_model_candidate_without_once_still_counts() {
    let mut fx = fx_with_session();
    fx.stop();
    let db = global(&fx);
    {
        let mut l = open_ledger(&fx, &db);
        l.write(
            LWrite::DecisionProposed {
                content: json!({
                    "statement": "Use SQLite for the store",
                    "extractor": "local-v1",
                    "model": MODEL,
                    "source": {"proposal_turn": "a1", "host": "cc", "session_id": "s1"},
                }),
                origin: "owner_approved_proposal".into(),
            },
            json!({"type": "agent", "id": "phrone"}),
            "engine",
        )
        .unwrap_or_else(|e| panic!("old candidate: {e:?}"));
    }
    rebaseline(&fx, &db);

    fx.start();
    let f = fake();
    let mut c = fx.conn();
    let a = extract_ok(&mut c, &local(f.port));
    assert_eq!(a["model_candidates"], json!(0), "{a}");
    c.close();
    fx.stop();
    let model = proposals(&fx, &db)
        .into_iter()
        .filter(|(_, _, c)| c["extractor"] == json!("local-v1"))
        .count();
    assert_eq!(model, 1, "only the old candidate");
}

/// E1b R11 with R8's keys (review finding 1): several items of one new
/// proposal turn are all written in one run (they share one `once`, read
/// against the index from before the batch); the next run writes none.
#[test]
fn r8_two_items_of_one_new_proposal_turn_are_both_written() {
    let mut fx = fx_with_session();
    let f = Fake::start(|s: &Seen| {
        let p = s.prompt();
        if !p.contains("We could use SQLite") {
            return Reply::content(&json!({"decisions": []}).to_string());
        }
        let n = |needle: &str| turn_no(&p, needle);
        Reply::content(
            &json!({"decisions": [
                {"statement": "Use SQLite for the store", "proposal_turn": n("We could use SQLite"),
                 "proposal_quote": "use SQLite for the store",
                 "approval_turn": n("yes"), "approval_quote": "yes"},
                {"statement": "Keep the store local", "proposal_turn": n("We could use SQLite"),
                 "proposal_quote": "simple and local",
                 "approval_turn": n("yes"), "approval_quote": "yes"},
            ]})
            .to_string(),
        )
    });
    let mut c = fx.conn();
    let a = extract_ok(&mut c, &local(f.port));
    assert_eq!(a["model_candidates"], json!(2), "{a}");
    let b = extract_ok(&mut c, &local(f.port));
    assert_eq!(b["model_candidates"], json!(0), "{b}");
    c.close();
    fx.stop();
    let model: Vec<_> = proposals(&fx, &global(&fx))
        .into_iter()
        .filter(|(_, _, c)| c["extractor"] == json!("local-v1"))
        .collect();
    assert_eq!(model.len(), 2, "{model:?}");
    assert_eq!(
        model[0].1["once"], model[1].1["once"],
        "one key per proposal turn"
    );
}
