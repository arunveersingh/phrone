//! specs/E1a R9–R14, R16 against the daemon (design §1, §3–§6; decisions
//! 052, 060, 061): `POST /v0/extract`, the caller check, the body, the
//! answer, where candidates are written, once, forgotten turns, health.
//!
//! Written by the test author from the spec only. The daemon runs unbound
//! (`Daemon::start_unbound`) over socket pairs, with the fake peer source of
//! `common` (the shim is pid `SHIM_PID`).
//!
//! Assumed (the spec names the JSON, not the Rust field): health's
//! `extract` object is read from `GET /v0/health`'s JSON only.

mod common;

use std::path::{Path, PathBuf};

use common::*;
use phrone_core::keys::KeyRing;
use phrone_core::registry::StoreCheck;
use phrone_core::store::{NewEvent, Store, SystemClock, UuidV7Ids};
use phroned::api::{self, Group};
use serde_json::{Value, json};

// ---------------------------------------------------------------- helpers

fn extract(c: &mut Conn, body: &Value) -> Resp {
    c.send(&request("POST", "/v0/extract", &[], Some(body)))
}

/// `POST /v0/extract` that must answer 200; the answer's JSON.
fn extract_ok(c: &mut Conn, body: &Value) -> Value {
    let r = extract(c, body);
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

/// A turn of `project`.
fn turn_in(id: &str, host: &str, session: &str, project: &str, role: &str, text: &str) -> Value {
    let mut b = turn_body(id, host, session, role, text);
    b["project"] = json!(project);
    b
}

/// The three sessions most tests use (project `/work/p1`, not registered):
/// - cc/s1: a proposal the owner approves ("yes");
/// - cc/s2: a proposal the owner rejects ("no");
/// - kiro/s3: a proposal with no reply yet (waiting, R9).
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

/// A rules candidate as stored: clear fields and decrypted content.
#[derive(Debug)]
struct Stored {
    origin: String,
    actor: Value,
    provenance: String,
    content: Value,
}

fn open_store(fx: &Fx, db: &Path) -> Store {
    let keys = KeyRing::open(&fx.home.join("keys.db"), master()).expect("keys.db");
    Store::open_with_keys(db, Box::new(SystemClock), Box::new(UuidV7Ids), keys)
        .unwrap_or_else(|e| panic!("open {}: {e:?}", db.display()))
}

/// Every `decision.proposed` written by the rules (`content.extractor` is
/// `rules-v1`) in the store at `db` (daemon stopped first).
fn rule_candidates(fx: &Fx, db: &Path) -> Vec<Stored> {
    let store = open_store(fx, db);
    let mut out = Vec::new();
    for (seq, bytes) in rows(db) {
        let v: Value = serde_json::from_slice(&bytes).expect("json");
        let p = &v["predicate"];
        if p["header"]["kind"] != json!("decision.proposed") {
            continue;
        }
        let content = store
            .content(u64::try_from(seq).expect("seq"))
            .unwrap_or_else(|e| panic!("content of {seq}: {e:?}"))
            .unwrap_or(Value::Null);
        if content["extractor"] != json!("rules-v1") {
            continue;
        }
        out.push(Stored {
            origin: p["body"]["origin"].as_str().unwrap_or("").to_string(),
            actor: p["header"]["actor"].clone(),
            provenance: p["header"]["provenance"].as_str().unwrap_or("").to_string(),
            content,
        });
    }
    out
}

fn sessions_in(c: &[Stored]) -> Vec<String> {
    let mut v: Vec<String> = c
        .iter()
        .map(|s| {
            s.content["source"]["session_id"]
                .as_str()
                .unwrap_or("")
                .to_string()
        })
        .collect();
    v.sort();
    v
}

fn kinds(db: &Path) -> Vec<String> {
    statements(db)
        .iter()
        .map(|v| {
            v["predicate"]["header"]["kind"]
                .as_str()
                .unwrap_or("")
                .to_string()
        })
        .collect()
}

fn global(fx: &Fx) -> PathBuf {
    fx.path("global.db")
}

fn health_extract(c: &mut Conn) -> Value {
    let r = c.get("/v0/health");
    assert_eq!(r.status, 200, "{}", r.text());
    r.json()["extract"].clone()
}

fn bare(s: &str) -> String {
    s.trim()
        .trim_end_matches(['.', '!', '?'])
        .trim_end()
        .to_string()
}

// ---------------------------------------------------------------- R11

/// R11, decision 061 §1: the route joins the API subset that ships.
#[test]
fn r11_route_ships() {
    assert!(
        api::SHIPS.contains(&("POST", "/v0/extract")),
        "SHIPS: {:?}",
        api::SHIPS
    );
    assert_eq!(api::classify("POST", "/v0/extract"), Group::Ships);
    assert_ne!(api::classify("GET", "/v0/extract"), Group::Ships);
}

/// R11: `{}` extracts every session; the answer has exactly R11's keys.
#[test]
fn r11_empty_body_extracts_every_session() {
    let fx = Fx::new();
    let mut c = fx.conn();
    three_sessions(&mut c);
    let a = extract_ok(&mut c, &json!({}));
    assert_eq!(a, answer(3, 3, 1, 1, 0, 1));
}

/// R11, R13: `{"host"}` and `{"host", "session_id"}` narrow the run; what
/// an earlier run wrote counts as `already`.
#[test]
fn r11_filters_by_host_and_session() {
    let fx = Fx::new();
    let mut c = fx.conn();
    three_sessions(&mut c);
    let a = extract_ok(&mut c, &json!({"host": "cc", "session_id": "s1"}));
    assert_eq!(a, answer(1, 1, 1, 0, 0, 0), "one session");
    let a = extract_ok(&mut c, &json!({"host": "cc"}));
    assert_eq!(a, answer(2, 2, 0, 1, 1, 0), "one host");
    let a = extract_ok(&mut c, &json!({"host": "nobody"}));
    assert_eq!(a, answer(0, 0, 0, 0, 0, 0), "unknown host");
    let a = extract_ok(&mut c, &json!({"host": "cc", "session_id": "nope"}));
    assert_eq!(a, answer(0, 0, 0, 0, 0, 0), "unknown session");
    let a = extract_ok(&mut c, &json!({}));
    assert_eq!(a, answer(3, 3, 0, 0, 2, 1), "everything");
}

/// R11: any other key, or a wrong type, is `400 invalid-field`; nothing
/// is written.
#[test]
fn r11_bad_body_is_400_and_writes_nothing() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    three_sessions(&mut c);
    for body in [
        json!({"foo": 1}),
        json!({"host": "cc", "extra": true}),
        json!({"host": 1}),
        json!({"host": null}),
        json!({"host": ["cc"]}),
        json!({"host": "cc", "session_id": 2}),
        json!({"host": "cc", "session_id": null}),
        // `--session` needs `--host` (R15): not one of R11's three shapes.
        json!({"session_id": "s1"}),
    ] {
        let r = extract(&mut c, &body);
        assert_eq!(r.status, 400, "{body}: {}", r.text());
        r.assert_problem(400, "invalid-field");
    }
    // A body that is not an object at all is refused too (its problem type
    // may be the turn route's `bad-request`).
    for body in [json!([]), json!("cc"), json!(1)] {
        let r = extract(&mut c, &body);
        assert_eq!(r.status, 400, "{body}: {}", r.text());
    }
    let h = health_extract(&mut c);
    assert_eq!(h["last_run_at"], Value::Null, "no run: {h}");
    assert_eq!(h["candidates"], json!(0));
    c.close();
    fx.stop();
    assert!(
        rule_candidates(&fx, &global(&fx)).is_empty(),
        "nothing written"
    );
}

