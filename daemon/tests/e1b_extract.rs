//! specs/E1b R1, R3–R5, R8–R14 (and E1a R12 in local mode) through the
//! daemon's socket: `POST /v0/extract` with `mode: "local"`, against a fake
//! runtime on loopback (`e1b_fake`, R17).
//!
//! Written by the test author from the spec only (requirements, design,
//! decision 071), before the implementation. The daemon runs unbound over
//! socket pairs, as in `extract.rs` (E1a). Ended sessions (E1a R9) are
//! appended to `turns.db` directly with an old fixed clock while the daemon
//! is stopped, as the E1a scenario steps do; live sessions are posted
//! through the socket (recorded now, so not ended). The daemon always calls
//! the runtime on `127.0.0.1` at the request's `port` (R6, R1).
//!
//! Test seams the implementer must provide (feature `testing`, on in these
//! tests; never in a release build):
//! - `Running::set_model_limits(&self, call: Duration, last_start:
//!   Duration)`: replaces R8's 120 s per call and 12 min 30 s "no call
//!   starts after" for the runs that follow, so R8 is tested in
//!   milliseconds.
//! - `Running::stop_writer(&self)`: sends the writer its `Stop` job, as
//!   `Running::stop` does, without consuming the `Running` (a request is
//!   still being served on another thread, which holds a clone of it). R5.
//!   `Fx::stop` afterwards must still work.
//!
//! Read from the spec, and assumed here:
//! - `approved` and `assistant_only` count rule and model candidates
//!   together (R12); `already` counts rule items (E1a R13) and model items
//!   whose proposal turn already has a model candidate (R11).
//! - Every session here is one window (short turns), so `model_calls` is
//!   the number of ended sessions asked.

mod common;
mod e1b_fake;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use common::*;
use e1b_fake::{Fake, Reply, Seen, turn_no};
use phrone_core::keys::KeyRing;
use phrone_core::store::testing::FixedClock;
use phrone_core::store::{Store, SystemClock, UuidV7Ids};
use phrone_core::turnlog::{NewTurn, Role, Standing, TurnLog};
use serde_json::{Value, json};

const MODEL: &str = "test-model";
const OAP: &str = "owner_approved_proposal";
const AO: &str = "assistant_only";
/// Far more than 30 minutes before any run (E1a R9: the session ended).
const OLD: &str = "2026-01-01T10:00:00.000Z";

// ---------------------------------------------------------------- helpers

fn extract(c: &mut Conn, body: &Value) -> Resp {
    c.send(&request("POST", "/v0/extract", &[], Some(body)))
}

fn extract_ok(c: &mut Conn, body: &Value) -> Value {
    let r = extract(c, body);
    assert_eq!(r.status, 200, "extract refused: {}", r.text());
    r.json()
}

fn local(port: u16) -> Value {
    json!({"mode": "local", "model": MODEL, "port": port})
}

fn health_extract(c: &mut Conn) -> Value {
    let r = c.get("/v0/health");
    assert_eq!(r.status, 200, "{}", r.text());
    r.json()["extract"].clone()
}

fn global(fx: &Fx) -> PathBuf {
    fx.path("global.db")
}

/// One turn to append: `(turn_id, host, session_id, project, role, text)`.
type Old<'a> = (&'a str, &'a str, &'a str, &'a str, Role, &'a str);

/// Append `turns` to `turns.db` with the old clock (the daemon must be
/// stopped). Owner turns are `human_observed`; agent turns `agent`, sent
/// by the verified shim.
fn append_old(fx: &Fx, turns: &[Old]) {
    let keys = KeyRing::open(&fx.home.join("keys.db"), master()).expect("keys.db");
    let store = Store::open_with_keys(
        &fx.home.join("turns.db"),
        Box::new(FixedClock(OLD.into())),
        Box::new(UuidV7Ids),
        keys,
    )
    .expect("turns.db");
    let mut tl = TurnLog::open(store).unwrap_or_else(|e| panic!("TurnLog::open: {e:?}"));
    for (id, host, session, project, role, text) in turns {
        tl.append(NewTurn {
            turn_id: id.to_string(),
            host: host.to_string(),
            session_id: session.to_string(),
            project: project.to_string(),
            role: *role,
            text: text.to_string(),
            standing: match role {
                Role::Owner => Standing::HumanObserved,
                Role::Agent => Standing::Agent,
            },
            caller: json!({"verified": true, "test": "e1b"}),
        })
        .unwrap_or_else(|e| panic!("append {id}: {e:?}"));
    }
}

