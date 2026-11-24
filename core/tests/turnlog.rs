//! specs/D1 R15 (turn log encrypted; decisions 039 §2, 052 Q3; T16), R12
//! and R13 (ids and counts rebuilt at open), design §4 (`turns.db`: one
//! `turn.captured` event per turn; provenance `human_observed` only for
//! standing `HumanObserved`, else `platform`; metadata in clear).

mod common;

use std::path::{Path, PathBuf};

use common::*;
use phrone_core::store::Store;
use phrone_core::turnlog::{NewTurn, Role, Standing, TurnLog, TurnLogError};
use serde_json::{Value, json};

struct Fx {
    _dir: tempfile::TempDir,
    db: PathBuf,
    keys: PathBuf,
    opens: u32,
}

impl Fx {
    fn new() -> Fx {
        let dir = tempfile::Builder::new()
            .prefix("phrone-d1-turns-")
            .tempdir()
            .expect("temp dir");
        let db = dir.path().join("turns.db");
        let keys = dir.path().join("keys.db");
        Fx {
            _dir: dir,
            db,
            keys,
            opens: 0,
        }
    }

    fn open(&mut self) -> TurnLog {
        self.opens += 1;
        let store = keyed_store_at(&self.db, &self.keys, &format!("t{}x", self.opens));
        match TurnLog::open(store) {
            Ok(t) => t,
            Err(e) => panic!("TurnLog::open: {e:?}"),
        }
    }
}

fn caller() -> Value {
    json!({"uid": 501, "pid": 4242, "exe": "/opt/phrone/phrone", "exe_sha256": "ab", "verified": true, "conn_id": 1, "conn_seq": 1})
}

fn turn(
    id: &str,
    host: &str,
    session: &str,
    role: Role,
    standing: Standing,
    text: &str,
) -> NewTurn {
    NewTurn {
        turn_id: id.to_string(),
        host: host.to_string(),
        session_id: session.to_string(),
        project: "/work/p1".to_string(),
        role,
        text: text.to_string(),
        standing,
        caller: caller(),
    }
}

fn secret(tag: &str) -> String {
    format!("phrone-d1-turn-secret-{tag}-\u{00e9}")
}

fn statements(store: &Store) -> Vec<Value> {
    store
        .stored()
        .expect("stored")
        .into_iter()
        .map(|(_, b)| serde_json::from_slice(&b).expect("json"))
        .collect()
}

fn subjects(keys: &Path) -> Vec<String> {
    let c = raw(keys);
    let mut st = c
        .prepare("SELECT subject FROM keys ORDER BY subject")
        .expect("prepare");
    st.query_map([], |r| r.get(0))
        .expect("query")
        .map(|r| r.expect("row"))
        .collect()
}

#[test]
fn text_not_in_files_after_append() {
    let mut fx = Fx::new();
    let s = secret("a");
    {
        let mut tl = fx.open();
        tl.append(turn(
            "t1",
            "cc",
            "s1",
            Role::Owner,
            Standing::HumanObserved,
            &s,
        ))
        .expect("append");
        tl.append(turn(
            "t2",
            "cc",
            "s1",
            Role::Agent,
            Standing::Agent,
            &secret("b"),
        ))
        .expect("append");
        assert!(!tl.store().plaintext_in_files(&s).expect("scan"));
        assert!(!tl.store().plaintext_in_files(&secret("b")).expect("scan"));
    }
    // Independent scan of turns.db, keys.db and their side files.
    for p in [&fx.db, &fx.keys] {
        assert_eq!(file_holding(p, s.as_bytes()), None, "plaintext in {p:?}");
        assert_eq!(file_holding(p, secret("b").as_bytes()), None);
    }
}

