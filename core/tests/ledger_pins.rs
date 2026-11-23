//! Behaviours the spec states that mutation testing found unpinned (round 4):
//! R12/R13 `recall` of a non-question, R3 on replay (kind prefix of a
//! created id), design "Layout" (actor column of the core's tables), R7
//! (applies only to a step that makes a decision active), spec 8b point 12.

#[allow(dead_code)]
#[path = "../../tests/models/mod.rs"]
mod models;

mod common;
mod ledger_common;

use std::path::Path;

use common::{hex, keyed_store, raw, sha256};
use ledger_common::*;
use phrone_core::ledger::{Ledger, LedgerError, Write};
use phrone_core::objects::{self, LinkType, ObjectKind};
use serde_json::{Value, json};

// ---------------------------------------------------------------------------
// 1. R12/R13: recall of an id that is not a question is None.
// ---------------------------------------------------------------------------

#[test]
fn r13_recall_of_a_non_question_is_none() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let w = fx.wording();
    let d = fx.active_decision();
    let d2 = fx.active_decision();
    let a = fx.confirmed_link(LinkType::Answers, &d, &q);
    // Confirmed links from active decisions to non-questions.
    fx.confirmed_link(LinkType::Follows, &d, &d2);
    fx.confirmed_link(LinkType::Follows, &d, &w);
    fx.confirmed_link(LinkType::Follows, &d2, &d);
    assert_eq!(fx.l.recall(&q), Some(d.clone()), "control");
    for id in [
        d.as_str(),
        d2.as_str(),
        w.as_str(),
        a.as_str(),
        "q_unknown",
        "nope",
        "",
    ] {
        assert_eq!(fx.l.recall(id), None, "recall({id}) must be None");
    }
}

// ---------------------------------------------------------------------------
// 2. R3 on replay: a created id with the wrong kind prefix is refused.
// ---------------------------------------------------------------------------

