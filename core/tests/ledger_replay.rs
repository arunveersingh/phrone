//! specs/C3 R9 (state is a fold: incremental equals replay), R10
//! (determinism, I8), R11 (a damaged or foreign log is refused, naming the
//! event). Formal model §1. Design "Failure modes": a random-sequence test
//! checks that derivation settles and that a refused write appends nothing.

mod common;
mod ledger_common;

use common::{actor, hex, proptest_config, raw, sha256};
use ledger_common::*;
use phrone_core::ledger::{Ledger, LedgerError, Write};
use phrone_core::objects::{LinkType, ObjectKind, ObjectView};
use proptest::prelude::*;
use serde_json::{Value, json};

const ALL_TYPES: [LinkType; 8] = [
    LinkType::SameAs,
    LinkType::PartOf,
    LinkType::Answers,
    LinkType::Raises,
    LinkType::Assumes,
    LinkType::Supersedes,
    LinkType::Reverses,
    LinkType::Follows,
];

/// One draw turned into a write, from the objects seen so far. The same
/// draw on the same objects gives the same write (needed for R10).
fn write_for(
    objs: &[ObjectView],
    (op, a, b, c): (u8, u8, u8, u8),
    i: usize,
) -> (Write, &'static str) {
    let content = json!({"text": format!("seq-text-{i}")});
    let pick = |x: u8| -> Option<&ObjectView> {
        (!objs.is_empty()).then(|| &objs[usize::from(x) % objs.len()])
    };
    match (op % 10, pick(a)) {
        (0, _) | (_, None) => (
            Write::DecisionProposed {
                content,
                origin: "prop".into(),
            },
            ENGINE,
        ),
        (1, _) => (Write::QuestionRecorded { content }, ENGINE),
        (2, _) => (Write::WordingCaptured { content }, ENGINE),
        (3, _) => (
            Write::FactRecorded { content },
            if b % 2 == 0 { ENGINE } else { HUMAN },
        ),
        (4 | 5, Some(x)) => {
            let y = pick(c).expect("non-empty");
            (
                Fx::link_write(
                    ALL_TYPES[usize::from(b) % ALL_TYPES.len()],
                    &x.id,
                    &y.id,
                    (b % 3 == 0).then(|| format!("quote-{i}")),
                ),
                ENGINE,
            )
        }
        (_, Some(x)) => {
            let id = x.id.clone();
            let other = pick(c).expect("non-empty").id.clone();
            let w = match x.kind {
                // C4: + `decision.reconfirmed` (specs/C4 §8, an addition).
                ObjectKind::Decision => match b % 9 {
                    0 | 1 => Write::DecisionConfirmed { id },
                    2 => Write::DecisionRejected { id },
                    3 => Write::DecisionSuperseded { id, by: other },
                    4 => Write::DecisionReversed { id },
                    5 => Write::DecisionExcluded { id },
                    6 => Write::DecisionRetracted { id },
                    7 => Write::DecisionReconfirmed { id },
                    _ => Write::DecisionForgotten { id },
                },
                ObjectKind::Question => match b % 5 {
                    0 | 1 => Write::QuestionConfirmed { id },
                    2 => Write::QuestionMerged { id, into: other },
                    3 => Write::QuestionRejected { id },
                    _ => {
                        return (Write::QuestionAskedAgain { id, wording: other }, ENGINE);
                    }
                },
                ObjectKind::Wording => Write::WordingForgotten { id },
                // C4: + `fact.removed` (specs/C4 §8, an addition).
                ObjectKind::Fact => match b % 6 {
                    0 => Write::FactConfirmed { id },
                    1 => Write::FactRejected { id },
                    2 => Write::FactRevised { id, content },
                    3 => Write::FactWithdrawn { id },
                    4 => Write::FactRemoved { id },
                    _ => Write::FactConfirmed { id },
                },
                ObjectKind::Link => match b % 3 {
                    0 | 1 => Write::LinkConfirmed { id },
                    _ => Write::LinkRejected { id },
                },
            };
            (w, HUMAN)
        }
    }
}

