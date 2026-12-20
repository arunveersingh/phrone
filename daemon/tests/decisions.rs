//! specs/V1 R1–R6 against the daemon (decision 067; 052 caller check; 040
//! and 064 nothing left out silently): `GET /v0/decisions`, the caller
//! check, the filters, the order, the answer, what is left out and
//! counted, stores not open, and no write.
//!
//! Written by the test author from the spec only. The daemon runs unbound
//! (`Daemon::start_unbound`) over socket pairs, with the fake peer source of
//! `common` (the shim is pid `SHIM_PID`).
//!
//! Candidates are made two ways: by `POST /v0/extract` (the real path,
//! specs/E1a), and, for exact times, origins and contents, written into a
//! store with the daemon stopped, as a `Ledger` with a fixed clock (so the
//! header's `recorded_at` is chosen) and phroned's actor; the registry head
//! is then moved over them (`Registry::record_head`), so the store checks
//! `Ok` at the next start. A forgotten candidate is made with
//! `decision.forgotten` (its content key is destroyed); an unreadable one by
//! damaging its key row in `keys.db` (as mutation_gaps_e1a does for turns),
//! or by content without `statement`.
//!
//! Assumed:
//! - `state` is the `state` of the decision's object as the store's
//!   `Ledger::object(id)` gives it (R5: "the decision's lifecycle state
//!   from the store's objects").
//! - `store` for a project is the project directory (the parent of
//!   `.phrone/`); compared here after `canonicalize` on both sides, since
//!   the spec does not say whether symlinks in the path are resolved.
//! - `recorded_at` in the answer is the same instant as the header's
//!   `recorded_at`; compared as an instant, not as text.
//! - "`from`: recorded at or after it" compares instants: `…T11:00:00Z`
//!   and `…T11:00:00.000Z` are the same time.
//! - "400 `invalid-field` naming the parameter": the problem body's text
//!   contains the parameter's name.
//! - R6 for a forgotten or undecryptable candidate: `host` cannot be read
//!   in clear, so the `host` filter does not stop it being counted.
//! - Content that is not a JSON object is "unreadable" (it lacks
//!   `statement`; design: "error, non-object ... handled per R4/R6").
//!
//! Not tested: the daemon log line with the sequence number (R6; no log
//! interface is named, as in registry.rs); R7 (the writer thread) beyond
//! "no write".

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use common::*;
use phrone_core::keys::KeyRing;
use phrone_core::ledger::{Ledger, Write as LWrite};
use phrone_core::registry::Registry;
use phrone_core::store::testing::FixedClock;
use phrone_core::store::{Store, SystemClock, UuidV7Ids};
use phroned::api::{self, Group};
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

/// R10 content of an approved candidate.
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

/// R10 content of an assistant-only candidate.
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

fn open_store(fx: &Fx, db: &Path, at: &str) -> Store {
    let keys = KeyRing::open(&fx.home.join("keys.db"), master()).expect("keys.db");
    Store::open_with_keys(
        db,
        Box::new(FixedClock(at.to_string())),
        Box::new(UuidV7Ids),
        keys,
    )
    .unwrap_or_else(|e| panic!("open {}: {e:?}", db.display()))
}

fn open_ledger(fx: &Fx, db: &Path, at: &str) -> Ledger {
    Ledger::open(open_store(fx, db, at)).unwrap_or_else(|e| panic!("ledger: {e:?}"))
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
    assert!(
        matches!(content_of(fx, db, id), Ok(None)),
        "precondition: the content of {id} is forgotten"
    );
}

/// The owner confirms decision `id` (its state changes).
fn confirm(fx: &Fx, db: &Path, id: &str) {
    owner_write(fx, db, LWrite::DecisionConfirmed { id: id.into() });
}

/// The decrypted content of decision `id`'s `decision.proposed` in `db`
/// (daemon stopped).
fn content_of(fx: &Fx, db: &Path, id: &str) -> Result<Option<Value>, String> {
    let store = open_store(fx, db, &day("00:00"));
    let seq = rows(db)
        .into_iter()
        .find(|(_, b)| {
            let v: Value = serde_json::from_slice(b).expect("json");
            v["predicate"]["header"]["kind"] == json!("decision.proposed")
                && v["predicate"]["body"]["object_id"] == json!(id)
        })
        .map(|(seq, _)| u64::try_from(seq).expect("seq"))
        .unwrap_or_else(|| panic!("no decision.proposed for {id}"));
    store.content(seq).map_err(|e| format!("{e:?}"))
}

/// The content key of decision `id` (in `db`) can no longer be unwrapped.
fn damage_key(fx: &Fx, db: &Path, id: &str) {
    let raw = rusqlite::Connection::open(fx.path("keys.db")).expect("keys.db");
    let n = raw
        .execute(
            "UPDATE keys SET wrapped = randomblob(60) WHERE subject = ?1",
            [id],
        )
        .expect("damage the key");
    assert_eq!(n, 1, "precondition: one key row for {id}");
    drop(raw);
    assert!(
        content_of(fx, db, id).is_err(),
        "precondition: the content of {id} cannot be decrypted"
    );
}