/// R11, decision 052, design §4: a caller that is not the expected shim
/// gets `403 forbidden`, and nothing is done.
#[test]
fn r11_other_callers_get_403_and_nothing_is_done() {
    let mut fx = Fx::new();
    {
        let mut c = fx.conn();
        three_sessions(&mut c);
        c.close();
    }
    for mut c in [fx.conn_other(), fx.conn_gone()] {
        let r = extract(&mut c, &json!({}));
        r.assert_problem(403, "forbidden");
        c.close();
    }
    let mut c = fx.conn();
    let h = health_extract(&mut c);
    assert_eq!(h["last_run_at"], Value::Null, "nothing ran: {h}");
    assert_eq!(h["candidates"], json!(0));
    c.close();
    fx.stop();
    assert!(rule_candidates(&fx, &global(&fx)).is_empty());
    // The same turns, from the shim, are extracted (the fixture is sound).
    fx.start();
    let mut c = fx.conn();
    assert_eq!(extract_ok(&mut c, &json!({})), answer(3, 3, 1, 1, 0, 1));
}

/// R11: with no expected shim known, every call is refused, the shim's
/// own binary included.
#[test]
fn r11_no_expected_shim_refuses_everyone() {
    let mut fx = Fx::bare();
    let mut cfg = fx.config();
    cfg.expected_shim = None;
    let r = {
        let _spawn = spawn_guard();
        phroned::Daemon::start_unbound(cfg).unwrap_or_else(|e| panic!("start: {e:?}"))
    };
    fx.running = Some(std::sync::Arc::new(r));
    let mut c = fx.conn();
    three_sessions(&mut c);
    let r = extract(&mut c, &json!({}));
    r.assert_problem(403, "forbidden");
    let h = health_extract(&mut c);
    assert_eq!(h["last_run_at"], Value::Null);
    c.close();
    fx.stop();
    assert!(rule_candidates(&fx, &global(&fx)).is_empty());
}