/// Feed `draws` to `fx`; returns how many writes were accepted. Every
/// refused write must leave the log and the state as they were.
fn feed(fx: &mut Fx, draws: &[(u8, u8, u8, u8)]) -> Result<usize, TestCaseError> {
    let mut accepted = 0;
    for (i, d) in draws.iter().enumerate() {
        let objs = fx.l.objects();
        let (w, prov) = write_for(&objs, *d, i);
        let count = fx.count();
        let digest = fx.l.state_digest();
        match fx.write(w, prov) {
            Ok(_) => accepted += 1,
            Err(LedgerError::Refused(_)) => {
                prop_assert_eq!(fx.count(), count, "refused write #{} appended", i);
                prop_assert_eq!(
                    &fx.l.objects(),
                    &objs,
                    "refused write #{} changed objects",
                    i
                );
                prop_assert_eq!(fx.l.state_digest(), digest);
            }
            Err(e) => return Err(TestCaseError::fail(format!("write #{i}: {e:?}"))),
        }
    }
    Ok(accepted)
}

/// C4 R12, R13: the raised flags as plain data (decision, cause, seq, path).
fn flag_rows(l: &Ledger) -> Vec<(String, String, u64, Vec<String>)> {
    l.flags()
        .into_iter()
        .map(|f| (f.decision, f.cause, f.seq, f.path))
        .collect()
}

fn draws() -> impl Strategy<Value = Vec<(u8, u8, u8, u8)>> {
    proptest::collection::vec(any::<(u8, u8, u8, u8)>(), 0..=48)
}

proptest! {
    #![proptest_config(proptest_config(24))]

    /// R9: appending one by one and replaying the whole store give the same
    /// objects, states and digest. Derivation settles (the fold returns).
    #[test]
    fn r9_incremental_equals_replay(d in draws()) {
        let mut fx = Fx::new();
        feed(&mut fx, &d)?;
        let objs = fx.l.objects();
        let digest = fx.l.state_digest();
        let flags = flag_rows(&fx.l);
        let fx = fx.reopen();
        prop_assert_eq!(fx.l.objects(), objs);
        prop_assert_eq!(fx.l.state_digest(), digest);
        // C4 R12: replay rebuilds the same flags and paths.
        prop_assert_eq!(flag_rows(&fx.l), flags);
    }

    /// R10: two ledgers fed the same events report the same objects, states
    /// and digest.
    #[test]
    fn r10_same_events_same_state(d in draws()) {
        let mut a = Fx::new();
        let mut b = Fx::new();
        let na = feed(&mut a, &d)?;
        let nb = feed(&mut b, &d)?;
        prop_assert_eq!(na, nb);
        prop_assert_eq!(a.l.objects(), b.l.objects());
        prop_assert_eq!(a.l.state_digest(), b.l.state_digest());
        // C4 R13: the same flags too.
        prop_assert_eq!(flag_rows(&a.l), flag_rows(&b.l));
    }
}

/// The random driver must reach more than creations, or R9/R10 pass vacuously.
#[test]
fn r9_random_driver_reaches_derived_states() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::new(proptest_config(1));
    let mut states = std::collections::BTreeSet::new();
    for _ in 0..24 {
        let d = draws().new_tree(&mut runner).expect("tree").current();
        let mut fx = Fx::new();
        feed(&mut fx, &d).expect("feed");
        for o in fx.l.objects() {
            states.insert((o.kind, o.state));
        }
    }
    for want in [
        (ObjectKind::Decision, "Active"),
        (ObjectKind::Decision, "Superseded"),
        (ObjectKind::Question, "Open"),
        (ObjectKind::Link, "Confirmed"),
    ] {
        assert!(states.contains(&want), "never reached {want:?}: {states:?}");
    }
}

// ---------------------------------------------------------------------------
// R9 / R10 by hand.
// ---------------------------------------------------------------------------

fn script(fx: &mut Fx) {
    let q = fx.open_question();
    let w = fx.wording();
    fx.confirmed_link(LinkType::SameAs, &w, &q);
    let f = fx.fact_current();
    let d = fx.active_decision();
    fx.confirmed_link(LinkType::Assumes, &d, &f);
    fx.confirmed_link(LinkType::Answers, &d, &q);
    let d2 = fx.decision();
    // R22: the partner is confirmed before it is named.
    fx.confirm_decision(&d2);
    fx.ok(
        Write::DecisionSuperseded {
            id: d,
            by: d2.clone(),
        },
        HUMAN,
    );
    fx.ok(Write::WordingForgotten { id: w }, HUMAN);
}