/// The lifecycle state of `id` in the store at `db` (daemon stopped).
fn state_of(fx: &Fx, db: &Path, id: &str) -> String {
    let keys = KeyRing::open(&fx.home.join("keys.db"), master()).expect("keys.db");
    let s =
        Store::open_with_keys(db, Box::new(SystemClock), Box::new(UuidV7Ids), keys).expect("open");
    let l = Ledger::open(s).expect("ledger");
    l.object(id)
        .unwrap_or_else(|| panic!("no object {id}"))
        .state
        .to_string()
}

fn global(fx: &Fx) -> PathBuf {
    fx.path("global.db")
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

fn decisions(c: &mut Conn, query: &str) -> Resp {
    let target = if query.is_empty() {
        "/v0/decisions".to_string()
    } else {
        format!("/v0/decisions?{query}")
    };
    c.get(&target)
}

/// `GET /v0/decisions?<query>` that must answer 200; its JSON.
fn decisions_ok(c: &mut Conn, query: &str) -> Value {
    let r = decisions(c, query);
    assert_eq!(r.status, 200, "{query:?}: {}", r.text());
    r.json()
}

fn list(a: &Value) -> &Vec<Value> {
    a["decisions"]
        .as_array()
        .unwrap_or_else(|| panic!("no decisions array in {a}"))
}

fn listed_ids(a: &Value) -> Vec<String> {
    list(a)
        .iter()
        .map(|d| d["id"].as_str().unwrap_or("").to_string())
        .collect()
}

fn statements_of(a: &Value) -> Vec<String> {
    list(a)
        .iter()
        .map(|d| d["statement"].as_str().unwrap_or("").to_string())
        .collect()
}

fn left_out(a: &Value) -> (u64, u64) {
    (
        a["left_out"]["forgotten"]
            .as_u64()
            .unwrap_or_else(|| panic!("left_out.forgotten in {a}")),
        a["left_out"]["unreadable"]
            .as_u64()
            .unwrap_or_else(|| panic!("left_out.unreadable in {a}")),
    )
}

fn canon(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// A `store` value names the project directory `dir`.
fn is_dir_of(store: &Value, dir: &Path) -> bool {
    store
        .as_str()
        .is_some_and(|s| canon(Path::new(s)) == canon(dir))
}

/// Milliseconds since the epoch of an RFC 3339 UTC time
/// (`YYYY-MM-DDTHH:MM:SS[.f]Z`).
fn millis(s: &str) -> i64 {
    let bad = || panic!("not an RFC 3339 UTC time: {s:?}");
    if s.len() < 20 || !s.ends_with('Z') || &s[10..11] != "T" {
        bad();
    }
    let n = |r: std::ops::Range<usize>| -> i64 { s[r].parse().unwrap_or_else(|_| bad()) };
    let (y, mo, d) = (n(0..4), n(5..7), n(8..10));
    let (h, mi, sec) = (n(11..13), n(14..16), n(17..19));
    let frac = &s[19..s.len() - 1];
    let ms = match frac.strip_prefix('.') {
        Some(f) if !f.is_empty() => format!("{:0<3}", &f[..f.len().min(3)])
            .parse::<i64>()
            .unwrap_or_else(|_| bad()),
        None if frac.is_empty() => 0,
        _ => bad(),
    };
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    ((days * 24 + h) * 60 + mi) * 60_000 + sec * 1000 + ms
}

/// A stored `decision.proposed`: clear fields and decrypted content.
struct Stored {
    origin: String,
    recorded_at: String,
    content: Value,
}

/// Every `decision.proposed` in `db` by object id (daemon stopped).
fn stored_proposals(fx: &Fx, db: &Path) -> BTreeMap<String, Stored> {
    let store = open_store(fx, db, &day("00:00"));
    let mut out = BTreeMap::new();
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
        out.insert(
            p["body"]["object_id"]
                .as_str()
                .expect("object_id")
                .to_string(),
            Stored {
                origin: p["body"]["origin"].as_str().unwrap_or("").to_string(),
                recorded_at: p["header"]["recorded_at"]
                    .as_str()
                    .unwrap_or("")
                    .to_string(),
                content,
            },
        );
    }
    out
}

fn keys_of(v: &Value) -> Vec<String> {
    let mut k: Vec<String> = v
        .as_object()
        .unwrap_or_else(|| panic!("not an object: {v}"))
        .keys()
        .cloned()
        .collect();
    k.sort();
    k
}

/// Three seeded approved candidates in `global.db` at 10:00, 11:00, 12:00
/// (statements "g10", "g11", "g12").
fn three_in_global() -> (Fx, Vec<String>) {
    let mut fx = Fx::new();
    fx.stop();
    let ids = seed(
        &fx,
        &global(&fx),
        &[
            (OAP, day("10:00"), approved("g10", "cc", "s1", "t10")),
            (OAP, day("11:00"), approved("g11", "cc", "s1", "t11")),
            (OAP, day("12:00"), approved("g12", "cc", "s1", "t12")),
        ],
    );
    fx.start();
    (fx, ids)
}

// ---------------------------------------------------------------- R1

/// R1: `GET /v0/decisions` moves from `NOT_IN_SUBSET` to `SHIPS`; the
/// other `/v0/decisions` routes do not ship.
#[test]
fn r1_route_ships() {
    assert!(
        api::SHIPS.contains(&("GET", "/v0/decisions")),
        "SHIPS: {:?}",
        api::SHIPS
    );
    assert!(
        !api::NOT_IN_SUBSET.contains(&("GET", "/v0/decisions")),
        "still in NOT_IN_SUBSET"
    );
    assert_eq!(api::classify("GET", "/v0/decisions"), Group::Ships);
    assert_ne!(api::classify("POST", "/v0/decisions"), Group::Ships);
    assert_ne!(api::classify("GET", "/v0/decisions/x1"), Group::Ships);
}

/// R1: the route reads; it writes no event in any store and does not save
/// `projects.toml`, whatever it is asked (also when it leaves something
/// out, refuses a query, or refuses the caller).
#[test]
fn r1_no_write() {
    let mut fx = Fx::new();
    {
        let mut c = fx.conn();
        c.stored(&turn_body(
            "t1",
            "cc",
            "s1",
            "agent",
            "I recommend using WAL mode.",
        ));
        c.stored(&turn_body("t2", "cc", "s1", "owner", "yes"));
        let r = c.send(&request("POST", "/v0/extract", &[], Some(&json!({}))));
        assert_eq!(r.status, 200, "{}", r.text());
        c.close();
    }
    fx.stop();
    let p = project_db(&fx, "proj", 0);
    let pdir = fx.dir.path().join("proj");
    let gids = seed(
        &fx,
        &global(&fx),
        &[
            (
                OAP,
                day("10:00"),
                approved("forgotten one", "cc", "s2", "f1"),
            ),
            (OAP, day("11:00"), approved("damaged one", "cc", "s3", "d1")),
        ],
    );
    seed(
        &fx,
        &p,
        &[(
            AO,
            day("12:00"),
            assistant("project one", "kiro", "s4", "p1"),
        )],
    );
    forget(&fx, &global(&fx), &gids[0]);
    damage_key(&fx, &global(&fx), &gids[1]);
    fx.start();

    let files = |fx: &Fx| {
        (
            rows(&global(fx)),
            rows(&fx.path("turns.db")),
            rows(&p),
            std::fs::read(fx.path("projects.toml")).expect("projects.toml"),
        )
    };
    let before = files(&fx);
    let mut c = fx.conn();
    for q in [
        String::new(),
        "origin=all".into(),
        "origin=all&from=2026-12-10T11:00:00Z".into(),
        format!("origin=all&project={}", pct(&pdir.to_string_lossy())),
        "project=global".into(),
        "host=cc&limit=1".into(),
        "limit=1000".into(),
    ] {
        decisions_ok(&mut c, &q);
    }
    for q in ["limit=0", "bogus=1", "host=%zz"] {
        assert_eq!(decisions(&mut c, q).status, 400, "{q}");
    }
    c.close();
    let mut o = fx.conn_other();
    assert_eq!(decisions(&mut o, "").status, 403);
    o.close();
    let after = files(&fx);
    assert!(before.0 == after.0, "global.db changed");
    assert!(before.1 == after.1, "turns.db changed");
    assert!(before.2 == after.2, "the project store changed");
    assert!(before.3 == after.3, "projects.toml was saved");
}

// ---------------------------------------------------------------- R2

/// R2: a caller that is not the expected shim gets `403 forbidden`, and
/// nothing is read (no content in the answer). The check comes before the
/// query: a bad query from such a caller is also 403.
#[test]
fn r2_other_callers_get_403() {
    let mut fx = Fx::new();
    fx.stop();
    seed(
        &fx,
        &global(&fx),
        &[(
            OAP,
            day("10:00"),
            approved("zebra-secret-statement", "cc", "s1", "t1"),
        )],
    );
    fx.start();
    for mut c in [fx.conn_other(), fx.conn_gone()] {
        for q in ["", "origin=all", "limit=0", "bogus=1"] {
            let r = decisions(&mut c, q);
            r.assert_problem(403, "forbidden");
            let body = String::from_utf8_lossy(&r.raw).into_owned();
            assert!(
                !body.contains("zebra-secret-statement"),
                "content in a refusal: {body}"
            );
        }
        c.close();
    }
    // The same store, from the shim, is listed (the fixture is sound).
    let mut c = fx.conn();
    assert_eq!(
        statements_of(&decisions_ok(&mut c, "")),
        vec!["zebra-secret-statement"]
    );
}

/// R2: with no expected shim known, every call is refused, the shim's own
/// binary included.
#[test]
fn r2_no_expected_shim_refuses_everyone() {
    let mut fx = Fx::new();
    fx.stop();
    seed(
        &fx,
        &global(&fx),
        &[(OAP, day("10:00"), approved("kept", "cc", "s1", "t1"))],
    );
    let mut cfg = fx.config();
    cfg.expected_shim = None;
    let r = {
        let _spawn = spawn_guard();
        phroned::Daemon::start_unbound(cfg).unwrap_or_else(|e| panic!("start: {e:?}"))
    };
    fx.running = Some(std::sync::Arc::new(r));
    let mut c = fx.conn();
    let r = decisions(&mut c, "");
    r.assert_problem(403, "forbidden");
    assert!(!String::from_utf8_lossy(&r.raw).contains("kept"));
}

// ---------------------------------------------------------------- R3

/// R3: a bad query is `400 invalid-field` naming the parameter.
#[test]
fn r3_bad_query_is_400_naming_the_parameter() {
    let (fx, _) = three_in_global();
    let mut c = fx.conn();
    for (q, param) in [
        ("origin=assistant_only", "origin"),
        ("origin=", "origin"),
        ("from=yesterday", "from"),
        ("from=2026-12-10", "from"),
        ("project=relative/dir", "project"),
        ("limit=0", "limit"),
        ("limit=1001", "limit"),
        ("limit=abc", "limit"),
        ("limit=5&limit=5", "limit"),
        ("host=a&host=b", "host"),
        ("zzparam=1", "zzparam"),
        ("host=%zz", "host"),
        ("host=%FF", "host"),
    ] {
        let r = decisions(&mut c, q);
        r.assert_problem(400, "invalid-field");
        let body = String::from_utf8_lossy(&r.body).into_owned();
        assert!(body.contains(param), "{q}: {param} not named in {body}");
        assert!(
            !body.contains("g10") && !body.contains("g12"),
            "{q}: content in a refusal: {body}"
        );
    }
}

/// R3: a body is ignored.
#[test]
fn r3_body_is_ignored() {
    let (fx, _) = three_in_global();
    let mut c = fx.conn();
    let plain = decisions_ok(&mut c, "limit=2");
    let r = c.send(&request(
        "GET",
        "/v0/decisions?limit=2",
        &[],
        Some(&json!({"limit": 0, "origin": "nope", "bogus": true})),
    ));
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.json(), plain);
}