/// Append a chain-valid copy of `st` (a stored statement) with a new event id
/// and body; the header keeps its kind, actor, provenance and payload key.
fn append_copy(path: &Path, event_id: &str, st: &Value, body: Value) -> u64 {
    let conn = raw(path);
    let (last_seq, last_bytes): (i64, Vec<u8>) = conn
        .query_row(
            "SELECT seq, bytes FROM events ORDER BY seq DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("last row");
    let mut st = st.clone();
    st["predicate"]["header"]["event_id"] = json!(event_id);
    st["predicate"]["header"]["prev"] = json!(hex(&sha256(&last_bytes)));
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
    .expect("insert");
    u64::try_from(seq).expect("seq")
}

/// A log with one creation of `kind`; then a copy of that creation under
/// `new_id` is appended and the log replayed.
fn replay_creation_as(wording: bool, new_id: &str) -> (u64, Result<Ledger, LedgerError>) {
    let mut fx = Fx::new();
    let w = if wording {
        fx.wording_w("pin-create")
    } else {
        fx.decision_w("pin-create")
    };
    let st = statement(&fx.l, w.seq);
    let (r, dir, path, _) = fx.try_reopen();
    drop(r.expect("replays"));
    let mut body = st["predicate"]["body"].clone();
    body["object_id"] = json!(new_id);
    let seq = append_copy(&path, "evt_pin1", &st, body);
    let r = Ledger::open(keyed_store(&path, "p"));
    // Keep the temp dir alive until open has run.
    drop(dir);
    (seq, r)
}

#[test]
fn r3_replay_refuses_a_created_id_with_the_wrong_prefix() {
    // Controls: a fresh, long id with the right prefix replays.
    for (wording, good) in [(false, "dec_abcdef0123"), (true, "qi_abcdef0123")] {
        let (_, r) = replay_creation_as(wording, good);
        let l = r.unwrap_or_else(|e| panic!("control {good}: {e:?}"));
        assert!(l.object(good).is_some(), "control {good} is an object");
    }
    let bad_decision = [
        "q_abcdef0123",
        "qi_abcdef0123",
        "fact_abcdef0123",
        "lnk_abcdef0123",
        "evt_abcdef0123",
        "abcdef0123456",
        "dec",
    ];
    let bad_wording = ["q_abcdef0123", "dec_abcdef0123", "evt_abcdef0123"];
    for (wording, ids) in [(false, &bad_decision[..]), (true, &bad_wording[..])] {
        for id in ids {
            let (seq, r) = replay_creation_as(wording, id);
            match r {
                Err(LedgerError::Replay { seq: s, .. }) => {
                    assert_eq!(s, seq, "{id}: must name the creation")
                }
                Err(e) => panic!("{id}: expected Replay, got {e:?}"),
                Ok(_) => panic!("{id}: a creation with the wrong prefix was replayed"),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 3. Design "Layout": the actor column of the core's tables.
// ---------------------------------------------------------------------------

const KINDS: [ObjectKind; 5] = [
    ObjectKind::Decision,
    ObjectKind::Question,
    ObjectKind::Wording,
    ObjectKind::Fact,
    ObjectKind::Link,
];

fn reference(kind: ObjectKind) -> &'static models::Machine {
    models::machine(match kind {
        ObjectKind::Decision => models::ObjectKind::Decision,
        ObjectKind::Question => models::ObjectKind::Question,
        ObjectKind::Wording => models::ObjectKind::Wording,
        ObjectKind::Fact => models::ObjectKind::Fact,
        ObjectKind::Link => models::ObjectKind::Link,
    })
}

/// Every step, derived ones included, has the reference actor. Compared by
/// name (`You`, `Phrone`, `World`, `YouDelete`).
#[test]
fn tables_match_the_reference_actors_row_by_row() {
    let mut compared = 0;
    for kind in KINDS {
        for t in reference(kind).transitions {
            let got = objects::actor(kind, t.n)
                .unwrap_or_else(|| panic!("{kind:?} #{}: no actor in the core", t.n));
            assert_eq!(
                format!("{got:?}"),
                format!("{:?}", t.actor),
                "{kind:?} #{} ({} → {})",
                t.n,
                t.from,
                t.to
            );
            compared += 1;
        }
        for n in [0u8, 10, 99, u8::MAX] {
            assert!(objects::actor(kind, n).is_none(), "{kind:?} #{n}");
        }
    }
    assert_eq!(
        compared,
        // Decision: 12 rows + 2 of decision 046 (R18m).
        14 + 7 + 4 + 10 + 6,
        "every reference row compared"
    );
}

// ---------------------------------------------------------------------------
// 4. R7 applies only to a step that makes a decision active.
// ---------------------------------------------------------------------------

/// Q answered by D1; D2 proposed with a confirmed `answers` link to Q.
fn second_candidate(fx: &mut Fx) -> (String, String, String) {
    let q = fx.open_question();
    let d1 = fx.active_decision();
    fx.confirmed_link(LinkType::Answers, &d1, &q);
    let d2 = fx.decision();
    fx.confirmed_link(LinkType::Answers, &d2, &q);
    (q, d1, d2)
}

#[test]
fn r7_a_second_candidate_can_still_be_rejected() {
    let mut fx = Fx::new();
    let (q, d1, d2) = second_candidate(&mut fx);
    fx.refused(Write::DecisionConfirmed { id: d2.clone() }, HUMAN); // control: R7
    fx.ok(Write::DecisionRejected { id: d2.clone() }, HUMAN);
    assert_eq!(fx.state(&d2), "Rejected");
    assert_eq!(fx.l.recall(&q), Some(d1));
}

/// Steps that do not make a decision active are never refused by R7, while
/// the question has an active answer and another decision answers it.
#[test]
fn r7_steps_that_do_not_activate_are_not_refused() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    // D2 answered Q first, then was superseded: its answers link is History.
    let d2 = fx.active_decision();
    fx.confirmed_link(LinkType::Answers, &d2, &q);
    let by = fx.active_decision(); // R22: an Active partner
    fx.ok(Write::DecisionSuperseded { id: d2.clone(), by }, HUMAN);
    // D1 answers Q now.
    let d1 = fx.active_decision();
    fx.confirmed_link(LinkType::Answers, &d1, &q);
    assert_eq!(fx.l.recall(&q), Some(d1.clone()));
    // A proposed D3 with a confirmed answers link to Q.
    let d3 = fx.decision();
    fx.confirmed_link(LinkType::Answers, &d3, &q);
    // Forget-level delete of the superseded D2 (Superseded → Deleted).
    fx.ok(Write::DecisionForgotten { id: d2.clone() }, HUMAN);
    assert_eq!(fx.state(&d2), "Deleted");
    // Phrone asks Q again; the owner rejects D3; then D1 itself leaves.
    let w = fx.wording();
    fx.ok(
        Write::QuestionAskedAgain {
            id: q.clone(),
            wording: w,
        },
        ENGINE,
    );
    fx.ok(Write::DecisionRejected { id: d3.clone() }, HUMAN);
    fx.ok(Write::DecisionReversed { id: d1.clone() }, HUMAN);
    fx.ok(Write::DecisionForgotten { id: d1 }, HUMAN);
    assert_eq!(fx.state(&q), "Open");
    assert_eq!(fx.l.recall(&q), None);
}

// ---------------------------------------------------------------------------
// 5. Spec 8b point 12: asked_again cannot name a Forgotten wording.
// ---------------------------------------------------------------------------

#[test]
fn spec8b_12_asked_again_refuses_a_forgotten_wording() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let d = fx.active_decision();
    fx.confirmed_link(LinkType::Answers, &d, &q);
    let gone = fx.wording();
    fx.ok(Write::WordingForgotten { id: gone.clone() }, HUMAN);
    fx.refused(
        Write::QuestionAskedAgain {
            id: q.clone(),
            wording: gone,
        },
        ENGINE,
    );
    let live = fx.wording();
    fx.ok(
        Write::QuestionAskedAgain {
            id: q.clone(),
            wording: live,
        },
        ENGINE,
    );
    assert_eq!(fx.state(&q), "Answered");
}