/// A started daemon whose `turns.db` holds `turns`, all ended.
fn fx_with_ended(turns: &[Old]) -> Fx {
    let mut fx = Fx::bare();
    fx.start();
    fx.stop();
    append_old(&fx, turns);
    fx.start();
    fx
}

const P1: &str = "/work/p1";

/// Session cc/s1, ended:
/// - a1: a proposal the rules do not see (no marker), approved by a2;
/// - a3: a rules proposal (E1a R3), approved by a4;
/// - a5: another proposal without a marker, never approved.
fn session_a() -> Vec<Old<'static>> {
    vec![
        (
            "a1",
            "cc",
            "s1",
            P1,
            Role::Agent,
            "We could use SQLite for the store, since it is simple and local.",
        ),
        ("a2", "cc", "s1", P1, Role::Owner, "yes"),
        (
            "a3",
            "cc",
            "s1",
            P1,
            Role::Agent,
            "I recommend caching the index in memory.",
        ),
        ("a4", "cc", "s1", P1, Role::Owner, "ok"),
        (
            "a5",
            "cc",
            "s1",
            P1,
            Role::Agent,
            "We might keep the logs on disk for a week.",
        ),
        ("a6", "cc", "s1", P1, Role::Owner, "Thanks for the summary"),
    ]
}

/// Session cc/s2, ended: one proposal without a marker, approved.
fn session_b() -> Vec<Old<'static>> {
    vec![
        (
            "b1",
            "cc",
            "s2",
            P1,
            Role::Agent,
            "We could run the backups every night at two.",
        ),
        ("b2", "cc", "s2", P1, Role::Owner, "go ahead"),
    ]
}

/// The model's answer for session A's prompt: one approved item, one left
/// to the rules, two dropped, one assistant-only. `{"decisions": []}` for
/// any other prompt.
fn answer_a(p: &str) -> String {
    if !p.contains("We could use SQLite") {
        return answer_b(p);
    }
    let n = |needle: &str| turn_no(p, needle);
    json!({"decisions": [
        {"statement": "Use SQLite for the store", "proposal_turn": n("We could use SQLite"),
         "proposal_quote": "use SQLite for the store",
         "approval_turn": n("yes"), "approval_quote": "yes"},
        {"statement": "Cache the index", "proposal_turn": n("I recommend caching"),
         "proposal_quote": "caching the index in memory",
         "approval_turn": n("ok"), "approval_quote": "ok"},
        {"statement": "", "proposal_turn": n("We could use SQLite"),
         "proposal_quote": "use SQLite for the store"},
        {"statement": "Deploy on Fridays", "proposal_turn": n("We could use SQLite"),
         "proposal_quote": "deploy on fridays always"},
        {"statement": "Keep logs a week", "proposal_turn": n("We might keep the logs"),
         "proposal_quote": "keep the logs on disk"},
    ]})
    .to_string()
}

/// Session B's answer: its one item approved; empty for other prompts.
fn answer_b(p: &str) -> String {
    if !p.contains("We could run the backups") {
        return json!({"decisions": []}).to_string();
    }
    let n = |needle: &str| turn_no(p, needle);
    json!({"decisions": [
        {"statement": "Nightly backups at two", "proposal_turn": n("We could run the backups"),
         "proposal_quote": "run the backups every night",
         "approval_turn": n("go ahead"), "approval_quote": "go ahead"},
    ]})
    .to_string()
}

fn fake_a() -> Fake {
    Fake::start(|s: &Seen| Reply::content(&answer_a(&s.prompt())))
}

/// A stored `decision.proposed`: clear fields and decrypted content.
#[derive(Debug)]
struct Stored {
    origin: String,
    actor: Value,
    provenance: String,
    content: Value,
}