/// R3, R4: the default origin is `owner_approved_proposal`; `all` lists
/// assistant-only candidates too.
#[test]
fn r3_default_origin_and_all() {
    let mut fx = Fx::new();
    fx.stop();
    let ids = seed(
        &fx,
        &global(&fx),
        &[
            (OAP, day("10:00"), approved("yes one", "cc", "s1", "t1")),
            (
                AO,
                day("11:00"),
                assistant("assistant one", "cc", "s2", "t2"),
            ),
        ],
    );
    fx.start();
    let mut c = fx.conn();
    let a = decisions_ok(&mut c, "");
    assert_eq!(listed_ids(&a), vec![ids[0].clone()], "{a}");
    assert_eq!(list(&a)[0]["origin"], json!(OAP));
    let a = decisions_ok(&mut c, "origin=owner_approved_proposal");
    assert_eq!(listed_ids(&a), vec![ids[0].clone()], "{a}");
    let a = decisions_ok(&mut c, "origin=all");
    assert_eq!(listed_ids(&a), vec![ids[1].clone(), ids[0].clone()], "{a}");
    assert_eq!(list(&a)[0]["origin"], json!(AO));
    assert_eq!(list(&a)[1]["origin"], json!(OAP));
}

/// R3: `from` keeps the candidates recorded at or after it (as instants).
#[test]
fn r3_from() {
    let (fx, _) = three_in_global();
    let mut c = fx.conn();
    for (from, want) in [
        ("2026-12-01T00:00:00Z", vec!["g12", "g11", "g10"]),
        ("2026-12-10T11:00:00.000Z", vec!["g12", "g11"]),
        ("2026-12-10T11:00:00Z", vec!["g12", "g11"]),
        ("2026-12-10T11:00:00.001Z", vec!["g12"]),
        ("2026-12-10T12:00:00Z", vec!["g12"]),
        ("2026-12-11T00:00:00Z", vec![]),
    ] {
        let a = decisions_ok(&mut c, &format!("from={}", pct(from)));
        assert_eq!(statements_of(&a), want, "from={from}: {a}");
    }
}