#[test]
fn text_round_trips_and_key_is_per_session() {
    let mut fx = Fx::new();
    {
        let mut tl = fx.open();
        tl.append(turn(
            "t1",
            "cc",
            "s1",
            Role::Owner,
            Standing::HumanObserved,
            "one",
        ))
        .expect("append");
        tl.append(turn(
            "t2",
            "cc",
            "s2",
            Role::Owner,
            Standing::HumanObserved,
            "two",
        ))
        .expect("append");
        tl.append(turn(
            "t3",
            "kiro",
            "s1",
            Role::Owner,
            Standing::Unverified,
            "three",
        ))
        .expect("append");
        tl.append(turn("t4", "cc", "s1", Role::Agent, Standing::Agent, "four"))
            .expect("append");
    }
    let tl = fx.open();
    let ts = tl.turns().expect("turns");
    let got: Vec<(&str, &str, &str, &str, Role, Standing)> = ts
        .iter()
        .map(|t| {
            (
                t.turn_id.as_str(),
                t.host.as_str(),
                t.session_id.as_str(),
                t.text.as_str(),
                t.role,
                t.standing,
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (
                "t1",
                "cc",
                "s1",
                "one",
                Role::Owner,
                Standing::HumanObserved
            ),
            (
                "t2",
                "cc",
                "s2",
                "two",
                Role::Owner,
                Standing::HumanObserved
            ),
            (
                "t3",
                "kiro",
                "s1",
                "three",
                Role::Owner,
                Standing::Unverified
            ),
            ("t4", "cc", "s1", "four", Role::Agent, Standing::Agent),
        ]
    );
    assert!(
        ts.iter()
            .all(|t| t.project == "/work/p1" && t.caller == caller())
    );
    // One content key per (host, session).
    assert_eq!(
        subjects(&fx.keys),
        vec![
            "turn:cc:s1".to_string(),
            "turn:cc:s2".to_string(),
            "turn:kiro:s1".to_string()
        ]
    );
    // Each event's content key is its session's key, and they differ.
    let st = statements(tl.store());
    let key_of = |i: usize| st[i]["predicate"]["header"]["payload_key_id"].clone();
    assert_eq!(key_of(0), key_of(3), "same session, same key");
    assert_ne!(key_of(0), key_of(1), "other session, other key");
    assert_ne!(key_of(0), key_of(2), "other host, other key");
}

#[test]
fn metadata_in_clear_kind_and_provenance() {
    let mut fx = Fx::new();
    let tl = {
        let mut tl = fx.open();
        for (i, standing) in [
            Standing::HumanObserved,
            Standing::Unverified,
            Standing::OverCap,
            Standing::Agent,
        ]
        .into_iter()
        .enumerate()
        {
            let role = if standing == Standing::Agent {
                Role::Agent
            } else {
                Role::Owner
            };
            tl.append(turn(&format!("t{i}"), "cc", "s1", role, standing, "x"))
                .expect("append");
        }
        tl
    };
    let st = statements(tl.store());
    assert_eq!(st.len(), 4, "one event per turn");
    let want = [
        ("human_observed", "human_observed", "owner"),
        ("platform", "unverified", "owner"),
        ("platform", "over_cap", "owner"),
        ("platform", "agent", "agent"),
    ];
    for (s, (prov, standing, role)) in st.iter().zip(want) {
        let h = &s["predicate"]["header"];
        let b = &s["predicate"]["body"];
        assert_eq!(h["kind"], "turn.captured");
        assert_eq!(h["provenance"], prov, "{s}");
        assert_eq!(b["standing"], standing, "{s}");
        assert_eq!(b["role"], role, "{s}");
        assert_eq!(b["host"], "cc");
        assert_eq!(b["session_id"], "s1");
        assert_eq!(b["project"], "/work/p1");
        assert_eq!(b["caller"], caller());
        assert!(b["turn_id"].is_string());
        assert!(b.get("text").is_none(), "text in clear: {b}");
    }
    tl.store().verify().expect("chain verifies");
}

#[test]
fn open_rebuilds_ids_and_counts() {
    let mut fx = Fx::new();
    let (e1, e2) = {
        let mut tl = fx.open();
        let a = tl
            .append(turn(
                "t1",
                "cc",
                "s1",
                Role::Owner,
                Standing::HumanObserved,
                "a",
            ))
            .expect("append");
        let b = tl
            .append(turn(
                "t2",
                "cc",
                "s1",
                Role::Owner,
                Standing::HumanObserved,
                "b",
            ))
            .expect("append");
        tl.append(turn(
            "t3",
            "cc",
            "s1",
            Role::Owner,
            Standing::Unverified,
            "c",
        ))
        .expect("append");
        tl.append(turn("t4", "cc", "s1", Role::Owner, Standing::OverCap, "d"))
            .expect("append");
        tl.append(turn("t5", "cc", "s1", Role::Agent, Standing::Agent, "e"))
            .expect("append");
        tl.append(turn(
            "t6",
            "cc",
            "s2",
            Role::Owner,
            Standing::HumanObserved,
            "f",
        ))
        .expect("append");
        assert_eq!(tl.owner_turns("cc", "s1"), 2);
        (a.event_id, b.event_id)
    };
    let mut tl = fx.open();
    assert_eq!(tl.event_of("t1"), Some(e1.clone()));
    assert_eq!(tl.event_of("t2"), Some(e2));
    assert_eq!(tl.event_of("nope"), None);
    // Only HumanObserved owner turns count, per (host, session).
    assert_eq!(tl.owner_turns("cc", "s1"), 2);
    assert_eq!(tl.owner_turns("cc", "s2"), 1);
    assert_eq!(tl.owner_turns("kiro", "s1"), 0);
    // A known turn id is refused after reopen, naming the stored event.
    let before = tl.store().verify().expect("verify").count;
    match tl.append(turn(
        "t1",
        "cc",
        "s9",
        Role::Owner,
        Standing::HumanObserved,
        "again",
    )) {
        Err(TurnLogError::Duplicate { event_id }) => assert_eq!(event_id, e1),
        Err(e) => panic!("expected Duplicate, got {e:?}"),
        Ok(a) => panic!("expected Duplicate, got a new event {}", a.event_id),
    }
    assert_eq!(tl.store().verify().expect("verify").count, before);
    assert_eq!(tl.owner_turns("cc", "s9"), 0);
}

#[test]
fn duplicate_refused_in_same_open() {
    let mut fx = Fx::new();
    let mut tl = fx.open();
    let a = tl
        .append(turn(
            "t1",
            "cc",
            "s1",
            Role::Owner,
            Standing::HumanObserved,
            "a",
        ))
        .expect("append");
    match tl.append(turn(
        "t1",
        "cc",
        "s1",
        Role::Owner,
        Standing::HumanObserved,
        "a",
    )) {
        Err(TurnLogError::Duplicate { event_id }) => assert_eq!(event_id, a.event_id),
        Err(e) => panic!("expected Duplicate, got {e:?}"),
        Ok(a) => panic!("expected Duplicate, got a new event {}", a.event_id),
    }
    assert_eq!(tl.owner_turns("cc", "s1"), 1);
    assert_eq!(tl.turns().expect("turns").len(), 1);
}

#[test]
fn open_refuses_a_broken_chain() {
    let mut fx = Fx::new();
    {
        let mut tl = fx.open();
        tl.append(turn(
            "t1",
            "cc",
            "s1",
            Role::Owner,
            Standing::HumanObserved,
            "a",
        ))
        .expect("append");
        tl.append(turn(
            "t2",
            "cc",
            "s1",
            Role::Owner,
            Standing::HumanObserved,
            "b",
        ))
        .expect("append");
    }
    let c = raw(&fx.db);
    drop_triggers(&c);
    let mut st = statement(&c, 1);
    st["predicate"]["body"]["host"] = json!("kiro");
    put_bytes(&c, 1, &phrone_core::jcs::canonical(&st));
    drop(c);
    let store = keyed_store_at(&fx.db, &fx.keys, "bad");
    assert!(
        TurnLog::open(store).is_err(),
        "TurnLog::open accepted a chain that does not verify"
    );
}