/// Every `decision.proposed` whose `content.extractor` is `extractor` in
/// the store at `db` (daemon stopped first).
fn candidates(fx: &Fx, db: &Path, extractor: &str) -> Vec<Stored> {
    if !db.exists() {
        return Vec::new();
    }
    let keys = KeyRing::open(&fx.home.join("keys.db"), master()).expect("keys.db");
    let store = Store::open_with_keys(db, Box::new(SystemClock), Box::new(UuidV7Ids), keys)
        .unwrap_or_else(|e| panic!("open {}: {e:?}", db.display()));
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
        if content["extractor"] != json!(extractor) {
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

fn by_proposal<'a>(c: &'a [Stored], turn: &str) -> Vec<&'a Stored> {
    c.iter()
        .filter(|s| s.content["source"]["proposal_turn"] == json!(turn))
        .collect()
}

/// A local extraction on its own connection and thread.
fn spawn_extract(fx: &Fx, body: Value) -> JoinHandle<Resp> {
    let mut c = fx.conn();
    std::thread::spawn(move || {
        let r = extract(&mut c, &body);
        c.close();
        r
    })
}

fn keys_of(v: &Value) -> Vec<String> {
    let mut k: Vec<String> = v.as_object().expect("object").keys().cloned().collect();
    k.sort();
    k
}

// ---------------------------------------------------------------- R1

/// specs/E1b R1: a bad `mode`, `model` or `port`, or one given with the
/// wrong mode, is `400 invalid-field`; nothing is called or written.
#[test]
fn e1b_r1_bad_fields_are_400() {
    let mut fx = fx_with_ended(&session_a());
    let fake = fake_a();
    let p = fake.port;
    let mut c = fx.conn();
    let long = "a".repeat(201);
    for body in [
        json!({"mode": "local"}),
        json!({"mode": "local", "port": p}),
        json!({"mode": "none", "model": MODEL}),
        json!({"mode": "none", "port": p}),
        json!({"model": MODEL}),
        json!({"port": p}),
        json!({"model": MODEL, "port": p}),
        json!({"mode": "cloud", "model": MODEL, "port": p}),
        json!({"mode": "LOCAL", "model": MODEL, "port": p}),
        json!({"mode": "", "model": MODEL, "port": p}),
        json!({"mode": 1, "model": MODEL, "port": p}),
        json!({"mode": null}),
        json!({"mode": "local", "model": "", "port": p}),
        json!({"mode": "local", "model": long, "port": p}),
        json!({"mode": "local", "model": "a b", "port": p}),
        json!({"mode": "local", "model": "m;rm", "port": p}),
        json!({"mode": "local", "model": "modèle", "port": p}),
        json!({"mode": "local", "model": "a\nb", "port": p}),
        json!({"mode": "local", "model": 5, "port": p}),
        json!({"mode": "local", "model": null, "port": p}),
        json!({"mode": "local", "model": MODEL, "port": 0}),
        json!({"mode": "local", "model": MODEL, "port": 65536}),
        json!({"mode": "local", "model": MODEL, "port": -1}),
        json!({"mode": "local", "model": MODEL, "port": "11434"}),
        json!({"mode": "local", "model": MODEL, "port": 1.5}),
        json!({"mode": "local", "model": MODEL, "port": null}),
        json!({"mode": "local", "model": MODEL, "port": true}),
        json!({"mode": "local", "model": MODEL, "port": p, "extra": 1}),
    ] {
        let r = extract(&mut c, &body);
        assert_eq!(r.status, 400, "{body}: {}", r.text());
        r.assert_problem(400, "invalid-field");
    }
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fake.connections(), 0, "no model call");
    c.close();
    fx.stop();
    assert!(candidates(&fx, &global(&fx), "rules-v1").is_empty());
    assert!(candidates(&fx, &global(&fx), "local-v1").is_empty());
}

/// specs/E1b R1: valid local bodies are accepted: a model name of 200
/// characters from `[A-Za-z0-9._:/-]`, `port` 1–65535, with the E1a
/// filters.
#[test]
fn e1b_r1_valid_fields_accepted() {
    let fx = fx_with_ended(&session_a());
    let fake = Fake::start(|_| Reply::content("{\"decisions\": []}"));
    let mut c = fx.conn();
    let name200 = format!("{}._:/-Z9", "a".repeat(193));
    assert_eq!(name200.chars().count(), 200);
    for body in [
        json!({"mode": "local", "model": name200, "port": fake.port}),
        json!({"mode": "local", "model": "qwen2.5:7b-instruct/x_y-Z", "port": fake.port}),
        json!({"host": "cc", "mode": "local", "model": MODEL, "port": fake.port}),
        json!({"host": "cc", "session_id": "s1", "mode": "local", "model": MODEL, "port": fake.port}),
        json!({"mode": "none"}),
    ] {
        let r = extract(&mut c, &body);
        assert_eq!(r.status, 200, "{body}: {}", r.text());
    }
    let seen = fake.seen();
    assert!(!seen.is_empty());
    assert_eq!(seen[0].json()["model"].as_str().map(|s| s.len()), Some(200));
}