/// R3, R5: `project=<dir>` lists that project's store only; `project=global`
/// `global.db` only; `store` names where each candidate is.
#[test]
fn r3_project_dir_and_global() {
    let mut fx = Fx::new();
    fx.stop();
    let pa = project_db(&fx, "proj-a", 0);
    let pb = project_db(&fx, "proj-b", 0);
    let (da, db_) = (fx.dir.path().join("proj-a"), fx.dir.path().join("proj-b"));
    seed(
        &fx,
        &global(&fx),
        &[(OAP, day("09:00"), approved("in global", "cc", "s1", "t1"))],
    );
    seed(
        &fx,
        &pa,
        &[(OAP, day("10:00"), approved("in a", "cc", "s2", "t2"))],
    );
    seed(
        &fx,
        &pb,
        &[(OAP, day("11:00"), approved("in b", "cc", "s3", "t3"))],
    );
    fx.start();
    let mut c = fx.conn();

    let a = decisions_ok(&mut c, "");
    assert_eq!(statements_of(&a), vec!["in b", "in a", "in global"], "{a}");
    let l = list(&a);
    assert!(is_dir_of(&l[0]["store"], &db_), "{}", l[0]["store"]);
    assert!(is_dir_of(&l[1]["store"], &da), "{}", l[1]["store"]);
    assert_eq!(l[2]["store"], json!("global"));

    let a = decisions_ok(&mut c, &format!("project={}", pct(&da.to_string_lossy())));
    assert_eq!(statements_of(&a), vec!["in a"], "{a}");
    assert!(is_dir_of(&list(&a)[0]["store"], &da));

    let a = decisions_ok(&mut c, "project=global");
    assert_eq!(statements_of(&a), vec!["in global"], "{a}");
    assert_eq!(list(&a)[0]["store"], json!("global"));
}