#[test]
fn r9_open_on_an_empty_store() {
    let fx = Fx::new();
    assert!(fx.l.objects().is_empty());
    let fx = fx.reopen();
    assert!(fx.l.objects().is_empty());
}

#[test]
fn r9_replay_after_a_script() {
    let mut fx = Fx::new();
    script(&mut fx);
    let objs = fx.l.objects();
    let digest = fx.l.state_digest();
    let evidence = fx.l.evidence();
    let fx = fx.reopen();
    assert_eq!(fx.l.objects(), objs);
    assert_eq!(fx.l.state_digest(), digest);
    assert_eq!(fx.l.evidence(), evidence);
    // And it keeps writing after replay.
    let mut fx = fx;
    let d = fx.active_decision();
    assert!(fx.l.evidence().contains(&d));
}

#[test]
fn r10_digest_is_deterministic_and_tracks_state() {
    let mut a = Fx::new();
    let mut b = Fx::new();
    script(&mut a);
    script(&mut b);
    assert_eq!(a.l.objects(), b.l.objects());
    assert_eq!(a.l.state_digest(), b.l.state_digest());
    // Positive control: one more step changes the digest.
    let d = b.decision();
    let before = b.l.state_digest();
    assert_ne!(
        a.l.state_digest(),
        before,
        "a new object changes the digest"
    );
    b.confirm_decision(&d);
    assert_ne!(
        b.l.state_digest(),
        before,
        "a state change changes the digest"
    );
}

// ---------------------------------------------------------------------------
// R11: a damaged or foreign log is refused, naming the event.
// ---------------------------------------------------------------------------