// ---------------------------------------------------------------- R1 / R2: mode none unchanged

/// specs/E1b R1 ("mode none behaves exactly as in E1a"): `{"mode":
/// "none"}` gives E1a's answer, with exactly E1a's keys.
#[test]
fn e1b_r1_mode_none_answer_unchanged() {
    let fx = Fx::new();
    let mut c = fx.conn();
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
    let a = extract_ok(&mut c, &json!({"mode": "none"}));
    assert_eq!(
        a,
        json!({"sessions": 3, "proposals": 3, "approved": 1, "assistant_only": 1, "already": 0, "waiting": 1})
    );
    let h = health_extract(&mut c);
    assert_eq!(h["last_mode"], json!("none"), "{h}");
    assert_eq!(h["model_calls"], json!(0), "{h}");
}

// ---------------------------------------------------------------- R9–R13 end to end

/// specs/E1b R9, R12, R13: a local run over an ended session: the rules'
/// candidate and the model's checked candidates are written to the
/// session's store; the answer has R12's fields; content as R13.
#[test]
fn e1b_r9_r12_r13_local_run_end_to_end() {
    let mut fx = fx_with_ended(&session_a());
    let fake = fake_a();
    let mut c = fx.conn();
    let a = extract_ok(&mut c, &local(fake.port));
    assert_eq!(
        keys_of(&a),
        vec![
            "already",
            "approved",
            "assistant_only",
            "left_to_rules",
            "model_candidates",
            "model_dropped",
            "model_failed",
            "not_reached",
            "proposals",
            "sessions",
            "waiting"
        ],
        "{a}"
    );
    assert_eq!(a["sessions"], json!(1), "{a}");
    assert_eq!(a["model_candidates"], json!(2), "{a}");
    assert_eq!(a["model_dropped"], json!(2), "{a}");
    assert_eq!(a["left_to_rules"], json!(1), "{a}");
    assert_eq!(a["model_failed"], json!(0), "{a}");
    assert_eq!(a["not_reached"], json!(0), "{a}");
    assert_eq!(a["approved"], json!(2), "rule a3 and model a1: {a}");
    assert_eq!(a["assistant_only"], json!(1), "model a5: {a}");
    assert_eq!(a["already"], json!(0), "{a}");
    assert_eq!(fake.seen().len(), 1, "one call for one window");
    assert_eq!(fake.seen()[0].json()["model"], json!(MODEL));

    let h = health_extract(&mut c);
    assert_eq!(h["model_calls"], json!(1), "{h}");
    assert_eq!(h["model_failed"], json!(0), "{h}");
    assert_eq!(h["last_mode"], json!("local"), "{h}");
    assert_eq!(h["candidates"], json!(3), "rule and model candidates: {h}");
    c.close();
    fx.stop();

    let rules = candidates(&fx, &global(&fx), "rules-v1");
    assert_eq!(rules.len(), 1, "{rules:?}");
    assert_eq!(rules[0].content["source"]["proposal_turn"], json!("a3"));
    let model = candidates(&fx, &global(&fx), "local-v1");
    assert_eq!(model.len(), 2, "{model:?}");
    assert!(by_proposal(&model, "a3").is_empty(), "left to the rules");

    let ap = by_proposal(&model, "a1");
    assert_eq!(ap.len(), 1, "{model:?}");
    let s = ap[0];
    assert_eq!(s.origin, OAP);
    assert_eq!(s.provenance, "engine");
    assert_eq!(
        s.actor,
        json!({"type": "service", "id": format!("phroned@{}", env!("CARGO_PKG_VERSION"))})
    );
    assert_eq!(
        s.content,
        json!({
            "statement": "Use SQLite for the store",
            "approval": {"quote": "yes", "certainty": "clear", "observed": true, "added_after_approval": []},
            "source": {"proposal_turn": "a1", "reply_turn": "a2", "item": 0, "host": "cc", "session_id": "s1"},
            "extractor": "local-v1",
            "mode": "local",
            "model": MODEL,
        })
    );

    let ao = by_proposal(&model, "a5");
    assert_eq!(ao.len(), 1, "{model:?}");
    let s = ao[0];
    assert_eq!(s.origin, AO);
    assert_eq!(
        s.content["approval"],
        json!({"quote": null, "certainty": null, "observed": null, "added_after_approval": []})
    );
    assert_eq!(s.content["source"]["reply_turn"], Value::Null);
    assert_eq!(s.content["source"]["host"], json!("cc"));
    assert_eq!(s.content["source"]["session_id"], json!("s1"));
    assert_eq!(s.content["model"], json!(MODEL));
}