/// R3: `host` keeps the candidates whose `source.host` equals it.
#[test]
fn r3_host() {
    let mut fx = Fx::new();
    fx.stop();
    seed(
        &fx,
        &global(&fx),
        &[
            (OAP, day("10:00"), approved("cc 10", "cc", "s1", "t1")),
            (OAP, day("11:00"), approved("kiro 11", "kiro", "s2", "t2")),
            (OAP, day("12:00"), approved("cc 12", "cc", "s3", "t3")),
        ],
    );
    fx.start();
    let mut c = fx.conn();
    assert_eq!(
        statements_of(&decisions_ok(&mut c, "host=cc")),
        vec!["cc 12", "cc 10"]
    );
    assert_eq!(
        statements_of(&decisions_ok(&mut c, "host=kiro")),
        vec!["kiro 11"]
    );
    assert!(list(&decisions_ok(&mut c, "host=nobody")).is_empty());
    assert!(
        list(&decisions_ok(&mut c, "host=c")).is_empty(),
        "equal, not a prefix"
    );
}

/// R3, R5: at most `limit`, the newest; `more` when more passed the
/// filters; the limit applies after the filters.
#[test]
fn r3_limit_and_more() {
    let mut fx = Fx::new();
    fx.stop();
    seed(
        &fx,
        &global(&fx),
        &[
            (OAP, day("10:00"), approved("a10", "cc", "s1", "t1")),
            (OAP, day("11:00"), approved("b11", "kiro", "s2", "t2")),
            (OAP, day("12:00"), approved("a12", "cc", "s3", "t3")),
            (OAP, day("13:00"), approved("b13", "kiro", "s4", "t4")),
            (OAP, day("14:00"), approved("a14", "cc", "s5", "t5")),
        ],
    );
    fx.start();
    let mut c = fx.conn();
    let a = decisions_ok(&mut c, "limit=2");
    assert_eq!(statements_of(&a), vec!["a14", "b13"]);
    assert_eq!(a["more"], json!(true));
    let a = decisions_ok(&mut c, "limit=1");
    assert_eq!(statements_of(&a), vec!["a14"]);
    assert_eq!(a["more"], json!(true));
    let a = decisions_ok(&mut c, "limit=4");
    assert_eq!(a["more"], json!(true));
    let a = decisions_ok(&mut c, "limit=5");
    assert_eq!(list(&a).len(), 5);
    assert_eq!(a["more"], json!(false), "exactly limit: no more");
    let a = decisions_ok(&mut c, "");
    assert_eq!(list(&a).len(), 5);
    assert_eq!(a["more"], json!(false));
    let a = decisions_ok(&mut c, "host=cc&limit=3");
    assert_eq!(statements_of(&a), vec!["a14", "a12", "a10"]);
    assert_eq!(a["more"], json!(false), "only 3 passed the filters");
    let a = decisions_ok(&mut c, "host=cc&limit=2");
    assert_eq!(statements_of(&a), vec!["a14", "a12"]);
    assert_eq!(a["more"], json!(true));
}

/// R3: the default limit is 100.
#[test]
fn r3_default_limit_is_100() {
    let mut fx = Fx::new();
    fx.stop();
    {
        let mut l = open_ledger(&fx, &global(&fx), &day("10:00"));
        for i in 0..101 {
            l.write(
                LWrite::DecisionProposed {
                    content: approved(&format!("n{i}"), "cc", "s1", &format!("t{i}")),
                    origin: OAP.into(),
                },
                phroned_actor(),
                "engine",
            )
            .expect("propose");
        }
    }
    rebaseline(&fx, &global(&fx));
    fx.start();
    let mut c = fx.conn();
    let a = decisions_ok(&mut c, "");
    assert_eq!(list(&a).len(), 100);
    assert_eq!(a["more"], json!(true));
    let a = decisions_ok(&mut c, "limit=1000");
    assert_eq!(list(&a).len(), 101);
    assert_eq!(a["more"], json!(false));
}

// ---------------------------------------------------------------- R4

/// R4: newest first by `recorded_at`, across every open store.
#[test]
fn r4_newest_first_across_stores() {
    let mut fx = Fx::new();
    fx.stop();
    let pa = project_db(&fx, "pa", 0);
    let pb = project_db(&fx, "pb", 0);
    seed(
        &fx,
        &global(&fx),
        &[
            (OAP, day("10:00"), approved("g10", "cc", "s1", "t1")),
            (OAP, day("12:00"), approved("g12", "cc", "s1", "t2")),
        ],
    );
    seed(
        &fx,
        &pa,
        &[
            (OAP, day("11:00"), approved("a11", "cc", "s2", "t3")),
            (OAP, day("13:00"), approved("a13", "cc", "s2", "t4")),
        ],
    );
    seed(
        &fx,
        &pb,
        &[(OAP, day("09:00"), approved("b09", "cc", "s3", "t5"))],
    );
    // Written in an order that is not the time order.
    seed(
        &fx,
        &global(&fx),
        &[(OAP, day("08:00"), approved("g08", "cc", "s1", "t6"))],
    );
    fx.start();
    let mut c = fx.conn();
    assert_eq!(
        statements_of(&decisions_ok(&mut c, "")),
        vec!["a13", "g12", "a11", "g10", "b09", "g08"]
    );
}

