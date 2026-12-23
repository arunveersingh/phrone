//! specs/V1b R1–R4 (decision 070): the decisions read runs on the writer
//! thread in slices; jobs waiting in the queue are served between slices;
//! the read is pinned at its start; its answer does not depend on the
//! slice size.
//!
//! Written by the test author from the spec only (tests first). The writer
//! runs in process (`Writer::open` + `run`, as rereview.rs), with every job
//! queued on the channel before `run`, so the order the writer sees them in
//! is fixed, not timed. Nothing here asserts on time (decision 072).
//!
//! Test seams used (design, feature `testing`): `Writer::set_decisions_slice`
//! and `Writer::trace`, whose entries are `"slice"` after each slice,
//! `"decisions"` when a read answers, and `"turn"`, `"health"`, `"extract"`
//! when such a job is served.
//!
//! Read from the design, and assumed here:
//! - In a run, `"decisions"` comes after the `"slice"` entry of the read's
//!   last slice (design `run()`: "if slice(current) is done: reply").
//! - With one open store of `n` events and a slice of 1, a read takes
//!   exactly `n` slices: a store is left when "`next == pin`" (design
//!   `slice`), so no empty slice follows the last event.
//! - Examined events are every stored event of the open stores the read
//!   looks at, candidates or not (requirements, Terms); with the default
//!   query that is every event of every open store. `turns.db` is not one
//!   of them.
//!
//! Not tested: open-or-not fixed at the start (R3), as the design says (no
//! job opens a store after `Writer::open`). R7 (measurement) is by hand.

mod common;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use common::*;
use phrone_core::keys::{KeyRing, MasterKey};
use phrone_core::ledger::{Ledger, Write as LWrite};
use phrone_core::registry::Registry;
use phrone_core::store::testing::FixedClock;
use phrone_core::store::{Store, UuidV7Ids};
use phrone_core::turnlog::{NewTurn, Role, Standing};
use phroned::decisions::parse_query;
use phroned::writer::{
    BETWEEN_SLICES, DECISIONS_SLICE, DecisionsReply, ExtractFilter, ExtractReply, Job,
    SharedMaster, TurnJob, TurnReply, Writer, WriterHealth,
};
use serde_json::{Value, json};

// ---------------------------------------------------------------- helpers

const OAP: &str = "owner_approved_proposal";
const AO: &str = "assistant_only";

fn day(hm: &str) -> String {
    format!("2026-12-10T{hm}:00.000Z")
}

fn phroned_actor() -> Value {
    json!({"type": "service", "id": format!("phroned@{}", env!("CARGO_PKG_VERSION"))})
}

/// specs/E1a R10 content of an approved candidate.
fn approved(statement: &str, host: &str, session: &str, turn: &str) -> Value {
    json!({
        "statement": statement,
        "approval": {"quote": "yes", "certainty": "clear", "observed": true,
                     "added_after_approval": []},
        "source": {"host": host, "session_id": session, "proposal_turn": turn,
                   "reply_turn": format!("{turn}-r"), "item": 0},
        "extractor": "rules-v1",
        "mode": "none",
    })
}

/// specs/E1a R10 content of an assistant-only candidate.
fn assistant(statement: &str, host: &str, session: &str, turn: &str) -> Value {
    json!({
        "statement": statement,
        "approval": {"quote": null, "certainty": null, "observed": null,
                     "added_after_approval": []},
        "source": {"host": host, "session_id": session, "proposal_turn": turn,
                   "reply_turn": null, "item": 0},
        "extractor": "rules-v1",
        "mode": "none",
    })
}

fn global(fx: &Fx) -> PathBuf {
    fx.path("global.db")
}

fn open_ledger(fx: &Fx, db: &Path, at: &str) -> Ledger {
    let keys = KeyRing::open(&fx.home.join("keys.db"), master()).expect("keys.db");
    let store = Store::open_with_keys(
        db,
        Box::new(FixedClock(at.to_string())),
        Box::new(UuidV7Ids),
        keys,
    )
    .unwrap_or_else(|e| panic!("open {}: {e:?}", db.display()));
    Ledger::open(store).unwrap_or_else(|e| panic!("ledger: {e:?}"))
}