/// specs/E1b R11: a second local run writes nothing, whatever the model
/// answers (the same answer, then a new item on an already proposed turn).
#[test]
fn e1b_r11_second_run_writes_nothing() {
    let mut fx = fx_with_ended(&session_a());
    let calls = Arc::new(AtomicUsize::new(0));
    let k = Arc::clone(&calls);
    let fake = Fake::start(move |s: &Seen| {
        let p = s.prompt();
        if k.fetch_add(1, Ordering::SeqCst) < 2 {
            return Reply::content(&answer_a(&p));
        }
        let n = |needle: &str| turn_no(&p, needle);
        Reply::content(
            &json!({"decisions": [
                {"statement": "Use SQLite with WAL mode", "proposal_turn": n("We could use SQLite"),
                 "proposal_quote": "use SQLite for the store",
                 "approval_turn": n("yes"), "approval_quote": "yes"},
            ]})
            .to_string(),
        )
    });
    let mut c = fx.conn();
    let first = extract_ok(&mut c, &local(fake.port));
    assert_eq!(first["model_candidates"], json!(2), "{first}");
    let second = extract_ok(&mut c, &local(fake.port));
    assert_eq!(second["model_candidates"], json!(0), "{second}");
    assert_eq!(second["approved"], json!(0), "{second}");
    assert_eq!(second["assistant_only"], json!(0), "{second}");
    assert_eq!(
        second["already"],
        json!(3),
        "rule a3, model a1 and a5: {second}"
    );
    let third = extract_ok(&mut c, &local(fake.port));
    assert_eq!(third["model_candidates"], json!(0), "{third}");
    assert_eq!(third["approved"], json!(0), "{third}");
    assert_eq!(fake.seen().len(), 3, "the model is asked each run");
    c.close();
    fx.stop();
    assert_eq!(candidates(&fx, &global(&fx), "local-v1").len(), 2);
    assert_eq!(candidates(&fx, &global(&fx), "rules-v1").len(), 1);
}

/// specs/E1b R11: the once rule holds across a restart (the index is read
/// from the store).
#[test]
fn e1b_r11_once_after_restart() {
    let mut fx = fx_with_ended(&session_a());
    let fake = fake_a();
    let mut c = fx.conn();
    extract_ok(&mut c, &local(fake.port));
    c.close();
    fx.restart();
    let mut c = fx.conn();
    let a = extract_ok(&mut c, &local(fake.port));
    assert_eq!(a["model_candidates"], json!(0), "{a}");
    c.close();
    fx.stop();
    assert_eq!(candidates(&fx, &global(&fx), "local-v1").len(), 2);
}

// ---------------------------------------------------------------- R10

/// specs/E1b R10: only ended sessions are asked; a live session gives its
/// rule counts (waiting) and no model call.
#[test]
fn e1b_r10_only_ended_sessions_are_asked() {
    let fx = fx_with_ended(&session_a());
    let fake = fake_a();
    let mut c = fx.conn();
    c.stored(&turn_body(
        "l1",
        "kiro",
        "live",
        "agent",
        "I propose sharding by tenant.",
    ));
    c.stored(&turn_body(
        "l2",
        "kiro",
        "live",
        "agent",
        "We could also shard the archive by year, it is cheap.",
    ));
    let a = extract_ok(&mut c, &local(fake.port));
    assert_eq!(a["sessions"], json!(2), "{a}");
    assert_eq!(a["waiting"], json!(1), "the live proposal waits: {a}");
    let seen = fake.seen();
    assert_eq!(seen.len(), 1, "one call, for the ended session");
    let p = seen[0].prompt();
    assert!(
        p.contains("We could use SQLite"),
        "the ended session's prompt"
    );
    assert!(
        !p.contains("shard the archive"),
        "the live session is not sent"
    );
    assert_eq!(health_extract(&mut c)["model_calls"], json!(1));
}