/// R4, design: a `decision.proposed` whose readable content has another
/// extractor is not extraction output: not listed, not counted.
#[test]
fn r4_other_extractor_not_listed_nor_counted() {
    let mut fx = Fx::new();
    fx.stop();
    let mut other = approved("by another extractor", "cc", "s1", "t1");
    other["extractor"] = json!("other-v2");
    let mut other_ao = assistant("another, assistant", "cc", "s2", "t2");
    other_ao["extractor"] = json!("rules-v2");
    seed(
        &fx,
        &global(&fx),
        &[
            (OAP, day("10:00"), other),
            (AO, day("10:30"), other_ao),
            (
                OAP,
                day("11:00"),
                approved("by the rules", "cc", "s3", "t3"),
            ),
        ],
    );
    fx.start();
    let mut c = fx.conn();
    for q in ["", "origin=all", "host=cc"] {
        let a = decisions_ok(&mut c, q);
        assert_eq!(statements_of(&a), vec!["by the rules"], "{q}: {a}");
        assert_eq!(left_out(&a), (0, 0), "{q}: {a}");
    }
}

// ---------------------------------------------------------------- R5

/// R5: the answer's exact shape; `approval` and `source` as stored;
/// `state` from the store's objects; nothing left out.
#[test]
fn r5_answer_shape() {
    let mut fx = Fx::new();
    fx.stop();
    let first = json!({
        "statement": "use WAL mode",
        "approval": {"quote": "yes, and add a test", "certainty": "uncertain",
                     "observed": false,
                     "added_after_approval": ["ran the tests", "updated the docs"]},
        "source": {"host": "claude-code", "session_id": "sess-9",
                   "proposal_turn": "turn-a", "reply_turn": "turn-b", "item": 2},
        "extractor": "rules-v1",
        "mode": "none",
    });
    let second = assistant("cache the index", "kiro", "sess-7", "turn-c");
    let ids = seed(
        &fx,
        &global(&fx),
        &[
            (OAP, "2026-12-10T14:02:33.123Z".into(), first.clone()),
            (AO, day("15:00"), second.clone()),
        ],
    );
    confirm(&fx, &global(&fx), &ids[0]);
    let states = [
        state_of(&fx, &global(&fx), &ids[0]),
        state_of(&fx, &global(&fx), &ids[1]),
    ];
    assert_ne!(states[0], states[1], "precondition: the states differ");
    fx.start();
    let mut c = fx.conn();
    let a = decisions_ok(&mut c, "origin=all");
    assert_eq!(
        keys_of(&a),
        vec!["decisions", "left_out", "more", "stores_not_open"],
        "{a}"
    );
    assert_eq!(keys_of(&a["left_out"]), vec!["forgotten", "unreadable"]);
    assert_eq!(left_out(&a), (0, 0));
    assert_eq!(a["more"], json!(false));
    assert_eq!(a["stores_not_open"], json!([]));
    let l = list(&a);
    assert_eq!(l.len(), 2, "{a}");
    for d in l {
        assert_eq!(
            keys_of(d),
            vec![
                "approval",
                "id",
                "origin",
                "recorded_at",
                "source",
                "state",
                "statement",
                "store"
            ],
            "{d}"
        );
    }
    let (d2, d1) = (&l[0], &l[1]);
    assert_eq!(d1["id"], json!(ids[0]));
    assert_eq!(d1["store"], json!("global"));
    assert_eq!(d1["origin"], json!(OAP));
    assert_eq!(d1["state"], json!(states[0]));
    assert_eq!(d1["statement"], first["statement"]);
    assert_eq!(d1["approval"], first["approval"]);
    assert_eq!(d1["source"], first["source"]);
    assert_eq!(
        millis(d1["recorded_at"].as_str().expect("recorded_at")),
        millis("2026-12-10T14:02:33.123Z")
    );
    assert_eq!(d2["id"], json!(ids[1]));
    assert_eq!(d2["origin"], json!(AO));
    assert_eq!(d2["state"], json!(states[1]));
    assert_eq!(d2["statement"], second["statement"]);
    assert_eq!(d2["approval"], second["approval"]);
    assert_eq!(d2["source"], second["source"]);
    assert_eq!(
        millis(d2["recorded_at"].as_str().expect("recorded_at")),
        millis(&day("15:00"))
    );
}

/// R5 with the real extraction (specs/E1a): each listed candidate is the
/// stored one, field by field.
#[test]
fn r5_after_extract_lists_the_stored_candidates() {
    let mut fx = Fx::new();
    {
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
        let r = c.send(&request("POST", "/v0/extract", &[], Some(&json!({}))));
        assert_eq!(r.status, 200, "{}", r.text());
        c.close();
    }
    fx.stop();
    let stored = stored_proposals(&fx, &global(&fx));
    let states: BTreeMap<String, String> = stored
        .keys()
        .map(|id| (id.clone(), state_of(&fx, &global(&fx), id)))
        .collect();
    assert_eq!(stored.len(), 2, "precondition: two candidates");
    fx.start();
    let mut c = fx.conn();
    let a = decisions_ok(&mut c, "");
    assert_eq!(list(&a).len(), 1, "default: the approved one only: {a}");
    assert_eq!(list(&a)[0]["origin"], json!(OAP));
    let a = decisions_ok(&mut c, "origin=all");
    assert_eq!(list(&a).len(), 2, "{a}");
    for d in list(&a) {
        let id = d["id"].as_str().expect("id");
        let s = stored
            .get(id)
            .unwrap_or_else(|| panic!("{id} is not a stored decision"));
        assert_eq!(d["origin"], json!(s.origin));
        assert_eq!(d["store"], json!("global"));
        assert_eq!(d["statement"], s.content["statement"]);
        assert_eq!(d["approval"], s.content["approval"]);
        assert_eq!(d["source"], s.content["source"]);
        assert_eq!(d["state"], json!(states[id]));
        assert_eq!(
            millis(d["recorded_at"].as_str().expect("recorded_at")),
            millis(&s.recorded_at)
        );
    }
    assert_eq!(left_out(&a), (0, 0));
}