/// Move the registry head of `db` over what the test wrote behind the
/// stopped daemon (when `db` is registered), so it checks `Ok` at open.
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

/// Write `(origin, recorded_at, content)` candidates into `db` (daemon
/// stopped); their decision ids, in order.
fn seed(fx: &Fx, db: &Path, items: &[(&str, String, Value)]) -> Vec<String> {
    let mut ids = Vec::new();
    for (origin, at, content) in items {
        let mut l = open_ledger(fx, db, at);
        let w = l
            .write(
                LWrite::DecisionProposed {
                    content: content.clone(),
                    origin: origin.to_string(),
                },
                phroned_actor(),
                "engine",
            )
            .unwrap_or_else(|e| panic!("propose: {e:?}"));
        ids.push(w.object_id);
    }
    rebaseline(fx, db);
    ids
}

/// `n` approved candidates in `db`, all at 10:00, one ledger (fast).
fn seed_many(fx: &Fx, db: &Path, n: usize) {
    let mut l = open_ledger(fx, db, &day("10:00"));
    for i in 0..n {
        l.write(
            LWrite::DecisionProposed {
                content: approved(&format!("bulk {i:05}"), "cc", "sb", &format!("b{i}")),
                origin: OAP.into(),
            },
            phroned_actor(),
            "engine",
        )
        .unwrap_or_else(|e| panic!("propose: {e:?}"));
    }
    drop(l);
    rebaseline(fx, db);
}

fn owner_write(fx: &Fx, db: &Path, w: LWrite) {
    let mut l = open_ledger(fx, db, &day("23:00"));
    l.write(
        w,
        json!({"type": "cli", "id": "phroned-tests@0.0.0"}),
        "human_explicit",
    )
    .unwrap_or_else(|e| panic!("owner write: {e:?}"));
    drop(l);
    rebaseline(fx, db);
}

/// The owner forgets decision `id`: its content key is destroyed.
fn forget(fx: &Fx, db: &Path, id: &str) {
    owner_write(fx, db, LWrite::DecisionForgotten { id: id.into() });
}

/// The owner confirms decision `id` (its state changes).
fn confirm(fx: &Fx, db: &Path, id: &str) {
    owner_write(fx, db, LWrite::DecisionConfirmed { id: id.into() });
}

/// The content key of decision `id` can no longer be unwrapped.
fn damage_key(fx: &Fx, id: &str) {
    let raw = rusqlite::Connection::open(fx.path("keys.db")).expect("keys.db");
    let n = raw
        .execute(
            "UPDATE keys SET wrapped = randomblob(60) WHERE subject = ?1",
            [id],
        )
        .expect("damage the key");
    assert_eq!(n, 1, "precondition: one key row for {id}");
}

/// Stored events in a store file (the read's examined events).
fn events(db: &Path) -> usize {
    rows(db).len()
}