/// specs/E1b R10: with only a live session, a local run calls no model.
#[test]
fn e1b_r10_live_session_alone_no_call() {
    let fx = Fx::new();
    let fake = fake_a();
    let mut c = fx.conn();
    c.stored(&turn_body(
        "l1",
        "cc",
        "live",
        "agent",
        "We could use SQLite for the store, since it is simple and local.",
    ));
    c.stored(&turn_body("l2", "cc", "live", "owner", "yes"));
    let a = extract_ok(&mut c, &local(fake.port));
    assert_eq!(a["model_candidates"], json!(0), "{a}");
    assert_eq!(a["not_reached"], json!(0), "{a}");
    assert_eq!(a["model_failed"], json!(0), "{a}");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fake.connections(), 0);
}

// ---------------------------------------------------------------- R3, R4

/// specs/E1b R3: while a local run is going, another local request gets
/// `409 busy` at once; the first run then finishes normally.
#[test]
fn e1b_r3_second_local_run_is_409_busy() {
    let fx = fx_with_ended(&session_a());
    let fake = Fake::start(|s: &Seen| Reply::content(&answer_a(&s.prompt())).held());
    let first = spawn_extract(&fx, local(fake.port));
    assert!(
        fake.wait_requests(1, Duration::from_secs(10)),
        "the first run reached the model"
    );
    let mut c = fx.conn();
    let start = Instant::now();
    let r = extract(&mut c, &local(fake.port));
    r.assert_problem(409, "busy");
    assert!(start.elapsed() < Duration::from_secs(2), "at once");
    fake.release();
    let r = first.join().expect("first run thread");
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.json()["model_candidates"], json!(2));
    // Busy is cleared at the end of the run.
    let a = extract_ok(&mut c, &local(fake.port));
    assert_eq!(a["model_candidates"], json!(0), "{a}");
}

/// specs/E1b R4, R3, decisions 061 §1, 070: while a local run waits on the
/// model, turns are stored, and health, decisions and mode-none extraction
/// are served as usual.
#[test]
fn e1b_r4_writer_serves_while_model_call_is_held() {
    let fx = fx_with_ended(&session_a());
    let fake = Fake::start(|s: &Seen| Reply::content(&answer_a(&s.prompt())).held());
    let first = spawn_extract(&fx, local(fake.port));
    assert!(fake.wait_requests(1, Duration::from_secs(10)));
    let mut c = fx.conn();
    let start = Instant::now();
    c.stored(&turn_body(
        "live1",
        "cc",
        "live",
        "owner",
        "a turn while the model thinks",
    ));
    let r = c.get("/v0/health");
    assert_eq!(r.status, 200, "{}", r.text());
    let r = c.get("/v0/decisions");
    assert_eq!(r.status, 200, "{}", r.text());
    let a = extract_ok(&mut c, &json!({"mode": "none"}));
    assert!(a.get("model_candidates").is_none(), "mode none answer: {a}");
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "served without waiting for the model: {:?}",
        start.elapsed()
    );
    assert!(
        !first.is_finished(),
        "the local run is still waiting on the model"
    );
    fake.release();
    let r = first.join().expect("first run thread");
    assert_eq!(r.status, 200, "{}", r.text());
}

// ---------------------------------------------------------------- R5

/// specs/E1b R5: the daemon stops during a model call: the waiting request
/// gets `503 unavailable`, and no model candidate is written after.
#[test]
fn e1b_r5_stop_during_model_call_is_503_and_writes_nothing() {
    let mut fx = fx_with_ended(&session_a());
    let fake = Fake::start(|s: &Seen| Reply::content(&answer_a(&s.prompt())).held());
    let first = spawn_extract(&fx, local(fake.port));
    assert!(fake.wait_requests(1, Duration::from_secs(10)));
    fx.running().stop_writer();
    fake.release();
    let r = first.join().expect("run thread");
    r.assert_problem(503, "unavailable");
    fx.stop();
    assert!(
        candidates(&fx, &global(&fx), "local-v1").is_empty(),
        "nothing written after the stop"
    );
}