// ---------------------------------------------------------------- R6

/// R6: a forgotten candidate is not listed; it is counted when it passes
/// the filters read in clear (origin, from, store); `host` cannot stop it.
#[test]
fn r6_forgotten_counted() {
    let mut fx = Fx::new();
    fx.stop();
    // A registered project with nothing in it.
    project_db(&fx, "other", 0);
    let odir = fx.dir.path().join("other");
    let ids = seed(
        &fx,
        &global(&fx),
        &[
            (
                OAP,
                day("10:00"),
                approved("forgotten approved", "cc", "s1", "t1"),
            ),
            (OAP, day("11:00"), approved("kept", "cc", "s2", "t2")),
            (
                AO,
                day("12:00"),
                assistant("forgotten assistant", "cc", "s3", "t3"),
            ),
        ],
    );
    forget(&fx, &global(&fx), &ids[0]);
    forget(&fx, &global(&fx), &ids[2]);
    fx.start();
    let mut c = fx.conn();
    for (q, want_list, forgotten) in [
        (String::new(), vec!["kept"], 1),
        ("origin=all".into(), vec!["kept"], 2),
        (
            "origin=all&from=2026-12-10T10:30:00Z".into(),
            vec!["kept"],
            1,
        ),
        ("origin=all&from=2026-12-10T12:30:00Z".into(), vec![], 0),
        ("origin=all&host=nobody".into(), vec![], 2),
        ("origin=all&project=global".into(), vec!["kept"], 2),
        (
            format!("origin=all&project={}", pct(&odir.to_string_lossy())),
            vec![],
            0,
        ),
    ] {
        let a = decisions_ok(&mut c, &q);
        assert_eq!(statements_of(&a), want_list, "{q:?}: {a}");
        assert_eq!(left_out(&a), (forgotten, 0), "{q:?}: {a}");
        let body = a.to_string();
        assert!(!body.contains("forgotten approved"), "{body}");
    }
}

/// R6: a candidate whose content cannot be decrypted, is not an object,
/// or lacks `statement` is not listed; it is counted as unreadable when it
/// passes the clear filters (origin, from, store). The answer is 200.
#[test]
fn r6_unreadable_counted() {
    let mut fx = Fx::new();
    fx.stop();
    let mut no_statement = approved("x", "cc", "s2", "t2");
    no_statement
        .as_object_mut()
        .expect("object")
        .remove("statement");
    let ids = seed(
        &fx,
        &global(&fx),
        &[
            (OAP, day("10:00"), approved("damaged", "cc", "s1", "t1")),
            (OAP, day("11:00"), no_statement),
            (OAP, day("12:00"), json!(["not", "an", "object"])),
            (OAP, day("13:00"), approved("readable", "cc", "s4", "t4")),
            (
                AO,
                day("14:00"),
                assistant("damaged assistant", "cc", "s5", "t5"),
            ),
        ],
    );
    damage_key(&fx, &global(&fx), &ids[0]);
    damage_key(&fx, &global(&fx), &ids[4]);
    fx.start();
    let mut c = fx.conn();
    for (q, unreadable) in [
        ("", 3),
        ("origin=all", 4),
        ("from=2026-12-10T11:30:00Z", 1),
        ("origin=all&from=2026-12-10T11:30:00Z", 2),
        ("project=global", 3),
    ] {
        let a = decisions_ok(&mut c, q);
        assert_eq!(statements_of(&a), vec!["readable"], "{q}: {a}");
        assert_eq!(left_out(&a), (0, unreadable), "{q}: {a}");
    }
}

/// R6: an undecryptable candidate's host cannot be read, so the `host`
/// filter does not stop it being counted.
#[test]
fn r6_undecryptable_counted_whatever_the_host_filter() {
    let mut fx = Fx::new();
    fx.stop();
    let ids = seed(
        &fx,
        &global(&fx),
        &[
            (OAP, day("10:00"), approved("damaged", "cc", "s1", "t1")),
            (OAP, day("11:00"), approved("readable", "cc", "s2", "t2")),
        ],
    );
    damage_key(&fx, &global(&fx), &ids[0]);
    fx.start();
    let mut c = fx.conn();
    let a = decisions_ok(&mut c, "host=nobody");
    assert!(list(&a).is_empty(), "{a}");
    assert_eq!(left_out(&a), (0, 1), "{a}");
    let a = decisions_ok(&mut c, "host=cc");
    assert_eq!(statements_of(&a), vec!["readable"]);
    assert_eq!(left_out(&a), (0, 1), "{a}");
}