/// Percent-encode every byte that is not unreserved (RFC 3986).
fn pct(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// The writer on its own over `fx.home` (daemon stopped), with a trace;
/// `slice` set when given.
fn writer(fx: &Fx, slice: Option<usize>) -> (Writer, Arc<Mutex<Vec<String>>>) {
    let m: Box<dyn MasterKey> = master();
    let shared = SharedMaster(Arc::new(Mutex::new(m)));
    let mut w = Writer::open(&fx.home, shared, CAP);
    if let Some(n) = slice {
        w.set_decisions_slice(n);
    }
    let trace = w.trace();
    (w, trace)
}

fn traced(t: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    t.lock().expect("trace lock").clone()
}

/// Queue a decisions read of `query` (`""` = all defaults).
fn read(tx: &Sender<Job>, query: &str) -> Receiver<DecisionsReply> {
    let target = if query.is_empty() {
        "/v0/decisions".to_string()
    } else {
        format!("/v0/decisions?{query}")
    };
    let q = parse_query(&target).unwrap_or_else(|e| panic!("{target}: {e}"));
    let (rtx, rrx) = mpsc::channel();
    tx.send(Job::Decisions {
        query: q,
        reply: rtx,
    })
    .expect("send");
    rrx
}

/// The `200` body a read answered.
fn answer(rx: &Receiver<DecisionsReply>) -> Value {
    match rx.try_recv() {
        Ok(DecisionsReply::Done(v)) => v,
        Ok(DecisionsReply::Failed(e)) => panic!("the read failed: {e}"),
        Err(e) => panic!("the read gave no answer: {e:?}"),
    }
}

/// The read got no answer: its reply channel is closed (R2: `Stop`).
fn no_answer(rx: &Receiver<DecisionsReply>, what: &str) {
    match rx.try_recv() {
        Err(mpsc::TryRecvError::Disconnected) => {}
        Ok(DecisionsReply::Done(v)) => panic!("{what}: answered {v}"),
        Ok(DecisionsReply::Failed(e)) => panic!("{what}: answered Failed({e})"),
        Err(mpsc::TryRecvError::Empty) => panic!("{what}: reply channel still open"),
    }
}

fn new_turn(id: &str) -> NewTurn {
    NewTurn {
        turn_id: id.to_string(),
        host: "cc".into(),
        session_id: "s-v1b".into(),
        project: "/work/p1".into(),
        role: Role::Owner,
        text: format!("{id} text"),
        // The writer decides the standing; this value is replaced.
        standing: Standing::HumanObserved,
        caller: json!({"uid": 0, "pid": 0, "exe": null, "exe_sha256": null, "verified": false, "conn_id": 0, "conn_seq": 0}),
    }
}

fn turn(tx: &Sender<Job>, id: &str) -> Receiver<TurnReply> {
    let (rtx, rrx) = mpsc::channel();
    tx.send(Job::Turn(
        TurnJob {
            turn: new_turn(id),
            occurred_at: None,
            verified: true,
        },
        rtx,
    ))
    .expect("send");
    rrx
}

fn stored(rx: &Receiver<TurnReply>, id: &str) {
    match rx.try_recv() {
        Ok(TurnReply::Stored { .. }) => {}
        Ok(TurnReply::Duplicate { .. }) => panic!("{id}: duplicate"),
        Ok(TurnReply::Closed(e)) => panic!("{id}: closed: {e}"),
        Ok(TurnReply::Failed(e)) => panic!("{id}: failed: {e}"),
        Err(e) => panic!("{id}: no reply: {e:?}"),
    }
}

fn health(tx: &Sender<Job>) -> Receiver<WriterHealth> {
    let (rtx, rrx) = mpsc::channel();
    tx.send(Job::Health(rtx)).expect("send");
    rrx
}

fn extract(tx: &Sender<Job>) -> Receiver<ExtractReply> {
    let (rtx, rrx) = mpsc::channel();
    tx.send(Job::Extract {
        filter: ExtractFilter {
            host: None,
            session_id: None,
        },
        reply: rtx,
    })
    .expect("send");
    rrx
}

/// Turn ids stored in `turns.db` (writer not running).
fn stored_turn_ids(home: &Path) -> Vec<String> {
    open_turnlog(home)
        .turns()
        .unwrap_or_else(|e| panic!("turns: {e:?}"))
        .into_iter()
        .map(|t| t.turn_id)
        .collect()
}

fn list(a: &Value) -> &Vec<Value> {
    a["decisions"]
        .as_array()
        .unwrap_or_else(|| panic!("no decisions array in {a}"))
}

fn statements_of(a: &Value) -> Vec<String> {
    list(a)
        .iter()
        .map(|d| d["statement"].as_str().unwrap_or("").to_string())
        .collect()
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn n_of(entry: &str, n: usize) -> Vec<String> {
    vec![entry.to_string(); n]
}

/// A home whose only open decision store, `global.db`, holds `n` approved
/// candidates at 10:00 (statements "c0", "c1", ...); daemon stopped.
/// Returns the store's event count (the read's examined events).
fn home_with_global(n: usize) -> (Fx, usize) {
    let mut fx = Fx::new();
    fx.stop();
    let items: Vec<(&str, String, Value)> = (0..n)
        .map(|i| {
            (
                OAP,
                day("10:00"),
                approved(&format!("c{i}"), "cc", "s1", &format!("t{i}")),
            )
        })
        .collect();
    seed(&fx, &global(&fx), &items);
    let e = events(&global(&fx));
    assert!(e >= n, "precondition: {e} events for {n} candidates");
    (fx, e)
}

// ---------------------------------------------------------------- R1

/// R1, decision 070: the slice size is 500; R2: at most 32 jobs between
/// two slices.
#[test]
fn v1b_r1_constants() {
    assert_eq!(DECISIONS_SLICE, 500);
    assert_eq!(BETWEEN_SLICES, 32);
}

/// R1: 1,001 examined events with the default slice: 500, 500, 1 → three
/// slices, then the answer.
#[test]
fn v1b_r1_default_slice_is_500() {
    let mut fx = Fx::new();
    fx.stop();
    let db = global(&fx);
    let before = events(&db);
    assert!(before <= 1001, "precondition: {before} events already");
    seed_many(&fx, &db, 1001 - before);
    assert_eq!(events(&db), 1001, "precondition: 1,001 examined events");

    let (w, t) = writer(&fx, None);
    let (tx, rx) = mpsc::channel();
    let a = read(&tx, "origin=all&limit=1000");
    drop(tx);
    w.run(rx);

    assert_eq!(traced(&t), s(&["slice", "slice", "slice", "decisions"]));
    answer(&a);
}

/// R1: the default slice is 500, not more: 500 examined events take one
/// slice, 501 take two.
#[test]
fn v1b_r1_default_slice_bound_500_501() {
    let mut fx = Fx::new();
    fx.stop();
    let db = global(&fx);
    let before = events(&db);
    assert!(before <= 500, "precondition: {before} events already");
    seed_many(&fx, &db, 500 - before);
    assert_eq!(events(&db), 500, "precondition");

    let (w, t) = writer(&fx, None);
    let (tx, rx) = mpsc::channel();
    let a = read(&tx, "");
    drop(tx);
    w.run(rx);
    assert_eq!(traced(&t), s(&["slice", "decisions"]), "500 events");
    answer(&a);

    seed_many(&fx, &db, 1);
    assert_eq!(events(&db), 501, "precondition");
    let (w, t) = writer(&fx, None);
    let (tx, rx) = mpsc::channel();
    let a = read(&tx, "");
    drop(tx);
    w.run(rx);
    assert_eq!(
        traced(&t),
        s(&["slice", "slice", "decisions"]),
        "501 events"
    );
    answer(&a);
}

/// R1: `set_decisions_slice(n)`: at most `n` examined events per slice;
/// an exact multiple takes no extra empty slice (design: a store is left
/// when `next == pin`).
#[test]
fn v1b_r1_slice_count_follows_slice_size() {
    let (fx, e) = home_with_global(5);
    for n in [1usize, 2, 3, e, e + 1] {
        let (w, t) = writer(&fx, Some(n));
        let (tx, rx) = mpsc::channel();
        let a = read(&tx, "");
        drop(tx);
        w.run(rx);
        let slices = e.div_ceil(n);
        let mut want = n_of("slice", slices);
        want.push("decisions".into());
        assert_eq!(traced(&t), want, "{e} events, slice {n}");
        assert_eq!(list(&answer(&a)).len(), 5, "slice {n}");
    }
}

/// R1, R2: a turn queued behind a read is served after the read's first
/// slice, then the read goes on; the turn is stored.
#[test]
fn v1b_r1_turn_served_between_slices() {
    let (fx, e) = home_with_global(3);
    let before = stored_turn_ids(&fx.home);
    let (w, t) = writer(&fx, Some(1));
    let (tx, rx) = mpsc::channel();
    let a = read(&tx, "");
    let r = turn(&tx, "v1b-t1");
    drop(tx);
    w.run(rx);

    let mut want = s(&["slice", "turn"]);
    want.extend(n_of("slice", e - 1));
    want.push("decisions".into());
    assert_eq!(traced(&t), want);
    stored(&r, "v1b-t1");
    assert_eq!(list(&answer(&a)).len(), 3);
    let after = stored_turn_ids(&fx.home);
    assert_eq!(after.len(), before.len() + 1, "{after:?}");
    assert!(after.iter().any(|id| id == "v1b-t1"), "{after:?}");
}

// ---------------------------------------------------------------- R2

/// R2: `Health` and `Extract` queued behind a read are served between its
/// slices, in arrival order, and answered.
#[test]
fn v1b_r2_health_and_extract_between_slices() {
    let (fx, e) = home_with_global(3);
    let (w, t) = writer(&fx, Some(1));
    let (tx, rx) = mpsc::channel();
    let a = read(&tx, "");
    let h = health(&tx);
    let x = extract(&tx);
    drop(tx);
    w.run(rx);

    let mut want = s(&["slice", "health", "extract"]);
    want.extend(n_of("slice", e - 1));
    want.push("decisions".into());
    assert_eq!(traced(&t), want);
    assert!(h.try_recv().is_ok(), "health answered");
    match x.try_recv() {
        Ok(ExtractReply::Done(_)) => {}
        Ok(ExtractReply::Closed(e)) => panic!("extract: closed: {e}"),
        Ok(ExtractReply::Failed(e)) => panic!("extract: failed: {e}"),
        Ok(ExtractReply::Busy) => panic!("extract: busy"),
        Err(e) => panic!("extract: no reply: {e:?}"),
    }
    assert_eq!(list(&answer(&a)).len(), 3);
}

/// R2: a second read queued behind a running one is not started between
/// slices; it starts once the first has answered (one read at a time).
/// The turn behind it is still served between the first read's slices.
#[test]
fn v1b_r2_second_read_waits() {
    let (fx, e) = home_with_global(2);
    let (w, t) = writer(&fx, Some(1));
    let (tx, rx) = mpsc::channel();
    let a = read(&tx, "");
    let b = read(&tx, "origin=all&limit=1");
    let r = turn(&tx, "v1b-t1");
    drop(tx);
    w.run(rx);

    let mut want = s(&["slice", "turn"]);
    want.extend(n_of("slice", e - 1));
    want.push("decisions".into());
    want.extend(n_of("slice", e));
    want.push("decisions".into());
    assert_eq!(traced(&t), want);
    stored(&r, "v1b-t1");
    assert_eq!(statements_of(&answer(&a)), s(&["c1", "c0"]));
    let b = answer(&b);
    assert_eq!(statements_of(&b), s(&["c1"]));
    assert_eq!(b["more"], json!(true));
}

/// R2: at most `BETWEEN_SLICES` (32) jobs between two slices: 40 turns
/// behind a read → 32 turns, a slice, the other 8, then the read goes on.
#[test]
fn v1b_r2_at_most_32_between_slices() {
    let (fx, e) = home_with_global(3);
    let (w, t) = writer(&fx, Some(1));
    let (tx, rx) = mpsc::channel();
    let a = read(&tx, "");
    let replies: Vec<(String, Receiver<TurnReply>)> = (0..40)
        .map(|i| {
            let id = format!("v1b-t{i:02}");
            let r = turn(&tx, &id);
            (id, r)
        })
        .collect();
    drop(tx);
    w.run(rx);

    let mut want = s(&["slice"]);
    want.extend(n_of("turn", BETWEEN_SLICES));
    want.push("slice".into());
    want.extend(n_of("turn", 40 - BETWEEN_SLICES));
    want.extend(n_of("slice", e - 2));
    want.push("decisions".into());
    assert_eq!(traced(&t), want);
    for (id, r) in &replies {
        stored(r, id);
    }
    assert_eq!(list(&answer(&a)).len(), 3);
    let ids = stored_turn_ids(&fx.home);
    for (id, _) in &replies {
        assert!(ids.contains(id), "{id} not stored");
    }
}

/// R2: `Stop` between slices stops the writer at once: the running read
/// and the waiting read get no answer (reply channels closed, the route
/// answers 503), and a job after `Stop` is not served.
#[test]
fn v1b_r2_stop_mid_read_no_answer() {
    let (fx, _e) = home_with_global(3);
    let before = stored_turn_ids(&fx.home);
    let (w, t) = writer(&fx, Some(1));
    let (tx, rx) = mpsc::channel();
    let a = read(&tx, "");
    let b = read(&tx, "");
    tx.send(Job::Stop).expect("send");
    let r = turn(&tx, "v1b-after-stop");
    drop(tx);
    w.run(rx);

    assert_eq!(traced(&t), s(&["slice"]));
    no_answer(&a, "running read");
    no_answer(&b, "waiting read");
    assert!(
        matches!(r.try_recv(), Err(mpsc::TryRecvError::Disconnected)),
        "the turn after Stop is not served"
    );
    assert_eq!(stored_turn_ids(&fx.home), before);
}

/// R2: a turn served between slices after which the writer has halted
/// (test seam `stop_after_next_append`) stops the writer as `Stop` does:
/// the running read gets no answer.
#[test]
fn v1b_r2_halt_mid_read_no_answer() {
    let (fx, _e) = home_with_global(3);
    let (mut w, t) = writer(&fx, Some(1));
    w.stop_after_next_append();
    let (tx, rx) = mpsc::channel();
    let a = read(&tx, "");
    let b = read(&tx, "");
    let r1 = turn(&tx, "v1b-t1");
    let r2 = turn(&tx, "v1b-t2");
    drop(tx);
    w.run(rx);

    assert_eq!(traced(&t), s(&["slice", "turn"]));
    no_answer(&a, "running read");
    no_answer(&b, "waiting read");
    assert!(
        !matches!(r2.try_recv(), Ok(TurnReply::Stored { .. })),
        "nothing served after the halt"
    );
    drop(r1);
    let ids = stored_turn_ids(&fx.home);
    assert!(ids.iter().any(|i| i == "v1b-t1"), "{ids:?}");
    assert!(!ids.iter().any(|i| i == "v1b-t2"), "{ids:?}");
}

/// R2 (design `run()`): every sender gone while a read runs: the writer
/// finishes the running read and the waiting one, then returns.
#[test]
fn v1b_r2_disconnected_finishes_reads() {
    let (fx, e) = home_with_global(2);
    let (w, t) = writer(&fx, Some(1));
    let (tx, rx) = mpsc::channel();
    let a = read(&tx, "");
    let b = read(&tx, "limit=1");
    drop(tx);
    w.run(rx);

    let mut want = n_of("slice", e);
    want.push("decisions".into());
    want.extend(n_of("slice", e));
    want.push("decisions".into());
    assert_eq!(traced(&t), want);
    assert_eq!(statements_of(&answer(&a)), s(&["c1", "c0"]));
    assert_eq!(statements_of(&answer(&b)), s(&["c1"]));
}

// ---------------------------------------------------------------- R3

/// R3: an `Extract` served between slices appends a candidate to
/// `global.db`; the running read does not list or count it (pinned at its
/// start), and gives the answer of an unsliced read made before; a read
/// started after lists it.
#[test]
fn v1b_r3_extract_between_slices_not_in_answer() {
    const M: usize = 3;
    let mut fx = Fx::new();
    let mut c = fx.conn();
    // One session the owner approves: one candidate for the extract job.
    c.stored(&turn_body(
        "x1",
        "cc",
        "sx",
        "agent",
        "I recommend using WAL mode.",
    ));
    c.stored(&turn_body("x2", "cc", "sx", "owner", "yes"));
    c.close();
    fx.stop();
    let items: Vec<(&str, String, Value)> = (0..M)
        .map(|i| {
            (
                OAP,
                day("10:00"),
                approved(&format!("c{i}"), "cc", "s1", &format!("t{i}")),
            )
        })
        .collect();
    seed(&fx, &global(&fx), &items);
    let q = format!("limit={M}");

    // The unsliced answer before the extract.
    let (w, _t) = writer(&fx, Some(usize::MAX));
    let (tx, rx) = mpsc::channel();
    let unsliced = read(&tx, &q);
    drop(tx);
    w.run(rx);
    let unsliced = answer(&unsliced);
    assert_eq!(list(&unsliced).len(), M, "{unsliced}");
    assert_eq!(unsliced["more"], json!(false), "{unsliced}");

    let db = global(&fx);
    let before = events(&db);
    let (w, t) = writer(&fx, Some(1));
    let (tx, rx) = mpsc::channel();
    let a = read(&tx, &q);
    let x = extract(&tx);
    let b = read(&tx, &q);
    drop(tx);
    w.run(rx);

    match x.try_recv() {
        Ok(ExtractReply::Done(n)) => assert_eq!(n.approved, 1, "{n:?}"),
        Ok(ExtractReply::Closed(e)) => panic!("extract: closed: {e}"),
        Ok(ExtractReply::Failed(e)) => panic!("extract: failed: {e}"),
        Ok(ExtractReply::Busy) => panic!("extract: busy"),
        Err(e) => panic!("extract: no reply: {e:?}"),
    }
    assert!(events(&db) > before, "precondition: the extract appended");
    let tr = traced(&t);
    assert_eq!(&tr[..2], &s(&["slice", "extract"])[..], "{tr:?}");
    assert_eq!(tr.iter().filter(|e| *e == "decisions").count(), 2, "{tr:?}");

    let a = answer(&a);
    assert_eq!(
        serde_json::to_string(&a).expect("json"),
        serde_json::to_string(&unsliced).expect("json"),
        "the pinned read gives the unsliced answer from its start"
    );
    assert_eq!(list(&a).len(), M, "{a}");
    assert_eq!(a["more"], json!(false), "the new candidate is not in more");
    assert_eq!(a["left_out"], json!({"forgotten": 0, "unreadable": 0}));

    let b = answer(&b);
    assert_eq!(list(&b).len(), M, "{b}");
    assert_eq!(b["more"], json!(true), "the read after sees M+1: {b}");
    let b_all = {
        let (w, _t) = writer(&fx, Some(1));
        let (tx, rx) = mpsc::channel();
        let r = read(&tx, "limit=1000");
        drop(tx);
        w.run(rx);
        answer(&r)
    };
    assert_eq!(list(&b_all).len(), M + 1, "{b_all}");
}

// ---------------------------------------------------------------- R4

/// R4: the same stores and queries give byte-for-byte the same answer
/// (body, order, `more`, `left_out`, `stores_not_open`) whatever the slice
/// size: 1, 2, 3, 7, 500 and `usize::MAX`.
#[test]
fn v1b_r4_same_answer_any_slice() {
    let mut fx = Fx::new();
    fx.stop();
    let pa = project_db(&fx, "pa", 0);
    let pb = project_db(&fx, "pb", 0);
    let gone = project_db(&fx, "gone", 0);
    let (da, db_) = (fx.dir.path().join("pa"), fx.dir.path().join("pb"));
    let g = global(&fx);

    let mut no_statement = approved("x", "cc", "s9", "t9");
    no_statement
        .as_object_mut()
        .expect("object")
        .remove("statement");
    let mut other = approved("by another extractor", "cc", "s8", "t8");
    other["extractor"] = json!("rules-v0");

    let gi = seed(
        &fx,
        &g,
        &[
            (
                OAP,
                day("10:00"),
                approved("g approved 10", "cc", "s1", "t1"),
            ),
            (
                AO,
                day("10:00"),
                assistant("g assistant 10", "cc", "s1", "t2"),
            ),
            (OAP, day("11:00"), approved("g kiro 11", "kiro", "s2", "t3")),
            (OAP, day("12:00"), approved("g forgotten", "cc", "s2", "t4")),
            (OAP, day("12:00"), no_statement.clone()),
            (OAP, day("09:00"), other.clone()),
        ],
    );
    forget(&fx, &g, &gi[3]);
    confirm(&fx, &g, &gi[0]);
    let ai = seed(
        &fx,
        &pa,
        &[
            (
                OAP,
                day("10:00"),
                approved("a approved 10", "cc", "s3", "t5"),
            ),
            (
                OAP,
                day("10:00"),
                approved("a undecryptable", "cc", "s3", "t6"),
            ),
            (
                AO,
                day("11:00"),
                assistant("a assistant 11", "kiro", "s3", "t7"),
            ),
            (
                OAP,
                day("12:00"),
                approved("a approved 12", "cc", "s4", "t8"),
            ),
        ],
    );
    damage_key(&fx, &ai[1]);
    let bi = seed(
        &fx,
        &pb,
        &[
            (
                OAP,
                day("10:00"),
                approved("b approved 10", "cc", "s5", "t9"),
            ),
            (
                AO,
                day("12:00"),
                assistant("b forgotten", "cc", "s5", "t10"),
            ),
            (
                OAP,
                day("13:00"),
                approved("b approved 13", "kiro", "s6", "t11"),
            ),
            (OAP, day("09:30"), other),
        ],
    );
    forget(&fx, &pb, &bi[1]);
    std::fs::remove_file(&gone).expect("rm: a store that is not open");

    let queries = vec![
        String::new(),
        "origin=all".to_string(),
        "origin=all&limit=1000".to_string(),
        "limit=1".to_string(),
        "origin=all&limit=1".to_string(),
        "origin=all&limit=3".to_string(),
        format!("from={}", pct("2026-12-10T11:00:00Z")),
        format!("origin=all&from={}", pct("2026-12-10T10:00:00Z")),
        "project=global".to_string(),
        "origin=all&project=global".to_string(),
        format!("origin=all&project={}", pct(&da.to_string_lossy())),
        format!("project={}", pct(&db_.to_string_lossy())),
        format!(
            "project={}",
            pct(&fx.dir.path().join("gone").to_string_lossy())
        ),
        "host=cc".to_string(),
        "origin=all&host=kiro".to_string(),
        "origin=all&host=kiro&limit=1".to_string(),
    ];

    let run = |slice: usize| -> Vec<String> {
        let (w, t) = writer(&fx, Some(slice));
        let (tx, rx) = mpsc::channel();
        let rs: Vec<_> = queries.iter().map(|q| read(&tx, q)).collect();
        drop(tx);
        w.run(rx);
        let tr = traced(&t);
        assert_eq!(
            tr.iter().filter(|e| *e == "decisions").count(),
            queries.len(),
            "slice {slice}: {tr:?}"
        );
        rs.iter()
            .map(|r| serde_json::to_string(&answer(r)).expect("json"))
            .collect()
    };

    let whole = run(usize::MAX);
    // Precondition: the setup gives the answers it was made for.
    let all: Value = serde_json::from_str(&whole[2]).expect("json");
    assert_eq!(
        all["left_out"],
        json!({"forgotten": 2, "unreadable": 2}),
        "{all}"
    );
    assert_eq!(
        all["stores_not_open"].as_array().map(Vec::len),
        Some(1),
        "{all}"
    );
    assert_eq!(list(&all).len(), 8, "{all}");
    let one: Value = serde_json::from_str(&whole[3]).expect("json");
    assert_eq!(one["more"], json!(true), "{one}");

    for slice in [1usize, 2, 3, 7, 500] {
        let got = run(slice);
        for (i, q) in queries.iter().enumerate() {
            assert_eq!(got[i], whole[i], "slice {slice}, query {q:?}");
        }
    }
}

// ---------------------------------------------------------------- review

/// Review L1: a slice size of 0 (test seam) counts as 1, so a read still
/// ends: one event per slice, then the answer. Run in a thread so a read
/// that never ends fails the test instead of hanging it.
#[test]
fn v1b_review_l1_slice_zero_still_ends() {
    let (fx, e) = home_with_global(2);
    let (w, t) = writer(&fx, Some(0));
    let (tx, rx) = mpsc::channel();
    let a = read(&tx, "origin=all");
    drop(tx);
    let (done_tx, done_rx) = mpsc::channel();
    std::thread::spawn(move || {
        w.run(rx);
        let _ = done_tx.send(());
    });
    done_rx
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("the read with slice size 0 never ended");
    let mut want = n_of("slice", e);
    want.push("decisions".into());
    assert_eq!(traced(&t), want);
    assert_eq!(statements_of(&answer(&a)), s(&["c1", "c0"]));
}