/// specs/E1b R5 (review 2026-12-23, M1): with two ended sessions, a stop
/// during the first call ends the model thread at its next step: the
/// second session is never asked, even when the first answer has no
/// candidate (nothing for the writer to refuse).
#[test]
fn e1b_r5_stop_ends_the_run_before_the_next_session() {
    let mut turns = session_a();
    turns.extend(session_b());
    let mut fx = fx_with_ended(&turns);
    let calls = Arc::new(AtomicUsize::new(0));
    let k = Arc::clone(&calls);
    let fake = Fake::start(move |_s: &Seen| {
        let r = Reply::content(r#"{"decisions": []}"#);
        if k.fetch_add(1, Ordering::SeqCst) == 0 {
            r.held()
        } else {
            r
        }
    });
    let first = spawn_extract(&fx, local(fake.port));
    assert!(fake.wait_requests(1, Duration::from_secs(10)));
    fx.running().stop_writer();
    fake.release();
    let r = first.join().expect("run thread");
    r.assert_problem(503, "unavailable");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        fake.seen().len(),
        1,
        "no call after the stop: the second session is not asked"
    );
    fx.stop();
    assert!(candidates(&fx, &global(&fx), "local-v1").is_empty());
}

// ---------------------------------------------------------------- R8

/// specs/E1b R8, R12: a call that fails (status 500) is counted in
/// `model_failed`; the session gets no model candidate and is tried again
/// on a later run.
#[test]
fn e1b_r8_failed_call_counted_and_retried() {
    let mut fx = fx_with_ended(&session_a());
    let calls = Arc::new(AtomicUsize::new(0));
    let k = Arc::clone(&calls);
    let fake = Fake::start(move |s: &Seen| {
        if k.fetch_add(1, Ordering::SeqCst) == 0 {
            Reply::raw(500, b"{\"error\": \"model not loaded\"}".to_vec())
        } else {
            Reply::content(&answer_a(&s.prompt()))
        }
    });
    let mut c = fx.conn();
    let a = extract_ok(&mut c, &local(fake.port));
    assert_eq!(a["model_failed"], json!(1), "{a}");
    assert_eq!(a["model_candidates"], json!(0), "{a}");
    assert_eq!(a["approved"], json!(1), "the rules still ran: {a}");
    let h = health_extract(&mut c);
    assert_eq!(h["model_failed"], json!(1), "{h}");
    assert_eq!(h["model_calls"], json!(1), "{h}");
    let a = extract_ok(&mut c, &local(fake.port));
    assert_eq!(a["model_failed"], json!(0), "{a}");
    assert_eq!(a["model_candidates"], json!(2), "tried again: {a}");
    c.close();
    fx.stop();
    assert_eq!(candidates(&fx, &global(&fx), "local-v1").len(), 2);
}

/// specs/E1b R8: a call past its limit ends by the limit (seam
/// `set_model_limits`), is counted in `model_failed`, and writes nothing
/// for the session; a later run tries again.
#[test]
fn e1b_r8_call_past_its_limit_is_failed() {
    let mut fx = fx_with_ended(&session_a());
    let calls = Arc::new(AtomicUsize::new(0));
    let k = Arc::clone(&calls);
    let fake = Fake::start(move |s: &Seen| {
        let r = Reply::content(&answer_a(&s.prompt()));
        if k.fetch_add(1, Ordering::SeqCst) == 0 {
            r.delay(Duration::from_secs(4))
        } else {
            r
        }
    });
    fx.running()
        .set_model_limits(Duration::from_millis(300), Duration::from_secs(750));
    let mut c = fx.conn();
    let start = Instant::now();
    let a = extract_ok(&mut c, &local(fake.port));
    let took = start.elapsed();
    assert!(
        took < Duration::from_millis(2500),
        "took {took:?} for a 300 ms limit"
    );
    assert_eq!(a["model_failed"], json!(1), "{a}");
    assert_eq!(a["model_candidates"], json!(0), "{a}");
    fx.running()
        .set_model_limits(Duration::from_secs(10), Duration::from_secs(750));
    let a = extract_ok(&mut c, &local(fake.port));
    assert_eq!(a["model_candidates"], json!(2), "tried again: {a}");
    c.close();
    fx.stop();
    assert_eq!(candidates(&fx, &global(&fx), "local-v1").len(), 2);
}