/// R6: a registered store that is not open is named in `stores_not_open`
/// (unless the `project` filter excludes it); the answer is still 200 and
/// lists the open stores.
#[test]
fn r6_store_not_open_named() {
    let mut fx = Fx::new();
    fx.stop();
    let gone = project_db(&fx, "gone", 0);
    let gdir = fx.dir.path().join("gone");
    let kept = project_db(&fx, "kept", 0);
    let kdir = fx.dir.path().join("kept");
    seed(
        &fx,
        &global(&fx),
        &[(OAP, day("10:00"), approved("in global", "cc", "s1", "t1"))],
    );
    seed(
        &fx,
        &kept,
        &[(OAP, day("11:00"), approved("in kept", "cc", "s2", "t2"))],
    );
    std::fs::remove_file(&gone).expect("rm");
    fx.start();
    assert!(
        !store_health(&fx.health(), &gone).open,
        "precondition: the project store is not open"
    );
    let mut c = fx.conn();

    let a = decisions_ok(&mut c, "");
    assert_eq!(statements_of(&a), vec!["in kept", "in global"], "{a}");
    let sno = a["stores_not_open"].as_array().expect("stores_not_open");
    assert_eq!(sno.len(), 1, "{a}");
    assert!(is_dir_of(&sno[0], &gdir), "{a}");

    let a = decisions_ok(&mut c, &format!("project={}", pct(&gdir.to_string_lossy())));
    assert!(list(&a).is_empty(), "{a}");
    let sno = a["stores_not_open"].as_array().expect("stores_not_open");
    assert_eq!(sno.len(), 1, "{a}");
    assert!(is_dir_of(&sno[0], &gdir), "{a}");

    for q in [
        "project=global".to_string(),
        format!("project={}", pct(&kdir.to_string_lossy())),
    ] {
        let a = decisions_ok(&mut c, &q);
        assert_eq!(a["stores_not_open"], json!([]), "{q}: {a}");
        assert_eq!(list(&a).len(), 1, "{q}: {a}");
    }
}

// ---------------------------------------------------------------- review (V1 independent review; regression tests written before the fixes)

/// Review L6, C4: equal `recorded_at` in `global.db` and a project store:
/// `global.db` first.
#[test]
fn review_c4_tie_across_stores_global_first() {
    let mut fx = Fx::new();
    fx.stop();
    let pa = project_db(&fx, "pa", 0);
    seed(
        &fx,
        &pa,
        &[(OAP, day("10:00"), approved("in project", "cc", "s2", "t2"))],
    );
    seed(
        &fx,
        &global(&fx),
        &[(OAP, day("10:00"), approved("in global", "cc", "s1", "t1"))],
    );
    fx.start();
    let mut c = fx.conn();
    assert_eq!(
        statements_of(&decisions_ok(&mut c, "")),
        vec!["in global", "in project"]
    );
}

/// Review L6, C4: equal `recorded_at` within one store: the later store
/// sequence first.
#[test]
fn review_c4_tie_within_a_store_later_sequence_first() {
    let mut fx = Fx::new();
    fx.stop();
    seed(
        &fx,
        &global(&fx),
        &[
            (
                OAP,
                day("10:00"),
                approved("written first", "cc", "s1", "t1"),
            ),
            (
                OAP,
                day("10:00"),
                approved("written second", "cc", "s1", "t2"),
            ),
        ],
    );
    fx.start();
    let mut c = fx.conn();
    assert_eq!(
        statements_of(&decisions_ok(&mut c, "")),
        vec!["written second", "written first"]
    );
}

/// Review L3: `project` given through a symlink or with `..` selects the
/// same registered project (compared after resolving), not a silent empty
/// list.
#[test]
fn review_l3_project_through_symlink_and_dotdot() {
    let mut fx = Fx::new();
    fx.stop();
    let pa = project_db(&fx, "pa", 0);
    let dir = fx.dir.path().join("pa");
    seed(
        &fx,
        &pa,
        &[(OAP, day("10:00"), approved("in pa", "cc", "s2", "t2"))],
    );
    let link = fx.dir.path().join("pa-link");
    std::os::unix::fs::symlink(&dir, &link).expect("symlink");
    std::fs::create_dir_all(dir.join("sub")).expect("mkdir sub");
    fx.start();
    let mut c = fx.conn();
    for p in [
        link.to_string_lossy().into_owned(),
        format!("{}/sub/..", dir.to_string_lossy()),
        format!("{}/", dir.to_string_lossy()),
    ] {
        let a = decisions_ok(&mut c, &format!("project={}", pct(&p)));
        assert_eq!(statements_of(&a), vec!["in pa"], "project={p}: {a}");
    }
}

/// Review L5, C1: a `decision.proposed` with no content at all is not a
/// candidate: not listed and not counted as forgotten.
#[test]
fn review_l5_contentless_proposal_not_counted_forgotten() {
    use phrone_core::store::NewEvent;
    let mut fx = Fx::new();
    fx.stop();
    seed(
        &fx,
        &global(&fx),
        &[(OAP, day("10:00"), approved("real one", "cc", "s1", "t1"))],
    );
    {
        let mut s = open_store(&fx, &global(&fx), &day("11:00"));
        s.append(NewEvent {
            kind: "decision.proposed".into(),
            actor: phroned_actor(),
            provenance: "engine".into(),
            occurred_at: None,
            body: json!({"object_id": "dec_contentless1", "transition": 1, "origin": OAP}),
        })
        .unwrap_or_else(|e| panic!("append: {e:?}"));
    }
    rebaseline(&fx, &global(&fx));
    fx.start();
    let mut c = fx.conn();
    let a = decisions_ok(&mut c, "");
    assert_eq!(a["stores_not_open"], json!([]), "precondition: open: {a}");
    assert_eq!(statements_of(&a), vec!["real one"], "{a}");
    assert_eq!(left_out(&a), (0, 0), "{a}");
}
