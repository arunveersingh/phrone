//! specs/E1a design §1 (`core/src/turnlog.rs`), R1, R14: the turn log
//! gives its sessions and one session's turns, with the time each turn was
//! recorded (from the event header), and leaves out forgotten turns.
//!
//! Written by the test author from the spec only.
//!
//! Assumed signatures (design §1 names them, not their types):
//! - `TurnLog::sessions(&self)` → something iterable of `(host, session_id)`
//!   pairs whose parts have `to_string()` (`Vec<(String, String)>` or an
//!   iterator of `(&str, &str)`), not a `Result` (`sessions_of`);
//! - `TurnLog::session_turns(&self, host: &str, session: &str) ->
//!   Result<Vec<StoredTurn>, TurnLogError>` (it decrypts);
//! - `StoredTurn.recorded_at: String`, RFC 3339 as in the header.

mod common;

use std::path::PathBuf;

use common::*;
use phrone_core::store::{NewEvent, Store};
use phrone_core::turnlog::{NewTurn, Role, Standing, TurnLog, subject};
use serde_json::json;

struct Fx {
    _dir: tempfile::TempDir,
    db: PathBuf,
    keys: PathBuf,
    opens: u32,
}

impl Fx {
    fn new() -> Fx {
        let dir = tempfile::Builder::new()
            .prefix("phrone-e1a-sessions-")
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

    fn store(&mut self) -> Store {
        self.opens += 1;
        keyed_store_at(&self.db, &self.keys, &format!("s{}x", self.opens))
    }

    fn open(&mut self) -> TurnLog {
        let s = self.store();
        TurnLog::open(s).unwrap_or_else(|e| panic!("TurnLog::open: {e:?}"))
    }
}

fn turn(id: &str, host: &str, session: &str, role: Role, text: &str) -> NewTurn {
    let standing = match role {
        Role::Owner => Standing::HumanObserved,
        Role::Agent => Standing::Agent,
    };
    NewTurn {
        turn_id: id.to_string(),
        host: host.to_string(),
        session_id: session.to_string(),
        project: "/work/p1".to_string(),
        role,
        text: text.to_string(),
        standing,
        caller: json!({"verified": true}),
    }
}

/// The one place `sessions()` is called (see the header for its type).
fn sessions_of(tl: &TurnLog) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = tl
        .sessions()
        .into_iter()
        .map(|(h, s)| (h.to_string(), s.to_string()))
        .collect();
    v.sort();
    v
}

fn ids(turns: &[phrone_core::turnlog::StoredTurn]) -> Vec<String> {
    turns.iter().map(|t| t.turn_id.clone()).collect()
}

/// Design §1: every `(host, session_id)` with at least one turn, an
/// agent-only session included (unlike `owner_sessions`); rebuilt at open.
#[test]
fn sessions_lists_every_session_with_a_turn() {
    let mut fx = Fx::new();
    {
        let mut tl = fx.open();
        assert!(sessions_of(&tl).is_empty(), "an empty log has no session");
        tl.append(turn("a1", "cc", "s1", Role::Owner, "hello"))
            .expect("append");
        tl.append(turn("a2", "cc", "s-agent", Role::Agent, "only the agent"))
            .expect("append");
        tl.append(turn("a3", "kiro", "s1", Role::Agent, "same id, other host"))
            .expect("append");
        tl.append(turn("a4", "cc", "s1", Role::Agent, "reply"))
            .expect("append");
        let want = vec![
            ("cc".to_string(), "s-agent".to_string()),
            ("cc".to_string(), "s1".to_string()),
            ("kiro".to_string(), "s1".to_string()),
        ];
        assert_eq!(sessions_of(&tl), want, "after appends");
    }
    let tl = fx.open();
    assert_eq!(sessions_of(&tl).len(), 3, "rebuilt at open");
    let mut once = sessions_of(&tl);
    once.dedup();
    assert_eq!(once.len(), 3, "each session once");
}

/// Design §1: one session's turns, in store order, decrypted; other
/// sessions and other hosts left out.
#[test]
fn session_turns_in_store_order() {
    let mut fx = Fx::new();
    let mut tl = fx.open();
    tl.append(turn("a", "cc", "s1", Role::Owner, "first"))
        .expect("append");
    tl.append(turn("b", "cc", "s2", Role::Owner, "other session"))
        .expect("append");
    tl.append(turn("c", "cc", "s1", Role::Agent, "second"))
        .expect("append");
    tl.append(turn("d", "kiro", "s1", Role::Owner, "other host"))
        .expect("append");
    tl.append(turn("e", "cc", "s1", Role::Owner, "third"))
        .expect("append");
    let s1 = tl.session_turns("cc", "s1").expect("session_turns");
    assert_eq!(ids(&s1), vec!["a", "c", "e"]);
    let texts: Vec<&str> = s1.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(texts, vec!["first", "second", "third"]);
    assert_eq!(s1[1].role, Role::Agent);
    assert_eq!(s1[1].standing, Standing::Agent);
    assert!(s1.windows(2).all(|w| w[0].seq < w[1].seq), "store order");
    assert_eq!(
        ids(&tl.session_turns("kiro", "s1").expect("kiro")),
        vec!["d"]
    );
    assert!(
        tl.session_turns("cc", "nope").expect("unknown").is_empty(),
        "an unknown session has no turns"
    );
    // After reopening, the same.
    drop(tl);
    let tl = fx.open();
    assert_eq!(
        ids(&tl.session_turns("cc", "s1").expect("reopened")),
        vec!["a", "c", "e"]
    );
}