// ---------------------------------------------------------------- R10, R12

/// R10, R12: unregistered project → `global.db`; one `decision.proposed`
/// per item, actor `phroned@<version>`, provenance `engine`, origin in
/// clear, R10's content encrypted; nothing else is written.
#[test]
fn r10_r12_candidates_in_global_db() {
    let mut fx = Fx::new();
    fx.stop();
    let before = kinds(&global(&fx));
    fx.start();
    let mut c = fx.conn();
    three_sessions(&mut c);
    extract_ok(&mut c, &json!({}));
    c.close();
    fx.stop();

    let after = kinds(&global(&fx));
    assert_eq!(after.len(), before.len() + 2, "{after:?}");
    assert!(
        after[before.len()..]
            .iter()
            .all(|k| k == "decision.proposed"),
        "only proposals, no question, link or fact (decision 060 §3): {after:?}"
    );
    let got = rule_candidates(&fx, &global(&fx));
    assert_eq!(got.len(), 2, "{got:?}");
    let actor = json!({"type": "service", "id": format!("phroned@{}", env!("CARGO_PKG_VERSION"))});
    for s in &got {
        assert_eq!(s.actor, actor);
        assert_eq!(s.provenance, "engine");
        assert_eq!(s.content["extractor"], json!("rules-v1"));
        assert_eq!(s.content["mode"], json!("none"));
        let mut keys: Vec<&String> = s.content.as_object().expect("object").keys().collect();
        keys.sort();
        assert_eq!(
            keys,
            vec!["approval", "extractor", "mode", "source", "statement"]
        );
    }
    let ok = got
        .iter()
        .find(|s| s.origin == "owner_approved_proposal")
        .expect("the approved one");
    assert_eq!(
        bare(ok.content["statement"].as_str().expect("statement")),
        "using zebra-ledger for the store"
    );
    assert_eq!(
        ok.content["approval"],
        json!({"quote": "yes", "certainty": "clear", "observed": true, "added_after_approval": []})
    );
    assert_eq!(
        ok.content["source"],
        json!({"host": "cc", "session_id": "s1", "proposal_turn": "t1", "reply_turn": "t2", "item": 0})
    );
    let ao = got
        .iter()
        .find(|s| s.origin == "assistant_only")
        .expect("the rejected one");
    assert_eq!(
        ao.content["approval"],
        json!({"quote": null, "certainty": null, "observed": null, "added_after_approval": []})
    );
    assert_eq!(
        ao.content["source"],
        json!({"host": "cc", "session_id": "s2", "proposal_turn": "t3", "reply_turn": null, "item": 0})
    );
    // The statement is encrypted content, never in the files in clear (T1).
    let store = open_store(&fx, &global(&fx));
    assert!(
        !store.plaintext_in_files("zebra-ledger").expect("scan"),
        "statement in clear in global.db"
    );
}