/// Append a crafted, chain-valid statement straight into `events`: a copy of
/// the last stored statement with a new event id, the given kind, provenance
/// and body, no content key, `prev` linked and digest and hash recomputed
/// (as `common::insert_crafted`, plus the provenance).
fn craft(path: &std::path::Path, event_id: &str, kind: &str, provenance: &str, body: Value) -> u64 {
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
    h["actor"] = actor();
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

/// Close `fx`, let `damage` write to the files, and replay.
fn damaged(
    fx: Fx,
    damage: impl FnOnce(&std::path::Path) -> u64,
) -> (u64, Result<Ledger, LedgerError>) {
    let (r, dir, path, _) = fx.try_reopen();
    let l = r.expect("the undamaged log replays");
    drop(l);
    let seq = damage(&path);
    let store = common::keyed_store(&path, "z");
    if let Err(e) = store.verify() {
        panic!(
            "crafted log must be chain-valid, broke at {}: {}",
            e.seq, e.reason
        );
    }
    let r = Ledger::open(store);
    drop(dir);
    (seq, r)
}

fn assert_refused_at(seq: u64, r: Result<Ledger, LedgerError>, what: &str) {
    match r {
        Err(LedgerError::Replay { seq: s, reason }) => {
            assert_eq!(
                s, seq,
                "{what}: replay must name the damaged event ({reason})"
            );
            assert!(!reason.is_empty(), "{what}: a reason is given");
        }
        Err(e) => panic!("{what}: expected LedgerError::Replay, got {e:?}"),
        Ok(_) => panic!("{what}: a damaged log was trusted"),
    }
}

#[test]
fn r11_step_from_the_wrong_state_is_refused() {
    let mut fx = Fx::new();
    let d = fx.decision();
    fx.ok(Write::DecisionRejected { id: d.clone() }, HUMAN);
    let (seq, r) = damaged(fx, |p| {
        craft(
            p,
            "evt_x1",
            "decision.confirmed",
            HUMAN,
            json!({"object_id": d, "transition": 2}),
        )
    });
    assert_refused_at(seq, r, "R3: Rejected → Active");
}

#[test]
fn r11_kind_and_transition_must_match() {
    let mut fx = Fx::new();
    let d = fx.decision();
    let (seq, r) = damaged(fx, |p| {
        craft(
            p,
            "evt_x1",
            "decision.confirmed",
            HUMAN,
            json!({"object_id": d, "transition": 3}),
        )
    });
    assert_refused_at(seq, r, "decision.confirmed numbered #3");
}

#[test]
fn r11_unknown_object_is_refused() {
    let mut fx = Fx::new();
    fx.decision();
    let (seq, r) = damaged(fx, |p| {
        craft(
            p,
            "evt_x1",
            "decision.confirmed",
            HUMAN,
            json!({"object_id": "dec_ghost", "transition": 2}),
        )
    });
    assert_refused_at(seq, r, "R3: object does not exist");
}

#[test]
fn r11_missing_object_id_or_transition_is_refused() {
    let mut fx = Fx::new();
    let d = fx.decision();
    let (seq, r) = damaged(fx, |p| {
        craft(
            p,
            "evt_x1",
            "decision.confirmed",
            HUMAN,
            json!({"object_id": d}),
        )
    });
    assert_refused_at(seq, r, "no transition");
    let mut fx = Fx::new();
    fx.decision();
    let (seq, r) = damaged(fx, |p| {
        craft(
            p,
            "evt_x1",
            "decision.confirmed",
            HUMAN,
            json!({"transition": 2}),
        )
    });
    assert_refused_at(seq, r, "no object_id");
}

#[test]
fn r11_human_gate_is_checked_on_replay() {
    let mut fx = Fx::new();
    let d = fx.decision();
    let (seq, r) = damaged(fx, |p| {
        craft(
            p,
            "evt_x1",
            "decision.confirmed",
            ENGINE,
            json!({"object_id": d, "transition": 2}),
        )
    });
    assert_refused_at(seq, r, "R4: confirmed by engine");
}

#[test]
fn r11_creation_of_an_existing_id_is_refused() {
    let mut fx = Fx::new();
    let w = fx.wording();
    let (seq, r) = damaged(fx, |p| {
        // Copy the stored creation, only the event id changes.
        let conn = raw(p);
        let first = common::statement(&conn, 1);
        let body = first["predicate"]["body"].clone();
        assert_eq!(body["object_id"], json!(w));
        let mut body = body;
        // Without the sealed content: the copy is refused either way, and the
        // event named must be the copy.
        if let Some(o) = body.as_object_mut() {
            o.remove("content");
        }
        drop(conn);
        craft(p, "evt_x1", "wording.captured", ENGINE, body)
    });
    assert_refused_at(seq, r, "R3: creation names an existing id");
}

#[test]
fn r11_second_same_as_from_one_wording_is_refused() {
    let mut fx = Fx::new();
    let q = fx.question();
    let w = fx.wording();
    let l = fx.link(LinkType::SameAs, &w, &q);
    let (seq, r) = damaged(fx, |p| {
        let conn = raw(p);
        let n = conn
            .query_row("SELECT COUNT(*) FROM events", [], |r| r.get::<_, i64>(0))
            .expect("count");
        let last = common::statement(&conn, n);
        let mut body = last["predicate"]["body"].clone();
        assert_eq!(body["object_id"], json!(l), "the last event is the link");
        body["object_id"] = json!(format!("{l}x"));
        drop(conn);
        craft(p, "evt_x1", "link.proposed", ENGINE, body)
    });
    assert_refused_at(seq, r, "R5: same_as is a function");
}

#[test]
fn r11_second_active_answer_is_refused_on_replay() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let d1 = fx.active_decision();
    fx.confirmed_link(LinkType::Answers, &d1, &q);
    let d2 = fx.decision();
    fx.confirmed_link(LinkType::Answers, &d2, &q);
    let (seq, r) = damaged(fx, |p| {
        craft(
            p,
            "evt_x1",
            "decision.confirmed",
            HUMAN,
            json!({"object_id": d2, "transition": 2}),
        )
    });
    assert_refused_at(seq, r, "R7: a second active answer");
}