/// Design §1, R1: `recorded_at` is the header's recorded time (the store
/// clock), not the time the turn occurred; `turns()` carries it too.
#[test]
fn recorded_at_comes_from_the_header() {
    let mut fx = Fx::new();
    let mut tl = fx.open();
    tl.append(turn("a", "cc", "s1", Role::Owner, "now"))
        .expect("append");
    tl.append_at(
        turn("b", "cc", "s1", Role::Agent, "occurred long ago"),
        Some("2020-01-02T03:04:05.000Z".to_string()),
    )
    .expect("append_at");
    let s1 = tl.session_turns("cc", "s1").expect("session_turns");
    assert_eq!(s1.len(), 2);
    for t in &s1 {
        assert_eq!(t.recorded_at, T0, "turn {}: the store clock", t.turn_id);
    }
    let all = tl.turns().expect("turns");
    assert!(all.iter().all(|t| t.recorded_at == T0));
}

/// R14: a session whose text was forgotten is left out as if it did not
/// exist; reading it, or any other session, never fails because of it.
#[test]
fn forgotten_turns_are_left_out() {
    let mut fx = Fx::new();
    {
        let mut tl = fx.open();
        tl.append(turn("a", "cc", "s1", Role::Agent, "I recommend X"))
            .expect("append");
        tl.append(turn("b", "cc", "s2", Role::Owner, "kept one"))
            .expect("append");
        tl.append(turn("c", "cc", "s1", Role::Owner, "yes"))
            .expect("append");
        tl.append(turn("d", "cc", "s2", Role::Agent, "kept two"))
            .expect("append");
    }
    {
        let mut store = fx.store();
        store
            .forget(
                &subject("cc", "s1"),
                NewEvent {
                    kind: "content.forgotten".into(),
                    actor: json!({"type": "cli", "id": "phrone-tests@0.0.0"}),
                    provenance: "human_explicit".into(),
                    occurred_at: None,
                    body: json!({}),
                },
            )
            .expect("forget")
            .expect("something was forgotten");
    }
    let tl = fx.open();
    let s1 = tl
        .session_turns("cc", "s1")
        .unwrap_or_else(|e| panic!("a forgotten session must not fail: {e:?}"));
    assert!(s1.is_empty(), "forgotten turns are left out: {s1:?}");
    let s2 = tl.session_turns("cc", "s2").expect("s2");
    assert_eq!(ids(&s2), vec!["b", "d"]);
    // Listing the sessions does not fail either.
    let listed = sessions_of(&tl);
    assert!(listed.contains(&("cc".to_string(), "s2".to_string())));
}

/// Mutation run 2: `live_turns()` gives every turn still there, in store
/// order, leaving out forgotten ones; `turns()` (every turn) still fails
/// on a forgotten text, as before E1a.
#[test]
fn live_turns_skip_forgotten_and_turns_still_fails() {
    let mut fx = Fx::new();
    {
        let mut tl = fx.open();
        tl.append(turn("a", "cc", "s1", Role::Agent, "I recommend X"))
            .expect("append");
        tl.append(turn("b", "cc", "s2", Role::Owner, "kept one"))
            .expect("append");
        tl.append(turn("c", "kiro", "s3", Role::Agent, "kept two"))
            .expect("append");
    }
    let before = fx.open().live_turns().expect("live_turns");
    assert_eq!(ids(&before.turns), vec!["a", "b", "c"]);
    assert!(before.unreadable.is_empty());
    {
        let mut store = fx.store();
        store
            .forget(
                &subject("cc", "s1"),
                NewEvent {
                    kind: "content.forgotten".into(),
                    actor: json!({"type": "cli", "id": "phrone-tests@0.0.0"}),
                    provenance: "human_explicit".into(),
                    occurred_at: None,
                    body: json!({}),
                },
            )
            .expect("forget")
            .expect("something was forgotten");
    }
    let tl = fx.open();
    let live = tl
        .live_turns()
        .unwrap_or_else(|e| panic!("a forgotten turn must not fail live_turns: {e:?}"));
    assert_eq!(ids(&live.turns), vec!["b", "c"]);
    assert!(live.unreadable.is_empty(), "forgotten is not unreadable");
    assert!(
        tl.turns().is_err(),
        "turns() reads every turn and fails on a forgotten text"
    );
}

/// Decision 064 (E1a R14b): a turn whose content cannot be decrypted (its
/// session key damaged in keys.db) is left out of `live_turns()` and its
/// sequence number reported; the other sessions are read. `turns()` still
/// fails on it.
#[test]
fn live_turns_leave_out_and_report_unreadable_content() {
    let mut fx = Fx::new();
    let seqs: Vec<u64> = {
        let mut tl = fx.open();
        [
            turn("a", "cc", "s1", Role::Agent, "I recommend X"),
            turn("b", "cc", "s2", Role::Owner, "kept one"),
            turn("c", "cc", "s1", Role::Owner, "yes"),
            turn("d", "cc", "s2", Role::Agent, "kept two"),
        ]
        .into_iter()
        .map(|t| tl.append(t).expect("append").seq)
        .collect()
    };
    let raw = rusqlite::Connection::open(&fx.keys).expect("keys.db");
    let n = raw
        .execute(
            "UPDATE keys SET wrapped = randomblob(60) WHERE subject = ?1",
            [subject("cc", "s1")],
        )
        .expect("damage the key of cc/s1");
    assert_eq!(n, 1, "precondition: one key row for cc/s1");
    drop(raw);
    let tl = fx.open();
    let live = tl
        .live_turns()
        .unwrap_or_else(|e| panic!("an unreadable turn must not fail live_turns: {e:?}"));
    assert_eq!(ids(&live.turns), vec!["b", "d"]);
    assert_eq!(live.unreadable, vec![seqs[0], seqs[2]]);
    assert!(tl.turns().is_err(), "turns() still fails on it");
}