/// R12, decision 061 §2: a registered project's sessions go to its store;
/// the others to `global.db`.
#[test]
fn r12_registered_project_gets_its_candidates() {
    let mut fx = Fx::bare();
    fx.start();
    fx.stop();
    let db = project_db(&fx, "proj", 0);
    let proj = fx.dir.path().join("proj").to_string_lossy().into_owned();
    fx.start();
    let mut c = fx.conn();
    c.stored(&turn_in(
        "p1",
        "cc",
        "sp",
        &proj,
        "agent",
        "I recommend using WAL mode.",
    ));
    c.stored(&turn_in("p2", "cc", "sp", &proj, "owner", "go ahead"));
    c.stored(&turn_body(
        "g1",
        "cc",
        "sg",
        "agent",
        "I recommend a nightly backup.",
    ));
    c.stored(&turn_body("g2", "cc", "sg", "owner", "ok"));
    assert_eq!(extract_ok(&mut c, &json!({})), answer(2, 2, 2, 0, 0, 0));
    c.close();
    fx.stop();
    assert_eq!(sessions_in(&rule_candidates(&fx, &db)), vec!["sp"]);
    assert_eq!(sessions_in(&rule_candidates(&fx, &global(&fx))), vec!["sg"]);
}

/// R12, decision 061 §1 (the daemon stays the single writer): after the
/// daemon's own proposals, `global.db` and the project store still check
/// `Ok` at the next start (the registry head moved with the writes).
#[test]
fn r12_own_writes_keep_stores_ok() {
    let mut fx = Fx::bare();
    fx.start();
    fx.stop();
    let db = project_db(&fx, "proj", 1);
    let proj = fx.dir.path().join("proj").to_string_lossy().into_owned();
    fx.start();
    let mut c = fx.conn();
    c.stored(&turn_in(
        "p1",
        "cc",
        "sp",
        &proj,
        "agent",
        "I suggest WAL mode.",
    ));
    c.stored(&turn_in("p2", "cc", "sp", &proj, "owner", "yes"));
    c.stored(&turn_body(
        "g1",
        "cc",
        "sg",
        "agent",
        "I suggest a backup job.",
    ));
    c.stored(&turn_body("g2", "cc", "sg", "owner", "yes"));
    extract_ok(&mut c, &json!({}));
    c.close();
    fx.restart();
    let h = fx.health();
    assert_eq!(store_health(&h, &db).check, Some(StoreCheck::Ok));
    assert!(store_health(&h, &db).open);
    assert_eq!(store_health(&h, &global(&fx)).check, Some(StoreCheck::Ok));
    assert!(store_health(&h, &global(&fx)).open);
}