/// C4 §8 (changed): a stored `decision.reconfirmed` on an Active decision is
/// still refused, now by the lifecycle rule (was: as a C4 kind); on a Needs
/// review decision it replays.
#[test]
fn r11_c4_kinds_are_refused_on_replay() {
    let mut fx = Fx::new();
    let d = fx.active_decision();
    let (seq, r) = damaged(fx, |p| {
        craft(
            p,
            "evt_x1",
            "decision.reconfirmed",
            HUMAN,
            json!({"object_id": d, "transition": 5}),
        )
    });
    if let Err(LedgerError::Replay { reason, .. }) = &r {
        assert!(
            !reason.contains("not built yet"),
            "refused by the lifecycle, not as a C4 kind: {reason}"
        );
    }
    assert_refused_at(seq, r, "decision.reconfirmed on an Active decision");
    // On a Needs review decision it replays (C4 R7, R12).
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let d = fx.active_decision();
    fx.confirmed_link(LinkType::Assumes, &d, &f);
    fx.ok(
        Write::FactRevised {
            id: f,
            content: json!({"text": "r11-c4"}),
        },
        HUMAN,
    );
    assert_eq!(fx.state(&d), "NeedsReview");
    let (r, dir, path, _) = fx.try_reopen();
    drop(r.expect("the undamaged log replays"));
    craft(
        &path,
        "evt_x1",
        "decision.reconfirmed",
        HUMAN,
        json!({"object_id": d, "transition": 5}),
    );
    let l = Ledger::open(common::keyed_store(&path, "z"))
        .unwrap_or_else(|e| panic!("a valid decision.reconfirmed must replay: {e:?}"));
    assert_eq!(l.object(&d).expect("d").state, "Active");
    assert!(l.flags().is_empty());
    drop(l);
    drop(dir);
}

/// The refusal names the damaged event even when it sits in the middle.
#[test]
fn r11_damage_in_the_middle_is_named() {
    let mut fx = Fx::new();
    let d = fx.decision();
    fx.ok(Write::DecisionRejected { id: d.clone() }, HUMAN);
    let (seq, r) = damaged(fx, |p| {
        let s = craft(
            p,
            "evt_x1",
            "decision.confirmed",
            HUMAN,
            json!({"object_id": d, "transition": 2}),
        );
        let mut st = common::keyed_store(p, "y");
        // More events after the damaged one.
        st.append(phrone_core::store::NewEvent {
            kind: "wording.captured".into(),
            actor: actor(),
            provenance: ENGINE.into(),
            occurred_at: None,
            body: json!({"object_id": "qi_after", "transition": 1}),
        })
        .expect("append after");
        s
    });
    assert_refused_at(seq, r, "damage before valid events");
}

/// Spec 8b point 5: replay refuses an event kind it does not know, naming it
/// (never guess), whether foreign or of a later item.
#[test]
fn spec8b_5_unknown_kind_is_refused_on_replay() {
    for kind in ["principle.introduced", "harness.event", "no.such_kind"] {
        let mut fx = Fx::new();
        fx.decision();
        let (seq, r) = damaged(fx, |p| {
            craft(
                p,
                "evt_x1",
                kind,
                ENGINE,
                json!({"object_id": "dec_x", "transition": 1}),
            )
        });
        assert_refused_at(seq, r, kind);
    }
}

/// Spec 8b point 5: the store's own `content.forgotten` is skipped on
/// replay; a log with forgets replays to the same state.
#[test]
fn spec8b_5_content_forgotten_is_skipped_on_replay() {
    let mut fx = Fx::new();
    let q = fx.question();
    let w = fx.wording();
    fx.confirmed_link(LinkType::SameAs, &w, &q);
    fx.ok(Write::WordingForgotten { id: w.clone() }, HUMAN);
    let d = fx.active_decision();
    fx.ok(Write::DecisionForgotten { id: d.clone() }, HUMAN);
    let kinds: Vec<Value> =
        fx.l.store()
            .stored()
            .expect("stored")
            .into_iter()
            .map(|(s, _)| statement(&fx.l, s)["predicate"]["header"]["kind"].clone())
            .collect();
    assert!(
        kinds.contains(&json!("content.forgotten")),
        "the log holds the store's forget events: {kinds:?}"
    );
    let objs = fx.l.objects();
    let digest = fx.l.state_digest();
    let fx = fx.reopen();
    assert_eq!(fx.l.objects(), objs);
    assert_eq!(fx.l.state_digest(), digest);
    assert_eq!(fx.state(&w), "Forgotten");
    assert_eq!(fx.state(&d), "Deleted");
}