/// specs/E1b R8, R12: no call starts after the run's last start time
/// (seam `set_model_limits`): the session not reached is counted in
/// `not_reached` and gets no model call.
#[test]
fn e1b_r8_sessions_not_reached_are_counted() {
    let mut turns = session_a();
    turns.extend(session_b());
    let fx = fx_with_ended(&turns);
    let fake = Fake::start(|s: &Seen| {
        Reply::content(&answer_a(&s.prompt())).delay(Duration::from_millis(1000))
    });
    fx.running()
        .set_model_limits(Duration::from_secs(10), Duration::from_millis(300));
    let mut c = fx.conn();
    let a = extract_ok(&mut c, &local(fake.port));
    assert_eq!(a["sessions"], json!(2), "{a}");
    assert_eq!(a["not_reached"], json!(1), "{a}");
    assert_eq!(fake.seen().len(), 1, "the second call never starts");
    assert_eq!(health_extract(&mut c)["model_calls"], json!(1));
}

// ---------------------------------------------------------------- R14

/// specs/E1b R14, R12: an answer that is not the JSON object is
/// `model_failed` for the session; nothing is written from it.
#[test]
fn e1b_r14_unparsable_answer_is_model_failed() {
    let mut fx = fx_with_ended(&session_a());
    let fake = Fake::start(|_| Reply::content("I am sorry, I cannot help with that."));
    let mut c = fx.conn();
    let a = extract_ok(&mut c, &local(fake.port));
    assert_eq!(a["model_failed"], json!(1), "{a}");
    assert_eq!(a["model_candidates"], json!(0), "{a}");
    c.close();
    fx.stop();
    assert!(candidates(&fx, &global(&fx), "local-v1").is_empty());
}

// ---------------------------------------------------------------- E1a R12 in local mode

/// specs/E1b R11 ("E1a R12's store choice and its skip of a closed store
/// hold"): a session whose project store is not open is skipped: no model
/// call, nothing in `global.db`, counted in health.
#[test]
fn e1b_closed_store_skipped_without_a_model_call() {
    let mut fx = Fx::bare();
    fx.start();
    fx.stop();
    let db = project_db(&fx, "gone", 0);
    let proj = fx.dir.path().join("gone").to_string_lossy().into_owned();
    std::fs::remove_file(&db).expect("rm");
    let turns: Vec<Old> = session_b()
        .into_iter()
        .map(|(id, h, s, _, r, t)| (id, h, s, proj.as_str(), r, t))
        .collect();
    append_old(&fx, &turns);
    fx.start();
    let fake = Fake::start(|s: &Seen| Reply::content(&answer_b(&s.prompt())));
    let mut c = fx.conn();
    let a = extract_ok(&mut c, &local(fake.port));
    assert_eq!(a["model_candidates"], json!(0), "{a}");
    let h = health_extract(&mut c);
    assert_eq!(h["skipped_sessions"], json!(1), "{h}");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fake.connections(), 0, "no model call for a skipped session");
    c.close();
    fx.stop();
    assert!(candidates(&fx, &global(&fx), "local-v1").is_empty());
}

/// specs/E1b R11 with E1a R12: a registered project's ended session gets
/// its model candidates in the project store, not in `global.db`.
#[test]
fn e1b_registered_project_gets_model_candidates() {
    let mut fx = Fx::bare();
    fx.start();
    fx.stop();
    let db = project_db(&fx, "proj", 0);
    let proj = fx.dir.path().join("proj").to_string_lossy().into_owned();
    let turns: Vec<Old> = session_b()
        .into_iter()
        .map(|(id, h, s, _, r, t)| (id, h, s, proj.as_str(), r, t))
        .collect();
    append_old(&fx, &turns);
    fx.start();
    let fake = Fake::start(|s: &Seen| Reply::content(&answer_b(&s.prompt())));
    let mut c = fx.conn();
    let a = extract_ok(&mut c, &local(fake.port));
    assert_eq!(a["model_candidates"], json!(1), "{a}");
    c.close();
    fx.stop();
    let got = candidates(&fx, &db, "local-v1");
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].origin, OAP);
    assert!(candidates(&fx, &global(&fx), "local-v1").is_empty());
}