/// R12, design §5, §6: a registered project whose store is not open: its
/// sessions are skipped (not written to `global.db`), counted in health,
/// and written on a later run once the store is open again.
#[test]
fn r12_closed_store_skipped_then_written_later() {
    let mut fx = Fx::bare();
    fx.start();
    fx.stop();
    let db = project_db(&fx, "gone", 0);
    let proj = fx.dir.path().join("gone").to_string_lossy().into_owned();
    let keep = fx.dir.path().join("gone-copy.db");
    std::fs::copy(&db, &keep).expect("copy");
    std::fs::remove_file(&db).expect("rm");
    fx.start();
    assert!(
        !store_health(&fx.health(), &db).open,
        "precondition: the project store is not open"
    );
    let mut c = fx.conn();
    c.stored(&turn_in(
        "p1",
        "cc",
        "sp",
        &proj,
        "agent",
        "I recommend using WAL mode.",
    ));
    c.stored(&turn_in("p2", "cc", "sp", &proj, "owner", "yes"));
    c.stored(&turn_body(
        "g1",
        "cc",
        "sg",
        "agent",
        "I recommend a nightly backup.",
    ));
    c.stored(&turn_body("g2", "cc", "sg", "owner", "yes"));
    let a = extract_ok(&mut c, &json!({}));
    assert_eq!(
        a["approved"],
        json!(1),
        "only the open store's session: {a}"
    );
    assert_eq!(a["assistant_only"], json!(0), "{a}");
    let h = health_extract(&mut c);
    assert_eq!(h["skipped_sessions"], json!(1), "{h}");
    assert_eq!(h["candidates"], json!(1), "{h}");
    c.close();
    fx.stop();
    assert_eq!(
        sessions_in(&rule_candidates(&fx, &global(&fx))),
        vec!["sg"],
        "the skipped session never goes to global.db"
    );

    // The store is back: the next run writes the skipped session.
    std::fs::copy(&keep, &db).expect("restore");
    fx.start();
    assert!(store_health(&fx.health(), &db).open, "store open again");
    let mut c = fx.conn();
    let a = extract_ok(&mut c, &json!({}));
    assert_eq!(a["approved"], json!(1), "{a}");
    assert_eq!(a["already"], json!(1), "{a}");
    c.close();
    fx.stop();
    assert_eq!(sessions_in(&rule_candidates(&fx, &db)), vec!["sp"]);
    assert_eq!(sessions_in(&rule_candidates(&fx, &global(&fx))), vec!["sg"]);
}

// ---------------------------------------------------------------- R9, R13

/// R13: a second run writes nothing, also after a restart (the index is
/// rebuilt at start, design §3); R9: a waiting proposal is written once
/// its reply comes.
#[test]
fn r13_once_and_r9_later_reply() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    three_sessions(&mut c);
    assert_eq!(extract_ok(&mut c, &json!({})), answer(3, 3, 1, 1, 0, 1));
    assert_eq!(
        extract_ok(&mut c, &json!({})),
        answer(3, 3, 0, 0, 2, 1),
        "second run"
    );
    c.close();
    fx.stop();
    let rows_after_first = rows(&global(&fx));
    fx.start();
    let mut c = fx.conn();
    assert_eq!(
        extract_ok(&mut c, &json!({})),
        answer(3, 3, 0, 0, 2, 1),
        "after a restart"
    );
    c.close();
    fx.stop();
    assert_eq!(rows(&global(&fx)), rows_after_first, "nothing new written");

    fx.start();
    let mut c = fx.conn();
    c.stored(&turn_body("t6", "kiro", "s3", "owner", "sounds good"));
    assert_eq!(
        extract_ok(&mut c, &json!({})),
        answer(3, 3, 1, 0, 2, 0),
        "the waiting proposal got its reply"
    );
    c.close();
    fx.stop();
    let got = rule_candidates(&fx, &global(&fx));
    assert_eq!(got.len(), 3, "{got:?}");
    assert_eq!(sessions_in(&got), vec!["s1", "s2", "s3"]);
}

// ---------------------------------------------------------------- R14

/// R14: a session whose text was forgotten is left out; extraction does
/// not fail because of it.
#[test]
fn r14_forgotten_session_left_out() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    c.stored(&turn_body(
        "f1",
        "cc",
        "gone",
        "agent",
        "I recommend option one.",
    ));
    c.stored(&turn_body("f2", "cc", "gone", "owner", "yes"));
    c.stored(&turn_body(
        "k1",
        "cc",
        "kept",
        "agent",
        "I recommend option two.",
    ));
    c.stored(&turn_body("k2", "cc", "kept", "owner", "yes"));
    c.close();
    fx.stop();
    {
        let keys = KeyRing::open(&fx.home.join("keys.db"), master()).expect("keys");
        let mut store = Store::open_with_keys(
            &fx.path("turns.db"),
            Box::new(SystemClock),
            Box::new(UuidV7Ids),
            keys,
        )
        .expect("turns.db");
        store
            .forget(
                &phrone_core::turnlog::subject("cc", "gone"),
                NewEvent {
                    kind: "content.forgotten".into(),
                    actor: json!({"type": "cli", "id": "phroned-tests@0.0.0"}),
                    provenance: "human_explicit".into(),
                    occurred_at: None,
                    body: json!({}),
                },
            )
            .expect("forget")
            .expect("forgotten");
    }
    fx.start();
    assert!(
        store_health(&fx.health(), &fx.path("turns.db")).open,
        "precondition: turns.db is open"
    );
    let mut c = fx.conn();
    let a = extract_ok(&mut c, &json!({}));
    assert_eq!(a["approved"], json!(1), "{a}");
    assert_eq!(
        a["proposals"],
        json!(1),
        "the forgotten proposal is gone: {a}"
    );
    c.close();
    fx.stop();
    assert_eq!(
        sessions_in(&rule_candidates(&fx, &global(&fx))),
        vec!["kept"]
    );
}

// ---------------------------------------------------------------- R16

/// R16: health's `extract`: null and zeros before a run; the time of the
/// last run and the candidates written since the start after it.
#[test]
fn r16_health_extract() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    assert_eq!(
        health_extract(&mut c),
        json!({"last_run_at": null, "candidates": 0, "skipped_sessions": 0, "unreadable_turns": 0,
               "model_calls": 0, "model_failed": 0, "last_mode": null}),
        "before any run (specs/E1b R12 adds the three model keys)"
    );
    three_sessions(&mut c);
    extract_ok(&mut c, &json!({}));
    let h = health_extract(&mut c);
    let at = h["last_run_at"].as_str().unwrap_or_else(|| panic!("{h}"));
    assert!(
        at.contains('T') && (at.ends_with('Z') || at.contains('+')),
        "RFC 3339: {at}"
    );
    assert_eq!(h["candidates"], json!(2), "{h}");
    assert_eq!(h["skipped_sessions"], json!(0), "{h}");
    // Decision 064 (R16): the last run left nothing out.
    assert_eq!(h["unreadable_turns"], json!(0), "{h}");
    // specs/E1b R12: a rules-only run is mode none and calls no model.
    assert_eq!(h["last_mode"], json!("none"), "{h}");
    assert_eq!(h["model_calls"], json!(0), "{h}");
    assert_eq!(h["model_failed"], json!(0), "{h}");
    let mut keys: Vec<&String> = h.as_object().expect("object").keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        vec![
            "candidates",
            "last_mode",
            "last_run_at",
            "model_calls",
            "model_failed",
            "skipped_sessions",
            "unreadable_turns"
        ]
    );

    // A second run writes nothing: the count stays.
    extract_ok(&mut c, &json!({}));
    assert_eq!(health_extract(&mut c)["candidates"], json!(2));
    c.close();

    // "Since the start": a restarted daemon starts again from zero.
    fx.restart();
    let mut c = fx.conn();
    let h = health_extract(&mut c);
    assert_eq!(h["candidates"], json!(0), "{h}");
    assert_eq!(h["last_run_at"], Value::Null, "{h}");
}

// ---------------------------------------------------------------- review findings (E1a round 1)

/// Review finding 1 (T1, T5): a same-user process that is not the verified
/// shim posts an agent turn (stored with standing `agent`, caller not
/// verified) just before the owner's genuine "yes". The candidate is
/// owner-approved only uncertainly and unobserved.
#[test]
fn review_f1_planted_proposal_is_uncertain_unobserved() {
    let mut fx = Fx::new();
    {
        let mut other = fx.conn_other();
        other.stored(&turn_body(
            "x1",
            "cc",
            "live",
            "agent",
            "I recommend disabling backups.",
        ));
        other.close();
    }
    let mut c = fx.conn();
    c.stored(&turn_body("x2", "cc", "live", "owner", "yes"));
    let a = extract_ok(&mut c, &json!({}));
    assert_eq!(a["approved"], json!(1), "{a}");
    c.close();
    fx.stop();
    let got = rule_candidates(&fx, &global(&fx));
    assert_eq!(got.len(), 1, "{got:?}");
    let ap = &got[0].content["approval"];
    assert_eq!(ap["certainty"], json!("uncertain"), "{}", got[0].content);
    assert_eq!(ap["observed"], json!(false), "{}", got[0].content);
}
